//! Validity rules depend only on the supplied local date, never on Slint or storage.
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Day,
    Month,
    Year,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Period {
    pub amount: u32,
    pub unit: Unit,
}

impl Period {
    pub fn end(self, start: NaiveDate) -> Option<NaiveDate> {
        use chrono::{Days, Months};
        if self.amount == 0 {
            return None;
        }
        match self.unit {
            Unit::Day => start.checked_add_days(Days::new(self.amount.into())),
            Unit::Month => start.checked_add_months(Months::new(self.amount)),
            Unit::Year => start.checked_add_months(Months::new(self.amount.checked_mul(12)?)),
        }
        .filter(|end| end.year() <= 9999)
    }
}

pub(crate) struct Validity {
    pub start: Option<NaiveDate>,
    pub end: NaiveDate,
    pub period: Option<Period>,
}

impl Validity {
    pub fn extend(self, extra: Period, now: NaiveDate) -> Option<Self> {
        let end = extra.end(self.end.max(now))?;
        if self.end <= now {
            return Some(Self {
                start: Some(now),
                end,
                period: Some(extra),
            });
        }
        // A calendar month can clamp at month end. Only keep a combined period
        // if opening and saving the editor would reproduce the exact new date.
        let period = self.period.and_then(|old| {
            let (unit, amount) = match (old.unit, extra.unit) {
                (Unit::Month, Unit::Year) => (
                    Unit::Month,
                    old.amount.checked_add(extra.amount.checked_mul(12)?)?,
                ),
                (Unit::Year, Unit::Month) => (
                    Unit::Month,
                    old.amount.checked_mul(12)?.checked_add(extra.amount)?,
                ),
                (Unit::Day, Unit::Month | Unit::Year) | (Unit::Month | Unit::Year, Unit::Day) => {
                    return None;
                }
                _ => (old.unit, old.amount.checked_add(extra.amount)?),
            };
            let combined = Period { amount, unit };
            (combined.end(self.start?)? == end).then_some(combined)
        });
        Some(Self {
            start: self.start,
            end,
            period,
        })
    }
}

pub fn remaining_ratio(start: Option<NaiveDate>, end: NaiveDate, now: NaiveDate) -> Option<f32> {
    let start = start?;
    let total = (end - start).num_days();
    (total > 0 && (start..=end).contains(&now))
        .then(|| (end - now).num_days() as f32 / total as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Days;
    #[test]
    fn early_renewal_keeps_the_original_start_and_clamps_at_month_end() {
        let date = |m, d| NaiveDate::from_ymd_opt(2028, m, d).unwrap();
        let month = Period {
            unit: Unit::Month,
            amount: 1,
        };
        let first = Validity {
            start: Some(date(1, 1)),
            end: date(1, 31),
            period: None,
        };
        let start = first.start;
        let next = first.extend(month, date(1, 1)).unwrap();
        assert_eq!(next.end, date(2, 29));
        assert_eq!(next.start, start);
        let clipped = Validity {
            start: Some(date(1, 31)),
            end: date(2, 29),
            period: Some(month),
        }
        .extend(month, date(2, 5))
        .unwrap();
        assert_eq!(clipped.end, date(3, 29));
        assert!(clipped.period.is_none());
        let no_start = Validity {
            start: None,
            end: date(2, 29),
            period: None,
        }
        .extend(
            Period {
                unit: Unit::Year,
                amount: 1,
            },
            date(1, 1),
        )
        .unwrap();
        assert_eq!(no_start.end.to_string(), "2029-02-28");
        assert!(no_start.start.is_none());
    }

    #[test]
    fn lapsed_members_restart_today_and_future_members_keep_their_start() {
        let today = NaiveDate::from_ymd_opt(2027, 1, 31).unwrap();
        let month = Period {
            unit: Unit::Month,
            amount: 1,
        };
        for end in [today, today - Days::new(16)] {
            let renewed = Validity {
                start: Some(today - Days::new(45)),
                end,
                period: None,
            }
            .extend(month, today)
            .unwrap();
            assert_eq!(renewed.start, Some(today));
            assert_eq!(renewed.end.to_string(), "2027-02-28");
            assert_eq!(renewed.period.unwrap().amount, 1);
        }
        let start = today + Days::new(2);
        let future = Validity {
            start: Some(start),
            end: month.end(start).unwrap(),
            period: Some(month),
        };
        let renewed = future
            .extend(
                Period {
                    unit: Unit::Year,
                    amount: 1,
                },
                today,
            )
            .unwrap();
        assert_eq!(renewed.start, Some(start));
        assert_eq!(renewed.period.unwrap().amount, 13);
        assert_eq!(renewed.end.to_string(), "2028-03-02");
        let limit = NaiveDate::from_ymd_opt(9999, 12, 31).unwrap();
        assert!(
            Validity {
                start: None,
                end: limit,
                period: None
            }
            .extend(month, today)
            .is_none()
        );
    }

    #[test]
    fn missing_and_zero_progress_are_distinct() {
        let now = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        assert_eq!(remaining_ratio(None, now, now), None);
        assert_eq!(remaining_ratio(Some(now), now, now), None);
        assert_eq!(
            remaining_ratio(Some(now - Days::new(1)), now, now),
            Some(0.0)
        );
        assert_eq!(
            remaining_ratio(Some(now), now + Days::new(1), now),
            Some(1.0)
        );
    }
}
