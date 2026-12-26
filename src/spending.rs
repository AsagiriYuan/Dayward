//! Amounts are actual payments in fen. Neither dates nor periods imply a charge.
use crate::{Board, ReceiptLine, Row, SpendRow, store::Store};
use serde::{Deserialize, Serialize};
use slint::{ModelExt, ModelRc, VecModel};

use std::collections::HashMap;
use uuid::Uuid;

// An edit keeps the receipt ID. Renewing moves that same receipt into history.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
struct Charge(Uuid, u32);

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(try_from = "SavedPayments")]
pub struct Payments {
    #[serde(skip_serializing_if = "Option::is_none")]
    current: Option<Charge>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    prior: Vec<Charge>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SavedPayments {
    current: Option<Charge>,
    prior: Vec<Charge>,
    current_fen: Option<u32>,
    prior_fen: Vec<u32>,
}

impl TryFrom<SavedPayments> for Payments {
    type Error = &'static str;
    fn try_from(saved: SavedPayments) -> Result<Self, Self::Error> {
        if saved.current_fen.is_some() || !saved.prior_fen.is_empty() {
            if saved.current.is_some() || !saved.prior.is_empty() {
                return Err("混合了不同版本的消费记录");
            }
            // Format 2 had ordered amounts only. IDs are scoped to one member.
            let mut serial = 0u128;
            let mut legacy = |fen| {
                serial += 1;
                Charge(Uuid::from_u128(serial), fen)
            };
            let prior = saved.prior_fen.into_iter().map(&mut legacy).collect();
            return Ok(Self {
                prior,
                current: saved.current_fen.map(legacy),
            });
        }
        let mut seen = std::collections::HashSet::new();
        for Charge(id, _) in saved.prior.iter().chain(&saved.current) {
            if id.is_nil() || !seen.insert(id) {
                return Err("消费编号无效或重复");
            }
        }
        Ok(Self {
            current: saved.current,
            prior: saved.prior,
        })
    }
}

const INVALID: &str = "实付金额不能为负，最多两位小数";

pub fn parse(input: &str) -> Result<Option<u32>, &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    let value = input.strip_prefix(['¥', '￥']).unwrap_or(input).trim();
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if (whole.is_empty() && fraction.is_empty())
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return Err(INVALID);
    }
    let fen = match fraction.as_bytes() {
        [] => 0,
        [a] => u32::from(a - b'0') * 10,
        [a, b] => u32::from(a - b'0') * 10 + u32::from(b - b'0'),
        _ => return Err(INVALID),
    };
    let units = if whole.is_empty() { "0" } else { whole };
    units
        .parse::<u32>()
        .ok()
        .and_then(|n| n.checked_mul(100))
        .and_then(|n| n.checked_add(fen))
        .map(Some)
        .ok_or("单笔实付金额不能超过 42949672.95 元。")
}

fn yuan(fen: u128) -> String {
    format!("{}.{:02}", fen / 100, fen % 100)
}

impl Payments {
    pub fn lines(&self) -> ModelRc<ReceiptLine> {
        // Only format the visible entries, even with long imported histories.
        let current = self.current.iter().map(|c| (0, c.1));
        let history = self
            .prior
            .iter()
            .enumerate()
            .rev()
            .map(|(i, c)| (i + 1, c.1));
        let values = VecModel::from(current.chain(history).collect::<Vec<_>>());
        ModelRc::new(values.map(|(index, fen)| ReceiptLine {
            label: if index == 0 {
                "当期实付".into()
            } else {
                format!("历史第 {index} 笔").into()
            },
            amount: yuan(fen.into()).into(),
            current: index == 0,
        }))
    }
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    pub fn current(&self) -> String {
        self.current.map(|v| yuan(v.1.into())).unwrap_or_default()
    }

    pub fn count(&self) -> usize {
        self.prior.len() + usize::from(self.current.is_some())
    }

    fn total(&self) -> u128 {
        self.prior
            .iter()
            .chain(&self.current)
            .map(|v| u128::from(v.1))
            .sum()
    }

    // Return a proposal only. A changed amount always needs explicit confirmation.
    pub fn supplement(&self, other: &Self, same_end: bool) -> Option<(Self, bool)> {
        if other.is_empty() || self == other {
            return None;
        }
        let positions: HashMap<_, _> = self
            .prior
            .iter()
            .enumerate()
            .map(|(i, c)| (c.0, i))
            .collect();
        let mut result = self.clone();
        let mut conflict = false;
        let current_is_history = self
            .current
            .is_some_and(|local| other.prior.iter().any(|c| c.0 == local.0));
        for charge in other.prior.iter().chain(&other.current) {
            let is_current = other.current == Some(*charge);
            let target = if let Some(&index) = positions.get(&charge.0) {
                &mut result.prior[index]
            } else if let Some(current) = &mut result.current
                && (current.0 == charge.0 || (same_end && is_current && !current_is_history))
            {
                current
            } else {
                if is_current && same_end && result.current.is_none() {
                    result.current = Some(*charge);
                } else {
                    result.prior.push(*charge);
                }
                continue;
            };
            if target.1 != charge.1 {
                conflict = true;
                target.1 = charge.1;
            }
        }
        (result != *self).then_some((result, conflict))
    }

    pub fn prior_total(&self) -> u128 {
        self.total() - self.current.map_or(0, |c| u128::from(c.1))
    }
    pub fn projected(prior: u128, current: &str, next: &str) -> String {
        match (parse(current), parse(next)) {
            (Ok(now), Ok(Some(extra))) => format!(
                "续费后累计 ¥ {}",
                yuan(prior + u128::from(now.unwrap_or_default()) + u128::from(extra))
            ),
            _ => String::new(),
        }
    }

    pub fn amount(&self) -> String {
        yuan(self.total())
    }

    pub fn update(&mut self, current: &str, renewal: Option<&str>) -> Result<(), &'static str> {
        let amount = parse(current)?;
        let next = renewal.map(parse).transpose()?;
        self.current =
            amount.map(|fen| Charge(self.current.map(|c| c.0).unwrap_or_else(Uuid::new_v4), fen));
        if let Some(paid) = next {
            self.prior.extend(self.current.take());
            self.current = paid.map(|fen| Charge(Uuid::new_v4(), fen));
        }
        Ok(())
    }
}

pub fn refresh(ui: &Board, store: &Store, rows: &[Row]) {
    let mut ranked: Vec<_> = store
        .members
        .iter()
        .zip(rows)
        .filter(|(member, _)| !member.payments.is_empty())
        .map(|(member, row)| (member.payments.total(), member.payments.count(), row))
        .collect();
    let total: u128 = ranked.iter().map(|(v, _, _)| *v).sum();
    ranked.sort_by_key(|(amount, _, _)| std::cmp::Reverse(*amount));
    let count: usize = ranked.iter().map(|(_, n, _)| n).sum();
    ui.set_spending_total(yuan(total).into());
    ui.set_spending_count(format!("{count} 笔").into());
    let mut running = 0;
    let entries = ranked
        .into_iter()
        .map(|(amount, n, row)| {
            let before = running;
            running += amount;
            SpendRow {
                member_key: row.member_key.clone(),
                offset: if total == 0 {
                    0.
                } else {
                    before as f32 / total as f32
                },
                label: row.label.clone(),
                badge: row.badge.clone(),
                amount: yuan(amount).into(),
                count: format!("{n} 笔").into(),
                share: if total == 0 {
                    0.
                } else {
                    amount as f32 / total as f32
                },
            }
        })
        .collect::<Vec<_>>();
    ui.set_spending_rows(ModelRc::new(VecModel::from(entries)));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renewal_projection_replaces_current_without_changing_history() {
        let mut p = Payments::default();
        p.update("12.01", Some("20.00")).unwrap();
        let prior = p.prior_total();
        assert_eq!(
            Payments::projected(prior, "0.99", "0"),
            "续费后累计 ¥ 13.00"
        );
        assert_eq!(Payments::projected(prior, "", "0.01"), "续费后累计 ¥ 12.02");
        for invalid in ["", "-1", "1.999"] {
            assert!(Payments::projected(prior, "1", invalid).is_empty());
        }
        assert_eq!(p.amount(), "32.01");
        p.update("0.99", Some("0")).unwrap();
        assert_eq!(p.amount(), "13.00");
        assert_eq!(p.count(), 3);
    }

    #[test]
    fn same_end_with_a_new_receipt_keeps_the_original_payment() {
        let mut original = Payments::default();
        original.update("10", None).unwrap();
        let mut renewed = original.clone();
        renewed.update("10", Some("10")).unwrap();
        let (merged, conflict) = original.supplement(&renewed, true).unwrap();
        assert!(!conflict);
        assert_eq!(merged.amount(), "20.00");
        assert!(merged.supplement(&renewed, true).is_none());
    }

    #[test]
    fn reject_ambiguous_or_duplicate_receipts() {
        let id = uuid::Uuid::new_v4();
        for value in [
            serde_json::json!({"current":[id,1],"prior":[[id,2]]}),
            serde_json::json!({"current":[id,1],"current_fen":1}),
            serde_json::json!({"prior":[[uuid::Uuid::nil(),3]]}),
        ] {
            assert!(serde_json::from_value::<Payments>(value).is_err());
        }
    }

    #[test]
    fn long_ledger_keeps_current_first_then_newest_history_without_renumbering() {
        use slint::Model;
        let payments = Payments {
            current: Some(Charge(Uuid::from_u128(10001), 0)),
            prior: (1..=10000)
                .map(|i| Charge(Uuid::from_u128(i as u128), i))
                .collect(),
        };
        let lines = payments.lines();
        assert_eq!(lines.row_count(), 10001);
        let first = lines.row_data(0).unwrap();
        assert!(first.current);
        assert_eq!(first.amount, "0.00");
        assert_eq!(lines.row_data(1).unwrap().amount, "100.00");
        assert_eq!(lines.row_data(10000).unwrap().label, "历史第 1 笔");
        assert_eq!(lines.row_data(10000).unwrap().amount, "0.01");
        assert!(lines.row_data(10001).is_none());
        assert_eq!(payments.amount(), "500050.00");
    }

    #[test]
    fn decimal_amounts_are_exact_and_optional() {
        assert_eq!(parse("  "), Ok(None));
        assert_eq!(parse("0.00"), Ok(Some(0)));
        assert_eq!(parse(" ￥ 19.9 "), Ok(Some(1990)));
        assert_eq!(parse(".01"), Ok(Some(1)));
        assert_eq!(parse("42949672.95"), Ok(Some(u32::MAX)));
        for invalid in [
            "42949672.96",
            "1e2",
            "-1",
            "3.123",
            "NaN",
            ".",
            "12.3.4",
            "￥",
            "1,20",
            "+12",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn edits_replace_only_the_latest_and_empty_renewals_are_not_charges() {
        let mut payments = Payments::default();
        payments.update("22", None).unwrap();
        payments.update("0.10", None).unwrap();
        payments.update("0.10", Some(".2")).unwrap();
        assert_eq!(payments.amount(), "0.30");
        assert_eq!(payments.count(), 2);
        assert!(payments.update("0.20", Some("-1")).is_err());
        assert_eq!(payments.amount(), "0.30");
        payments.update("0.20", Some("")).unwrap();
        assert_eq!(payments.current(), "");
        assert_eq!(payments.amount(), "0.30");
        assert_eq!(payments.count(), 2);
        payments.update("10", None).unwrap();
        assert_eq!(payments.amount(), "10.30");
        payments.update("", None).unwrap();
        assert_eq!(payments.amount(), "0.30");
        assert_eq!(
            serde_json::from_str::<Payments>(&serde_json::to_string(&payments).unwrap()).unwrap(),
            payments
        );
    }
}
