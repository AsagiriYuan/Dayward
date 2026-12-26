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
        save_billing_shot(&ui, "studio-light");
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
        ui.set_scheme(1);
        slint::Timer::single_shot(Duration::from_millis(480), move || {
            save_billing_shot(&ui, "studio-dark");
            ui.set_scheme(0);
            ui.window().set_size(slint::LogicalSize::new(780., 570.));
            slint::Timer::single_shot(Duration::from_millis(380), move || {
                save_billing_shot(&ui, "studio-compact");
                board_click(&ui, 575., 298.);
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
                    ui.set_detail_open(false);
                    save_billing_shot(&ui, "studio-list");
                    slint::quit_event_loop().unwrap();
                });
            });
        });
    });
}
