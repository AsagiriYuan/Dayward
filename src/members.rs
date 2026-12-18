//! Translate saved memberships into one shared board and desktop model.
use super::{Board, Card, Row, date_from_parts, parse_period, parts, set_desktop_display};
use crate::store::{self, DESKTOP_LIMIT, Member, Period, Store, Unit, today};
use chrono::{Datelike, NaiveDate};
use slint::{ModelExt, ModelRc, VecModel};
use std::cell::Cell;

pub(super) fn calendar_date(end: NaiveDate, now: NaiveDate) -> slint::SharedString {
    let year = if end.year() == now.year() {
        String::new()
    } else {
        format!("{} 年 ", end.year())
    };
    format!("{year}{} 月 {} 日", end.month(), end.day()).into()
}

fn member_row(source: usize, member: &Member, now: NaiveDate) -> Row {
    let days = (member.end - now).num_days() as i32;
    let pending = member.start.filter(|&start| start > now);
    let fraction = store::ratio(member, now);
    let percent = fraction.map_or(0, |ratio| (ratio * 100.).round() as i32);
    let progress_note = if let Some(start) = pending {
        format!("{start} 开通")
    } else if fraction.is_some() {
        format!("周期剩余 {percent}%")
    } else if days < 0 {
        String::new()
    } else if member.start.is_none() {
        "补填开通日后显示进度".into()
    } else {
        "开通日与到期日相同，无法计算进度".into()
    };
    Row {
        source: source as i32,
        label: member.name.as_str().into(),
        badge: crate::icons::for_member(member),
        pinned: member.pinned,
        date: member.end.to_string().into(),
        calendar: calendar_date(member.end, now),
        days: if pending.is_some() { -1 } else { days },
        remaining: if pending.is_some() {
            "尚未开通".into()
        } else {
            store::countdown(days).into()
        },
        fraction: fraction.unwrap_or(-1.),
        percent,
        progress_note: progress_note.into(),
        expired: days < 0,
        soon: (0..=14).contains(&days),
    }
}

// Filtering must not rebuild the desktop model or restart wallpaper capture.
pub(super) fn filter_rows(ui: &Board) {
    let all = ui.get_all_rows();
    let picked = ui.get_picked_date();
    if !picked.is_empty() {
        ui.set_rows(ModelRc::new(all.filter(move |row| row.date == picked)));
        return;
    }
    let rows = match ui.get_filter() {
        0 => ModelRc::new(all.filter(|row| !row.expired)),
        1 => ModelRc::new(all.filter(|row| row.soon)),
        2 => ui.get_expired_rows(),
        _ => all,
    };
    ui.set_rows(rows);
}

pub(super) fn refresh(ui: &Board, card: &Card, s: &Store) {
    let now = today();
    let rows: Vec<_> = s
        .members
        .iter()
        .enumerate()
        .map(|(source, member)| member_row(source, member, now))
        .collect();
    let items: Vec<_> = rows
        .iter()
        .filter(|row| row.pinned)
        .take(DESKTOP_LIMIT)
        .cloned()
        .collect();
    ui.set_preview_row(
        items
            .first()
            .or_else(|| rows.first())
            .cloned()
            .unwrap_or_else(|| Row {
                label: "示例会员".into(),
                badge: crate::icons::resolve("", "star"),
                date: (now + chrono::Days::new(9)).to_string().into(),
                days: 9,
                calendar: calendar_date(now + chrono::Days::new(9), now),
                remaining: "还剩 9 天".into(),
                fraction: 0.3,
                percent: 30,
                soon: true,
                ..Default::default()
            }),
    );
    ui.set_expired_count(rows.iter().filter(|row| row.expired).count() as i32);
    crate::spending::refresh(ui, s, &rows);
    crate::icons::update_options(ui, &rows);
    ui.set_all_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_expired_rows(ModelRc::new(ui.get_all_rows().filter(|row| row.expired)));
    crate::journal::refresh(ui);
    filter_rows(ui);
    let count_changed = ui.get_desktop_count() != items.len() as i32;
    ui.set_desktop_count(items.len() as i32);
    if items.is_empty()
        && ui.get_desktop_visible()
        && let Err(error) = set_desktop_display(ui, card, false)
    {
        ui.set_message(error.into());
    }
    card.set_items(ModelRc::new(VecModel::from(items)));
    card.invoke_repaint_desktop();
    if count_changed && ui.get_desktop_visible() {
        crate::card_style::after_resize(ui, card);
    }
}

pub(super) fn open_editor(ui: &Board, selected: &Cell<Option<u64>>, member: Option<&Member>) {
    let now = today();
    let period = member.and_then(|m| m.period);
    let start = member.and_then(|m| m.start);
    selected.set(member.map(|m| m.id));
    ui.set_saved(false);
    ui.set_focus_source(-1);
    ui.set_receipt("".into());
    ui.set_choosing_icon(false);
    ui.set_customizing(false);
    ui.set_platform_draft(Default::default());
    ui.set_filled_name("".into());
    ui.set_from_preset(false);
    let custom = member
        .and_then(|m| m.platform.as_ref())
        .and_then(|p| p.badge().ok());
    ui.set_icon_key(
        if custom.is_some() {
            "custom"
        } else {
            member.map_or("", |m| m.icon.as_str())
        }
        .into(),
    );
    ui.set_custom_icon(custom.unwrap_or_default());
    ui.set_payment_error("".into());
    ui.set_payment_focus(false);
    ui.set_member_name(member.map_or("", |m| m.name.as_str()).into());
    ui.set_paid_amount(
        member
            .map(|m| m.payments.current())
            .unwrap_or_default()
            .into(),
    );
    ui.set_member_total(
        member
            .filter(|m| !m.payments.is_empty())
            .map(|m| m.payments.amount())
            .unwrap_or_default()
            .into(),
    );
    ui.set_renew_paid("".into());
    ui.set_end(parts(member.map_or(now, |m| m.end)));
    ui.set_date_mode(i32::from(period.is_some()));
    ui.set_period_amount(period.map_or(1, |p| p.amount).to_string().into());
    ui.set_period_unit(match period.map(|p| p.unit) {
        Some(Unit::Day) => 0,
        Some(Unit::Year) => 2,
        _ => 1,
    });
    ui.set_start(parts(start.unwrap_or(now)));
    ui.set_has_start(start.is_some());
    ui.set_pinned(member.is_some_and(|m| m.pinned));
    ui.set_existing(member.is_some());
    ui.set_renewing(false);
    ui.set_confirming(false);
    ui.set_message("".into());
    ui.set_open_date(0);
    ui.set_more_options(false);
    ui.set_editing(true);
}

struct Validity {
    start: Option<NaiveDate>,
    end: NaiveDate,
    period: Option<Period>,
}

impl Validity {
    fn extend(self, extra: Period, now: NaiveDate) -> Option<Self> {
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

fn editor_dates(ui: &Board) -> Result<Validity, &'static str> {
    let by_period = ui.get_date_mode() == 1;
    let start = if ui.get_has_start() || by_period {
        Some(date_from_parts(ui.get_start()).ok_or("请选择有效的开通日")?)
    } else {
        None
    };
    let (end, period) = if by_period {
        let period = parse_period(&ui.get_period_amount(), ui.get_period_unit())
            .ok_or("周期数必须是正整数")?;
        let end = start
            .and_then(|date| period.end(date))
            .ok_or("请填写开通日与有效的正整数周期")?;
        (end, Some(period))
    } else {
        (
            date_from_parts(ui.get_end()).ok_or("请选择有效的到期日")?,
            None,
        )
    };
    if start.is_some_and(|start| start > end) {
        return Err("开通日不能晚于到期日");
    }
    Ok(Validity { start, end, period })
}

pub(super) fn validity_hint(ui: &Board) -> String {
    let dates = match editor_dates(ui) {
        Ok(dates) => dates,
        Err(message) => return message.into(),
    };
    let now = today();
    let status = if let Some(start) = dates.start.filter(|d| *d > now) {
        format!("{} 天后开通", (start - now).num_days())
    } else {
        store::countdown((dates.end - now).num_days() as i32)
    };
    let when = match dates.start {
        Some(start) => format!("{} 至 {}", start, dates.end),
        None => return status,
    };
    format!("{when}    ·    {status}")
}

fn preview_base(ui: &Board, dates: &Validity, now: NaiveDate) {
    ui.set_renew_base(parts(dates.end.max(now)));
    ui.set_renew_old(dates.end.to_string().into());
    ui.set_renew_hint(
        if dates.end <= now {
            format!("从今天（{now}）重新计算，进度从 100% 开始。")
        } else if dates.start.is_none() {
            "从原到期日顺延。未填写开通日，仅显示倒计时。".to_owned()
        } else {
            "从原到期日顺延，保留开通日并重新计算进度。".to_owned()
        }
        .into(),
    );
}

fn payment_error(ui: &Board, message: &str) {
    ui.set_open_date(0);
    ui.set_more_options(false);
    ui.set_payment_error(message.into());
    ui.set_payment_focus(true);
    ui.set_message("".into());
}

pub(super) fn begin_renewal(ui: &Board) {
    if !ui.get_editing() || !ui.get_existing() {
        return;
    }
    if ui.get_member_name().trim().is_empty() {
        ui.set_message("请先填写会员名称".into());
        return;
    }
    let dates = match editor_dates(ui) {
        Ok(dates) => dates,
        Err(error) => {
            ui.set_message(error.into());
            return;
        }
    };
    if let Err(error) = crate::spending::parse(&ui.get_paid_amount()) {
        payment_error(ui, error);
        return;
    }
    ui.set_payment_error("".into());
    ui.set_payment_focus(false);
    preview_base(ui, &dates, today());
    ui.set_renew_paid("".into());
    ui.set_renew_preset(0);
    ui.set_custom_amount("1".into());
    ui.set_custom_unit(1);
    ui.set_confirming(false);
    ui.set_open_date(0);
    ui.set_message("".into());
    ui.set_renewing(true);
}

// Return the filter that will show the saved row. A deletion keeps the current filter.
pub(super) fn apply_editor(
    ui: &Board,
    next: &mut Store,
    selected: Option<u64>,
    deleting: bool,
) -> Result<Option<i32>, &'static str> {
    ui.set_payment_error("".into());
    ui.set_payment_focus(false);
    let index = selected.map(|id| next.member_index(id)).transpose()?;
    if deleting {
        next.members.remove(index.ok_or("请选择要删除的会员")?);
        return Ok(None);
    }
    let mut dates = editor_dates(ui)?;
    let now = today();
    if ui.get_renewing() {
        index.ok_or("请选择要续费的会员")?;
        if Some(dates.end.max(now)) != date_from_parts(ui.get_renew_base()) {
            preview_base(ui, &dates, now);
            return Err("起算日已变化，请重新确认新到期日。");
        }
        let extra = parse_period(&ui.get_renew_amount(), ui.get_renew_unit())
            .ok_or("续费时长必须是正整数")?;
        dates = dates
            .extend(extra, now)
            .ok_or("新到期日超出范围，请缩短续费时长")?;
    }
    let Validity { start, end, period } = dates;
    let name = ui.get_member_name().trim().to_owned();
    if name.is_empty() {
        return Err("请填写会员名称");
    }
    let pinned = ui.get_pinned();
    next.check_pin(index, pinned)?;
    let id = match selected {
        Some(id) => id,
        None => next.next_id()?,
    };
    let (icon, platform) = crate::icons::selection(ui)?;
    let mut payments = index
        .map(|i| std::mem::take(&mut next.members[i].payments))
        .unwrap_or_default();
    let renewal = ui.get_renew_paid();
    payments
        .update(
            &ui.get_paid_amount(),
            ui.get_renewing().then_some(renewal.as_str()),
        )
        .inspect_err(|e| payment_error(ui, e))?;
    let member = Member {
        id,
        uid: Some(
            index
                .and_then(|i| next.members[i].uid)
                .unwrap_or_else(uuid::Uuid::new_v4),
        ),
        payments,
        name,
        icon,
        platform,
        end,
        start,
        pinned,
        period,
        reminded_days: index
            .map(|i| &next.members[i])
            .filter(|old| old.end == end)
            .map(|old| old.reminded_days.clone())
            .unwrap_or_default(),
    };
    if let Some(index) = index {
        next.members[index] = member;
    } else {
        next.members.push(member);
    }
    next.protect_payments();
    Ok(Some(if end < now { 2 } else { 0 }))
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
    fn shared_rows_cover_expiry_thresholds_and_progress() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let mut member = Member {
            uid: None,
            icon: String::new(),
            platform: None,
            id: 9,
            name: "会员".into(),
            pinned: true,
            reminded_days: vec![],
            payments: Default::default(),
            period: None,
            start: Some(now - Days::new(14)),
            end: now + Days::new(14),
        };
        let row = member_row(2, &member, now);
        assert!(row.soon && !row.expired && row.pinned);
        assert_eq!((row.source, row.percent), (2, 50));
        assert_eq!(row.progress_note, "周期剩余 50%");
        assert!(!member_row(2, &member, now - Days::new(1)).soon);
        let last = member_row(2, &member, member.end);
        assert!(last.soon && !last.expired);
        assert_eq!(last.fraction, 0.);
        let expired = member_row(2, &member, member.end + Days::new(1));
        assert!(expired.expired && !expired.soon && expired.fraction < 0.);
        member.start = Some(now + Days::new(1));
        let pending = member_row(2, &member, now);
        assert_eq!(pending.remaining, "尚未开通");
        assert!(pending.fraction < 0.);
    }
}
