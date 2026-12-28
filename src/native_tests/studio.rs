//! Isolated Studio smoke test. Uses the disposable profile of native_flow.
use super::*;
use std::time::Duration;

pub(super) fn seed() {
    let mut data = store::load().unwrap();
    data.appearance = 0;
    for (i, (name, days, amount)) in [
        ("夸克网盘", 9, "18.90"),
        ("哔哩哔哩大会员", 12, "25"),
        ("ChatGPT Plus", 17, "138"),
        ("iCloud+", 22, "6"),
        ("Spotify", 26, "35"),
        ("网易云音乐", -3, "12"),
    ]
    .into_iter()
    .enumerate()
    {
        let end = today() + chrono::Duration::days(days);
        let mut payments = spending::Payments::default();
        payments.update(amount, None).unwrap();
        data.members.push(store::Member {
            id: (i + 1) as u64,
            uid: None,
            name: name.into(),
            end,
            start: (i != 3).then_some(end - chrono::Days::new(30)),
            period: None,
            icon: String::new(),
            platform: None,
            pinned: i == 0,
            reminded_days: vec![],
            payments,
        });
    }
    data.protect_payments();
    store::save(&data).unwrap();
}

pub(super) fn start(ui: &Board, card: Card) {
    let ui = ui.clone_strong();
    ui.window().set_size(slint::LogicalSize::new(1120., 760.));
    slint::Timer::single_shot(Duration::from_millis(900), move || {
        // A scale set while compiling Slint can freeze the UI at the wrong DPI.
        if let Ok(value) = std::env::var("SLINT_SCALE_FACTOR") {
            let Ok(scale_factor) = value.parse::<f32>() else {
                return abort_probe(format!("invalid test scale {value}"));
            };
            let size = ui.window().size().to_logical(ui.window().scale_factor());
            if ui.window().scale_factor() != scale_factor
                || (size.width - 1120.).abs() > 1.
                || (size.height - 760.).abs() > 1.
            {
                return abort_probe(format!(
                    "unexpected Studio viewport {size:?} at {scale_factor}"
                ));
            }
        }
        ui.global::<Theme>().set_reduce_motion(false);
        board_click(&ui, 88., 670.);
        calendar_frame(ui, 0, card);
    });
}

// Sample the rendered header, including a reversal before the close has settled.
fn calendar_frame(ui: Board, step: usize, card: Card) {
    let delay = [90, 320, 65, 330][step];
    slint::Timer::single_shot(Duration::from_millis(delay), move || {
        let shot = ui.window().take_snapshot().unwrap();
        let scale = ui.window().scale_factor();
        let px = |n: u32| (n as f32 * scale).round() as usize;
        let pixels = shot.as_bytes();
        let stride = shot.width() as usize * 4;
        let bg = &pixels[px(400) * stride..][..3];
        let top = (430..690).find(|y| {
            let row = &pixels[px(*y) * stride..];
            row[px(14) * 4..px(198) * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[..3].iter().zip(bg).any(|(a, b)| a.abs_diff(*b) > 24))
        });
        let Some(y) = top else {
            save_billing_shot(&ui, "calendar-missing");
            return abort_probe(format!(
                "missing calendar header at step {step}, scale {scale}, size {:?}",
                shot.size()
            ));
        };
        eprintln!("calendar frame {step}: y={y}");
        save_billing_shot(&ui, &format!("calendar-frame-{step}"));
        if step.is_multiple_of(2) {
            if !(442..650).contains(&y) {
                return abort_probe(format!("calendar transition skipped at step {step}: {y}"));
            }
        } else if y > 455 {
            return abort_probe("calendar did not settle".into());
        }
        match step {
            1 => board_click(&ui, 134., 454.),
            2 => send_key(&ui, slint::platform::Key::Return),
            3 => {
                ui.global::<Theme>().set_reduce_motion(true);
                board_click(&ui, 134., 454.);
                check_studio(ui, card);
                return;
            }
            _ => {}
        }
        calendar_frame(ui, step + 1, card);
    });
}

fn check_studio(ui: Board, card: Card) {
    slint::Timer::single_shot(Duration::ZERO, move || {
        save_billing_shot(&ui, "studio-light");
        capture_preferences(&ui, "light");
        ui.set_desktop_view(true);
        board_click(&ui, 490., 410.);
        if !ui.get_all_rows().row_data(5).unwrap().pinned || ui.get_desktop_count() != 2 {
            return abort_probe("widget footer clipped the sixth subscription".into());
        }
        board_click(&ui, 490., 410.);
        if ui.get_desktop_count() != 1 {
            return abort_probe("widget row did not toggle back".into());
        }
        ui.set_desktop_view(false);
        board_click(&ui, 88., 670.);
        // Moving from the toggle to a month arrow must not leave a pointer focus outline.
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(159., 454.),
            });
        save_billing_shot(&ui, "calendar");
        board_click(&ui, 159., 454.);
        if ui.get_month_offset() != -1 {
            return abort_probe("previous month arrow missed".into());
        }
        board_click(&ui, 185., 454.);
        if ui.get_month_offset() != 0 {
            return abort_probe("next month arrow missed".into());
        }
        board_click(&ui, 134., 454.);
        ui.set_spending_open(true);
        save_billing_shot(&ui, "ledger");
        board_click(&ui, 510., 597.);
        if ui.get_bill_item().member_key != "4" {
            return abort_probe("last ledger row clipped".into());
        }
        board_click(&ui, 318., 38.);
        board_click(&ui, 510., 286.);
        if ui.get_bill_item().member_key != "3" {
            return abort_probe("ledger rank does not map to ChatGPT".into());
        }
        save_billing_shot(&ui, "ledger-detail");
        board_click(&ui, 990., 38.);
        if ui.get_spending_open() || ui.get_detail().member_key != "3" {
            return abort_probe("ledger deep link".into());
        }
        // Exercise the actual detail controls after selecting a non-first row.
        board_click(&ui, 350., 270.);
        let chosen = ui.get_detail();
        if chosen.member_key != "2"
            || chosen.percent != 40
            || chosen.paid != "25.00"
            || chosen.pinned
        {
            return abort_probe("detail did not follow the selected subscription".into());
        }
        for expected in [true, false] {
            board_click(&ui, 1030., 534.);
            if ui.get_detail().member_key != "2"
                || ui.get_detail().pinned != expected
                || store::load()
                    .unwrap()
                    .members
                    .iter()
                    .find(|m| m.id == 2)
                    .unwrap()
                    .pinned
                    != expected
            {
                return abort_probe("detail widget toggle did not persist".into());
            }
            if expected {
                save_billing_shot(&ui, "detail-pinned");
            }
        }
        // Hover must leave the countdown readable. Compare only the ring center.
        let countdown = || {
            let shot = ui.window().take_snapshot().unwrap();
            let scale = ui.window().scale_factor();
            let px = |n: u32| (n as f32 * scale).round() as usize;
            shot.as_bytes()
                .chunks_exact(shot.width() as usize * 4)
                .skip(px(182))
                .take(px(94))
                .flat_map(|row| row[px(798) * 4..px(924) * 4].iter().copied())
                .collect::<Vec<_>>()
        };
        let before_hover = countdown();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(861., 228.),
            });
        if countdown() != before_hover {
            return abort_probe("hover changed the remaining days".into());
        }
        save_billing_shot(&ui, "detail-hover");
        for (id, name) in [("4", "detail-undated"), ("6", "detail-expired")] {
            ui.invoke_pick_member(id.into());
            if ui.get_detail().fraction >= 0. || ui.get_detail().member_key != id {
                return abort_probe("unknown or expired term retained progress".into());
            }
            save_billing_shot(&ui, name);
        }
        ui.invoke_pick_member(chosen.member_key.clone());
        board_click(&ui, 1060., 50.);
        if !ui.get_editing() || ui.get_member_name() != chosen.label || ui.get_renewing() {
            return abort_probe("detail edit targeted the wrong subscription".into());
        }
        save_billing_shot(&ui, "edit-wide");
        send_key(&ui, slint::platform::Key::Escape);
        board_click(&ui, 850., 602.);
        if !ui.get_renewing() || ui.get_member_name() != chosen.label {
            return abort_probe("detail renewal targeted the wrong subscription".into());
        }
        save_billing_shot(&ui, "renew-wide");
        send_key(&ui, slint::platform::Key::Escape);
        send_key(&ui, slint::platform::Key::Escape);
        if ui.get_editing() || ui.get_detail().member_key != "2" {
            return abort_probe("detail lost selection after cancelling renewal".into());
        }
        ui.invoke_pick_member("1".into());
        let items = card.get_items();
        let before = std::fs::read(store::path().unwrap()).unwrap();
        ui.set_query("plus".into());
        ui.invoke_filter_changed();
        if ui.get_rows().row_count() != 1
            || ui.get_detail().member_key != "3"
            || card.get_items() != items
        {
            return abort_probe("search projection or card identity changed".into());
        }
        ui.set_query(Default::default());
        ui.invoke_filter_changed();
        ui.invoke_pick_member("1".into());
        if std::fs::read(store::path().unwrap()).unwrap() != before {
            return abort_probe("browsing modified the store".into());
        }
        ui.set_appearance(1);
        ui.set_scheme(1);
        slint::Timer::single_shot(Duration::from_millis(480), move || {
            save_billing_shot(&ui, "studio-dark");
            capture_long_title(&ui, "long-dark");
            capture_preferences(&ui, "dark");
            ui.set_spending_open(true);
            save_billing_shot(&ui, "ledger-dark");
            ui.set_spending_open(false);
            ui.set_appearance(0);
            ui.set_scheme(0);
            ui.window().set_size(slint::LogicalSize::new(780., 570.));
            slint::Timer::single_shot(Duration::from_millis(380), move || {
                save_billing_shot(&ui, "studio-compact");
                capture_long_title(&ui, "long-compact");
                capture_preferences(&ui, "compact");
                ui.invoke_create();
                save_billing_shot(&ui, "add");
                if let Err(error) = verify_dates(&ui) {
                    return abort_probe(error.into());
                }
                ui.invoke_create();
                ui.set_date_mode(1);
                save_billing_shot(&ui, "period");
                ui.set_choosing_icon(true);
                save_billing_shot(&ui, "picker");
                ui.set_editing(false);
                ui.invoke_edit(0);
                save_billing_shot(&ui, "edit");
                ui.set_more_options(true);
                save_billing_shot(&ui, "options");
                ui.set_editing(false);
                board_click(&ui, 575., 474.);
                if !ui.get_renewing() {
                    return abort_probe("compact renewal action unreachable".into());
                }
                ui.set_renew_paid("9.99".into());
                ui.invoke_commit();
                if ui.get_editing()
                    || ui.get_detail().member_key != "1"
                    || ui.get_detail().source == 0
                    || ui.get_detail().paid != "28.89"
                    || store::load()
                        .unwrap()
                        .members
                        .iter()
                        .find(|m| m.id == 1)
                        .unwrap()
                        .payments
                        .amount()
                        != "28.89"
                {
                    return abort_probe("renewal lost selection or payment".into());
                }
                ui.window().set_size(slint::LogicalSize::new(490., 355.));
                slint::Timer::single_shot(Duration::from_millis(460), move || {
                    ui.set_receipt(Default::default());
                    save_billing_shot(&ui, "studio-narrow");
                    capture_long_title(&ui, "long-narrow");
                    board_click(&ui, 98., 25.);
                    if ui.get_detail_open() {
                        return abort_probe("narrow back action unreachable".into());
                    }
                    slint::Timer::single_shot(Duration::from_millis(100), move || {
                        narrow_keyboard(ui);
                    });
                });
            });
        });
    });
}

fn narrow_keyboard(ui: Board) {
    use slint::platform::Key;
    let rows = ui.get_rows();
    let current = ui.get_detail().member_key;
    let index = rows.iter().position(|r| r.member_key == current).unwrap();
    let previous = rows.row_data(index - 1).unwrap().member_key;
    send_key(&ui, Key::UpArrow);
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        send_key(&ui, Key::Return);
        if !ui.get_detail_open() || ui.get_detail().member_key != previous {
            return abort_probe("narrow keyboard focus did not follow selection".into());
        }
        send_key(&ui, Key::Escape);
        if ui.get_detail_open() {
            return abort_probe("narrow Escape did not return to list".into());
        }
        save_billing_shot(&ui, "studio-list");
        capture_preferences(&ui, "small");
        ui.set_spending_open(true);
        save_billing_shot(&ui, "ledger-small");
        ui.invoke_open_receipts("1".into());
        save_billing_shot(&ui, "history-small");
        if ui.get_bill_entries().row_count() != 2 || ui.get_bill_item().amount != "28.89" {
            return abort_probe("receipt history".into());
        }
        ui.invoke_bill_action("1".into(), 2);
        ui.set_renew_paid("2.11".into());
        save_billing_shot(&ui, "renew-small");
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        if !ui.window().is_visible() || !ui.get_discarding() {
            return abort_probe("close lost the pending renewal".into());
        }
        save_billing_shot(&ui, "renew-close-small");
        board_click(&ui, 402., 312.);
        if ui.get_discarding() || !ui.get_renewing() || ui.get_renew_paid() != "2.11" {
            return abort_probe("continue lost the pending payment".into());
        }
        if !ui.get_renewing()
            || ui.invoke_projected_total(ui.get_paid_amount(), ui.get_renew_paid())
                != "续费后累计 ¥ 31.00"
        {
            return abort_probe("projection".into());
        }
        ui.invoke_commit();
        ui.invoke_commit();
        if ui.get_bill_item().member_key != "1"
            || ui.get_bill_item().amount != "31.00"
            || ui.get_bill_entries().row_count() != 3
            || ui.get_spending_total() != "247.00"
        {
            return abort_probe("double submit or wrong ledger selection".into());
        }
        ui.set_renewing(false);
        ui.set_spending_open(false);
        ui.invoke_create();
        save_billing_shot(&ui, "add-small");
        ui.set_member_name("缩放测试".into());
        ui.set_paid_amount("12.34".into());
        ui.set_more_options(true);
        board_click(&ui, 341., 192.);
        slint::Timer::single_shot(Duration::from_millis(110), move || {
            save_billing_shot(&ui, "wheel-small");
            if ui.get_open_date() != 2 || ui.get_more_options() {
                return abort_probe("compact date did not take over editor".into());
            }
            resize_open_picker(ui, 0);
        });
    });
}

fn resize_open_picker(ui: Board, step: usize) {
    let sizes = [
        (722., 510., "wheel-regular"),
        (721., 509., "wheel-compact"),
        (490., 355., "wheel-restored"),
    ];
    let (width, height, shot) = sizes[step];
    ui.window().set_size(slint::LogicalSize::new(width, height));
    slint::Timer::single_shot(Duration::from_millis(220), move || {
        save_billing_shot(&ui, shot);
        let size = ui.window().size().to_logical(ui.window().scale_factor());
        if (size.height - height).abs() > 1.
            || (size.width - width).abs() > 1.
            || ui.get_open_date() != 2
        {
            return abort_probe(format!("picker lost on resize {shot}: {size:?}"));
        }
        if step + 1 < sizes.len() {
            return resize_open_picker(ui, step + 1);
        }
        board_click(&ui, 240., 249.);
        if ui.get_open_date() != 0
            || ui.get_member_name() != "缩放测试"
            || ui.get_paid_amount() != "12.34"
        {
            return abort_probe("compact date did not close with draft intact".into());
        }
        save_billing_shot(&ui, "draft-restored");
        if std::env::var_os("DAYWARD_MAXIMIZE_TEST").is_some() {
            ui.set_editing(false);
            ui.window().set_maximized(true);
            slint::Timer::single_shot(Duration::from_millis(500), move || {
                if !ui.window().is_maximized() {
                    return abort_probe("maximize was not applied".into());
                }
                save_billing_shot(&ui, "maximized");
                ui.window().set_maximized(false);
                slint::Timer::single_shot(Duration::from_millis(500), move || {
                    let size = ui.window().size().to_logical(ui.window().scale_factor());
                    if ui.window().is_maximized()
                        || (size.width - 490.).abs() > 1.
                        || (size.height - 355.).abs() > 1.
                    {
                        return abort_probe(format!("window size not restored: {size:?}"));
                    }
                    save_billing_shot(&ui, "restored");
                    slint::quit_event_loop().unwrap();
                });
            });
        } else {
            slint::quit_event_loop().unwrap();
        }
    });
}

fn send_key(ui: &Board, k: slint::platform::Key) {
    use slint::platform::WindowEvent;
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: k.into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: k.into() });
}

// Exercise the actual date picker and draft in the 780 × 570 logical viewport.
fn verify_dates(ui: &Board) -> Result<(), &'static str> {
    use slint::platform::Key;
    let key = |k| send_key(ui, k);
    let date = |year, month, day| DateParts { year, month, day };
    let before = std::fs::read(store::path().unwrap()).unwrap();
    ui.set_member_name("周期边界".into());
    ui.set_end(date(2028, 1, 31));
    board_click(ui, 387., 332.);
    if ui.get_end() != date(2028, 2, 29) {
        return Err("month did not clamp to leap day");
    }
    key(Key::LeftArrow);
    key(Key::UpArrow);
    if ui.get_end() != date(2027, 2, 28) {
        return Err("year did not clamp to February 28");
    }
    board_click(ui, 230., 210.);
    if !ui.get_has_start() || ui.get_open_date() != 1 {
        return Err("missing start selection");
    }
    ui.set_start(date(2027, 3, 1));
    ui.invoke_commit();
    if !ui.get_editing() || !ui.get_message().contains("开通日") {
        return Err("reversed dates accepted");
    }
    board_click(ui, 201., 366.);
    if ui.get_has_start() || ui.get_end() != date(2027, 2, 28) {
        return Err("clear changed end");
    }
    board_click(ui, 571., 365.);
    if ui.get_end() != parts(today()) {
        return Err("today shortcut failed");
    }
    let file = store::path().unwrap();
    let external = include_bytes!("../../tests/fixtures/format-3.json");
    std::fs::write(&file, external).unwrap();
    ui.invoke_commit();
    if !ui.get_editing()
        || ui.get_member_name() != "周期边界"
        || !ui.get_message().contains("主存档已更改")
        || std::fs::read(&file).unwrap() != external
        || ui.get_all_rows().row_count() != 6
    {
        return Err("stale save overwrote external changes or lost draft");
    }
    save_billing_shot(ui, "disk-conflict");
    std::fs::write(&file, &before).unwrap();
    board_click(ui, 473., 528.);
    if !ui.get_discarding() {
        return Err("dirty cancel skipped confirmation");
    }
    board_click(ui, 565., 528.);
    if ui.get_discarding() || ui.get_member_name() != "周期边界" {
        return Err("draft lost on resume");
    }
    board_click(ui, 473., 528.);
    board_click(ui, 462., 528.);
    if ui.get_editing() || std::fs::read(store::path().unwrap()).unwrap() != before {
        return Err("cancel persisted draft");
    }
    Ok(())
}

fn capture_long_title(ui: &Board, name: &str) {
    let original = ui.get_detail();
    let mut long = original.clone();
    long.label = "家庭共享 · Microsoft 365 家庭版｜年度订阅 · 长名称测试".into();
    long.paid = "42949672.95".into();
    ui.set_detail(long);
    save_billing_shot(ui, name);
    ui.set_detail(original);
}

fn capture_preferences(ui: &Board, suffix: &str) {
    let snap = |name: &str| save_billing_shot(ui, &format!("{name}-{suffix}"));
    ui.set_settings_view(true);
    snap("preferences");
    if (suffix == "dark") != ui.global::<Theme>().get_dark() {
        return abort_probe(format!("unexpected theme in {suffix}"));
    }
    use slint::platform::Key;
    let x = ui
        .window()
        .size()
        .to_logical(ui.window().scale_factor())
        .width
        - 280.;
    board_click(ui, x, 38.);
    send_key(ui, Key::RightArrow);
    if !ui.get_reminder_view() {
        return abort_probe("settings Right lost focus".into());
    }
    send_key(ui, Key::End);
    if !ui.get_backup_view() {
        return abort_probe("settings End missed backup".into());
    }
    send_key(ui, Key::LeftArrow);
    if !ui.get_reminder_view() {
        return abort_probe("settings Left missed reminders".into());
    }
    send_key(ui, Key::Home);
    if ui.get_reminder_view() || ui.get_backup_view() {
        return abort_probe("settings Home missed general".into());
    }
    ui.set_reminder_view(true);
    snap("notifications");
    ui.set_reminders_enabled(true);
    snap("enabled");
    ui.set_reminders_enabled(false);
    ui.set_reminder_view(false);
    ui.set_backup_view(true);
    snap("backup");
    ui.set_backup_view(false);
    ui.set_settings_view(false);
    ui.set_desktop_view(true);
    snap("widgets");
    ui.set_style_view(true);
    snap("style");
    ui.set_style_view(false);
    ui.set_desktop_view(false);
}
