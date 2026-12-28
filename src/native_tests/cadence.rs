//! Paint completion timestamps in isolated, fixed-length motion windows.
// No snapshots or disk writes during sampling. WM_PAINT is not DWM presentation.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn requested() -> bool {
    std::env::var_os("DAYWARD_CADENCE_TEST").is_some()
}

pub(super) fn start(ui: &Board) {
    ui.global::<Theme>().set_reduce_motion(false);
    ui.window().set_size(slint::LogicalSize::new(780., 570.));
    let ui = ui.clone_strong();
    slint::Timer::single_shot(Duration::from_millis(850), move || {
        let Ok(hwnd) = desktop::hwnd(ui.window()) else {
            return abort_probe("missing board".into());
        };
        if !interaction::attach(hwnd) {
            return abort_probe("paint hook unavailable".into());
        }
        step(ui, 0);
    });
}

fn step(ui: Board, n: usize) {
    let _ = interaction::take_paints();
    let start = Instant::now();
    let (label, ms) = match n {
        0 => {
            ui.set_desktop_view(true);
            ("section", 320)
        }
        1 => {
            ui.set_desktop_view(false);
            ("home", 320)
        }
        2 => {
            ui.invoke_pick_member("2".into());
            ("ring", 320)
        }
        3 => {
            ui.invoke_pick_member("1".into());
            ("ring-reverse", 60)
        }
        4 => {
            ui.invoke_pick_member("2".into());
            ("ring-return", 320)
        }
        5 => {
            ui.invoke_create();
            ui.set_end(DateParts {
                year: 2028,
                month: 1,
                day: 31,
            });
            ("sheet", 300)
        }
        6 => {
            interaction::click(&ui, 387., 332.);
            ("wheel", 280)
        }
        7 => {
            interaction::click(&ui, 387., 265.);
            ("wheel-reverse", 60)
        }
        8 => {
            interaction::click(&ui, 387., 332.);
            ("wheel-return", 300)
        }
        9 => {
            ui.set_editing(false);
            ("dismiss", 240)
        }
        10 => {
            ui.invoke_edit(0);
            ("reopen", 60)
        }
        11 => {
            ui.set_editing(false);
            ("interrupt", 240)
        }
        _ => {
            if let Ok(hwnd) = desktop::hwnd(ui.window()) {
                interaction::detach(hwnd);
            }
            ui.global::<Theme>().set_reduce_motion(true);
            ui.invoke_create();
            if ui.get_sheet() != 1. || ui.get_lift() != 0. {
                return abort_probe("reduced motion opening".into());
            }
            ui.set_editing(false);
            if ui.get_sheet() != 0. {
                return abort_probe("reduced motion dismiss".into());
            }
            slint::quit_event_loop().unwrap();
            return;
        }
    };
    slint::Timer::single_shot(Duration::from_millis(ms), move || {
        let times: Vec<_> = interaction::take_paints()
            .into_iter()
            .filter(|&p| p >= start)
            .map(|p| (p - start).as_micros())
            .collect();
        eprintln!("cadence_us {label} {times:?}");
        let valid = match n {
            0 => ui.get_desktop_view() && ui.get_travel() == 0.,
            1 => !ui.get_desktop_view() && ui.get_travel() == 0.,
            2 | 4 => ui.get_detail().member_key == "2" && ui.get_detail().percent == 40,
            3 => ui.get_detail().member_key == "1",
            5 => ui.get_editing() && ui.get_sheet() == 1.,
            6 | 8 => {
                ui.get_end()
                    == DateParts {
                        year: 2028,
                        month: 2,
                        day: 29,
                    }
            }
            7 => {
                ui.get_end()
                    == DateParts {
                        year: 2028,
                        month: 1,
                        day: 29,
                    }
            }
            9 | 11 => !ui.get_editing() && ui.get_sheet() == 0.,
            10 => ui.get_sheet() > 0. && ui.get_sheet() < 1.,
            _ => false,
        };
        if !valid || times.is_empty() || ui.get_lift() != 0. {
            return abort_probe(format!(
                "motion {label}, valid={valid}, date={:?}, lift={}, sheet={}",
                ui.get_end(),
                ui.get_lift(),
                ui.get_sheet()
            ));
        }
        step(ui, n + 1);
    });
}
