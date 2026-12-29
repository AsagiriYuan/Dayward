//! Simulated local wall time, real Slint timers and isolated Windows tray events.
use super::*;
use chrono::{Local, TimeZone};
use std::{fs, time::Duration};

pub fn requested() -> bool {
    std::env::var_os("DAYWARD_ROLLOVER_TEST").is_some()
}

fn at(month: u32, day: u32, h: u32, m: u32, s: u32) {
    let time = Local.with_ymd_and_hms(2028, month, day, h, m, s).unwrap();
    clock::TEST_TIME.set(Some(time));
}

pub fn seed() {
    at(2, 28, 23, 59, 59);
    reminders::TEST_NOTICES.replace(Some(Vec::new()));
    let mut data = store::load().unwrap();
    data.appearance = 3;
    data.reminders.enabled = true;
    data.members = serde_json::from_str(
        r#"[
        {"id":1,"name":"月末","end":"2028-02-29","pinned":true},
        {"id":2,"name":"闰日提醒","end":"2028-03-03","pinned":false},
        {"id":3,"name":"三月提醒","end":"2028-03-04","pinned":false}
    ]"#,
    )
    .unwrap();
    store::save(&data).unwrap();
}

fn count() -> usize {
    reminders::TEST_NOTICES.with_borrow(|sink| sink.as_ref().unwrap().len())
}

pub fn start(ui: Board, card: Card, tray: Rc<tray::Tray>) {
    ui.set_picked_date("2028-02-29".into());
    ui.invoke_filter_changed();
    // The clock already scheduled midnight one second after initialization.
    at(2, 29, 0, 0, 0);
    slint::Timer::single_shot(Duration::from_millis(1450), move || {
        if card.get_items().row_data(0).is_none_or(|r| r.days != 0)
            || ui.get_detail().days != 0
            || !ui.get_reminder_summary().contains("08:00")
            || count() != 0
            || ui.get_scheme() != 1
        {
            return abort_probe(format!(
                "midnight refresh failed: {}",
                ui.get_reminder_summary()
            ));
        }
        at(2, 29, 7, 59, 59);
        tray.simulate_resume();
        slint::Timer::single_shot(Duration::from_millis(300), move || {
            if count() != 0 || ui.get_scheme() != 0 {
                return abort_probe("early notification or stale theme after resume".into());
            }
            test_quiet_end(ui, card, tray);
        });
    });
}

fn test_quiet_end(ui: Board, card: Card, tray: Rc<tray::Tray>) {
    // Simulate an external save between the reminder and its disk acknowledgement.
    let path = store::path().unwrap();
    let original = fs::read(&path).unwrap();
    let mut external = original.clone();
    external.push(b' ');
    fs::write(&path, &external).unwrap();
    at(2, 29, 8, 0, 0);
    slint::Timer::single_shot(Duration::from_millis(1150), move || {
        if count() != 1
            || fs::read(&path).unwrap() != external
            || !ui.get_reminder_status().contains("保存失败")
        {
            return abort_probe(format!("quiet-end conflict: {}", ui.get_reminder_status()));
        }
        ui.invoke_check_reminders();
        if count() != 1 || fs::read(&path).unwrap() != external {
            return abort_probe("notification repeated or external edit overwritten".into());
        }
        fs::write(&path, original).unwrap();
        tray.simulate_resume();
        slint::Timer::single_shot(Duration::from_millis(300), move || {
            if count() != 1 || !recorded(2) {
                return abort_probe(
                    "resume did not persist the accepted notification exactly once".into(),
                );
            }
            at(3, 1, 9, 0, 0);
            tray.simulate_resume();
            tray.invoke(tray::Action::ClockChanged);
            slint::Timer::single_shot(Duration::from_millis(400), move || {
                if ui.get_picked_date() != "2028-02-29"
                    || ui.get_month_offset() != -1
                    || !ui.get_detail().expired
                    || ui.get_rows().row_count() != 1
                    || !card.get_items().row_data(0).is_some_and(|r| r.expired)
                    || count() != 2
                    || !recorded(3)
                {
                    return abort_probe(format!(
                        "month rollover: {} / {} messages",
                        ui.get_month_title(),
                        count()
                    ));
                }
                ui.invoke_turn_month(0);
                if ui.get_month_offset() != 0 || !ui.get_picked_date().is_empty() {
                    return abort_probe("could not return to current month".into());
                }
                slint::quit_event_loop().unwrap();
            });
        });
    });
}

fn recorded(id: u64) -> bool {
    store::load().is_ok_and(|data| {
        data.members
            .iter()
            .any(|m| m.id == id && m.reminded_days == [3])
    })
}

pub fn verify() {
    let messages = reminders::TEST_NOTICES.take().unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].contains("闰日提醒") && messages[1].contains("三月提醒"));
    assert!(recorded(2) && recorded(3));
}
