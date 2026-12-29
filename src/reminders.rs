//! All dates are local. Only a pending reminder needs a quiet-hours or retry timer.
use crate::{Board, Store, clock, persist, store::Member, tray};
use chrono::{DateTime, Days, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const LEADS: [u8; 3] = [1, 3, 7];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub days: [bool; 3],
    pub quiet: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            days: [false, true, false],
            quiet: 0,
        }
    }
}

impl Settings {
    pub(crate) fn apply(self, ui: &Board) {
        ui.set_reminders_enabled(self.enabled);
        ui.set_remind_one(self.days[0]);
        ui.set_remind_three(self.days[1]);
        ui.set_remind_seven(self.days[2]);
        ui.set_quiet_hours(self.quiet.clamp(0, 2));
    }

    fn quiet_end<T: TimeZone>(self, now: &DateTime<T>) -> Option<DateTime<T>> {
        let (start, end) = match self.quiet {
            1 => (23, 9),
            2 => return None,
            _ => (22, 8),
        };
        let date = if now.hour() >= start {
            now.date_naive().succ_opt()?
        } else if now.hour() < end {
            now.date_naive()
        } else {
            return None;
        };
        clock::first_valid(&now.timezone(), date.and_hms_opt(end, 0, 0)?)
    }
}

struct Plan {
    due: Vec<(usize, u8)>,
    next: Option<NaiveDate>,
}

fn plan(settings: Settings, members: &[Member], today: NaiveDate) -> Plan {
    let mut plan = Plan {
        due: Vec::new(),
        next: None,
    };
    if !settings.enabled {
        return plan;
    }
    for (i, m) in members.iter().enumerate() {
        for (lead, on) in LEADS.into_iter().zip(settings.days) {
            if !on || m.reminded_days.contains(&lead) {
                continue;
            }
            let Some(day) = m.end.checked_sub_days(Days::new(lead.into())) else {
                continue;
            };
            if day < today || m.start.is_some_and(|start| start > day) {
                continue;
            }
            if day == today {
                plan.due.push((i, lead));
            } else if plan.next.is_none_or(|next| day < next) {
                plan.next = Some(day);
            }
        }
    }
    plan
}

fn notification(members: &[Member], due: &[(usize, u8)]) -> String {
    let mut lines = Vec::new();
    for &(index, days) in due.iter().take(3) {
        let member = &members[index];
        let mut chars = member.name.chars().filter(|c| !c.is_control());
        let mut name: String = chars.by_ref().take(22).collect();
        if chars.next().is_some() {
            name.push('…');
        }
        lines.push(format!(
            "{name} · {days} 天后到期（{}）",
            member.end.format("%m/%d")
        ));
    }
    if due.len() > 3 {
        lines.push(format!("另有 {} 项，请打开看板查看", due.len() - 3));
    }
    lines.join("\n")
}

fn submit(
    state: &RefCell<Store>,
    due: &[(usize, u8)],
    send: impl FnOnce(&str) -> bool,
    save: impl FnOnce(&Store) -> std::io::Result<()>,
) -> Result<(), &'static str> {
    let body = notification(&state.borrow().members, due);
    if !send(&body) {
        return Err("Windows 未接收通知，稍后重试。");
    }
    // Once Windows accepts the message, suppress duplicates even on a disk error.
    let mut saved = state.borrow_mut();
    for &(index, lead) in due {
        saved.members[index].reminded_days.push(lead);
    }
    save(&saved).map_err(|_| UNSAVED)
}

fn retry(ui: &Board, timer: &Timer, delay: Duration) {
    let weak = ui.as_weak();
    timer.start(TimerMode::SingleShot, delay, move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_check_reminders();
        }
    });
}

const RETRY: Duration = Duration::from_secs(300);
const UNSAVED: &str = "提醒已提交，记录保存失败，稍后重试。重启后可能重复提醒。";

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_NOTICES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

fn deliver(tray: Option<&tray::Tray>, body: &str) -> bool {
    #[cfg(test)]
    if TEST_NOTICES.with_borrow_mut(|sink| {
        if let Some(messages) = sink {
            messages.push(body.to_owned());
            return true;
        }
        false
    }) {
        return true;
    }
    tray.is_some_and(|t| t.notify("循日 · 会员即将到期", body))
}

fn can_notify() -> bool {
    #[cfg(test)]
    if TEST_NOTICES.with_borrow(Option::is_some) {
        return true;
    }
    tray::can_notify()
}

fn check(
    ui: &Board,
    data: &RefCell<Store>,
    tray: Option<&tray::Tray>,
    timer: &Timer,
    unsaved: &Cell<bool>,
) {
    timer.stop();
    ui.set_reminder_status("".into());
    // Acknowledged reminders are already excluded from plan(). Retry their
    // persistence independently, using the latest state and normal revision guard.
    if unsaved.get() {
        unsaved.set(crate::store::save(&data.borrow()).is_err());
        if unsaved.get() {
            ui.set_reminder_status(UNSAVED.into());
            retry(ui, timer, RETRY);
        }
    }
    let settings = data.borrow().reminders;
    if !settings.enabled {
        ui.set_reminder_summary("在到期前 1、3 或 7 天提醒，可多选。".into());
        return;
    }
    if !ui.invoke_sync_tray() {
        ui.set_reminder_summary("系统托盘不可用，稍后重试。".into());
        retry(ui, timer, RETRY);
        return;
    }
    let now = clock::now();
    let plan = plan(settings, &data.borrow().members, now.date_naive());
    let summary = plan.next.map_or_else(
        || "暂无待提醒的会员".to_string(),
        |d| format!("下次提醒 · {}", d.format("%Y 年 %m 月 %d 日")),
    );
    ui.set_reminder_summary(summary.into());
    if plan.due.is_empty() {
        return;
    }
    if let Some(end) = settings.quiet_end(&now) {
        let summary = if end.date_naive() == now.date_naive() {
            format!(
                "{} 项待提醒 · 今日 {} 结束免打扰",
                plan.due.len(),
                end.format("%H:%M")
            )
        } else {
            "已进入免打扰时段，次日按新日期检查。".into()
        };
        ui.set_reminder_summary(summary.into());
        if let Ok(delay) = (end - now).to_std() {
            retry(
                ui,
                timer,
                if unsaved.get() {
                    delay.min(RETRY)
                } else {
                    delay
                },
            );
        }
        return;
    }
    let result = if can_notify() {
        submit(
            data,
            &plan.due,
            |body| deliver(tray, body),
            |state| {
                let result = crate::store::save(state);
                unsaved.set(result.is_err());
                result
            },
        )
    } else {
        Err("Windows 暂不适合显示通知，稍后重试。")
    };
    match result {
        Ok(()) => {
            ui.set_reminder_status(format!("已向 Windows 提交 {} 项提醒。", plan.due.len()).into())
        }
        Err(message) => {
            ui.set_reminder_status(message.into());
            retry(ui, timer, RETRY);
        }
    }
}

pub fn bind(ui: &Board, data: &Rc<RefCell<Store>>, tray: Option<Rc<tray::Tray>>) {
    data.borrow().reminders.apply(ui);
    let weak = ui.as_weak();
    let state = data.clone();
    let timer = Timer::default();
    let shell = tray.clone();
    let unsaved = Cell::new(false);
    ui.on_check_reminders(move || {
        check(&weak.unwrap(), &state, shell.as_deref(), &timer, &unsaved)
    });
    let weak = ui.as_weak();
    let state = data.clone();
    ui.on_save_reminders(move || {
        let ui = weak.unwrap();
        let settings = Settings {
            enabled: ui.get_reminders_enabled(),
            days: [
                ui.get_remind_one(),
                ui.get_remind_three(),
                ui.get_remind_seven(),
            ],
            quiet: ui.get_quiet_hours(),
        };
        let mut next = state.borrow().clone();
        if !settings.days.contains(&true) {
            next.reminders.apply(&ui);
            ui.set_reminder_status("请至少选一个提醒日期，或关闭到期提醒。".into());
            return;
        }
        next.reminders = settings;
        if let Err(e) = persist(&state, next) {
            state.borrow().reminders.apply(&ui);
            ui.set_message(format!("提醒设置保存失败：{e}").into());
            return;
        }
        ui.set_message("".into());
        // check() also registers the icon when reminders are enabled.
        if !ui.get_reminders_enabled() {
            ui.invoke_sync_tray();
        }
        ui.invoke_check_reminders();
    });
    let weak = ui.as_weak();
    ui.on_test_notification(move || {
        let ui = weak.unwrap();
        if !ui.get_reminders_enabled() {
            return;
        }
        let message = if tray
            .as_ref()
            .is_some_and(|t| t.notify("循日 · 测试通知", "到期提醒已开启。这是一条测试通知。"))
        {
            "已提交测试通知。若未显示，请检查 Windows 通知设置。"
        } else {
            "测试通知提交失败，请检查系统托盘。"
        };
        ui.set_reminder_status(message.into());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn member(remaining: i64) -> Member {
        Member {
            uid: None,
            icon: String::new(),
            platform: None,
            id: 1,
            name: "测试会员".into(),
            start: None,
            end: date() + chrono::Duration::days(remaining),
            pinned: false,
            period: None,
            reminded_days: vec![],
            payments: Default::default(),
        }
    }
    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2028, 2, 29).unwrap()
    }

    #[test]
    fn only_configured_days_of_active_members_are_due() {
        let mut members = [-1, 0, 1, 2, 3, 7, 8, 7].map(member);
        members[7].start = date().succ_opt();
        let mut settings = Settings::default();
        assert!(plan(settings, &members, date()).due.is_empty());
        settings.enabled = true;
        assert_eq!(plan(settings, &members, date()).due, [(4, 3)]);
        settings.days = [true; 3];
        let p = plan(settings, &members, date());
        assert_eq!(p.due, [(2, 1), (4, 3), (5, 7)]);
        assert_eq!(p.next, date().succ_opt());
        members[5].reminded_days.push(7);
        assert_eq!(plan(settings, &members, date()).due, [(2, 1), (4, 3)]);
        assert!(
            plan(settings, &members, date() + Days::new(4))
                .due
                .contains(&(5, 3))
        );
    }
    #[test]
    fn quiet_hours_cross_midnight_and_end_on_the_minute() {
        let at = |day, h, m| Utc.with_ymd_and_hms(2028, 2, day, h, m, 0).unwrap();
        let mut settings = Settings::default();
        assert!(settings.quiet_end(&at(28, 21, 59)).is_none());
        assert_eq!(settings.quiet_end(&at(28, 22, 0)), Some(at(29, 8, 0)));
        assert_eq!(settings.quiet_end(&at(29, 7, 59)), Some(at(29, 8, 0)));
        assert!(settings.quiet_end(&at(29, 8, 0)).is_none());
        settings.quiet = 1;
        assert_eq!(settings.quiet_end(&at(28, 23, 0)), Some(at(29, 9, 0)));
        settings.quiet = 2;
        assert!(settings.quiet_end(&at(29, 0, 0)).is_none());
    }
    #[test]
    fn one_notification_and_no_duplicate_after_reload() {
        let mut state: Store = serde_json::from_str(r#"{"version":1,"members":[]}"#).unwrap();
        state.reminders.enabled = true;
        for id in 1..=4 {
            let mut m = member(3);
            m.id = id;
            m.name = "🌙".repeat(100);
            state.members.push(m);
        }
        let due = plan(state.reminders, &state.members, date()).due;
        let state = RefCell::new(state);
        assert!(submit(&state, &due, |_| false, |_| panic!()).is_err());
        assert!(
            state
                .borrow()
                .members
                .iter()
                .all(|m| m.reminded_days.is_empty())
        );
        let mut bytes = vec![];
        submit(
            &state,
            &due,
            |body| {
                assert!(body.contains("另有 1 项"));
                assert!(body.encode_utf16().count() < 256);
                true
            },
            |saved| {
                bytes = serde_json::to_vec(saved).unwrap();
                Ok(())
            },
        )
        .unwrap();
        let restored: Store = serde_json::from_slice(&bytes).unwrap();
        assert!(
            plan(restored.reminders, &restored.members, date())
                .due
                .is_empty()
        );
    }
}
