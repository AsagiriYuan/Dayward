//! Isolated 500-row input benchmark. WM_PAINT completion is not display presentation.
use super::*;
use slint::platform::{PointerEventButton, WindowEvent};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::WM_PAINT,
    },
};

const HOOK: usize = 0x4457;
const COUNT: usize = 500;
pub(super) fn requested() -> bool {
    std::env::var_os("DAYWARD_INTERACTION_TEST").is_some()
}

pub(super) fn seed() {
    let mut data = store::load().unwrap();
    data.appearance = 0;
    let now = today();
    for i in 1..=COUNT {
        data.members.push(store::Member {
            id: i as u64,
            uid: None,
            name: format!("订阅 {i:03} · Dayward 长名称测试"),
            start: Some(now),
            end: now + chrono::Days::new(i as u64),
            icon: String::new(),
            platform: None,
            pinned: false,
            period: None,
            reminded_days: vec![],
            payments: Default::default(),
        });
    }
    store::save(&data).unwrap();
}

thread_local! {static PAINTS:RefCell<Vec<Instant>>=const{RefCell::new(Vec::new())};}
unsafe extern "system" fn paint(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, msg, w, l) };
    if msg == WM_PAINT {
        PAINTS.with_borrow_mut(|v| v.push(Instant::now()));
    }
    result
}

pub(super) fn attach(hwnd: HWND) -> bool {
    unsafe { SetWindowSubclass(hwnd, Some(paint), HOOK, 0) != 0 }
}

pub(super) fn detach(hwnd: HWND) {
    unsafe {
        RemoveWindowSubclass(hwnd, Some(paint), HOOK);
    }
}

pub(super) fn take_paints() -> Vec<Instant> {
    PAINTS.with_borrow_mut(std::mem::take)
}

pub(super) fn start(ui: &Board) {
    ui.global::<Theme>().set_reduce_motion(false);
    ui.window().set_size(slint::LogicalSize::new(1120., 760.));
    let ui = ui.clone_strong();
    slint::Timer::single_shot(Duration::from_millis(850), move || {
        let Ok(hwnd) = desktop::hwnd(ui.window()) else {
            return abort_probe("no board".into());
        };
        if ui.get_rows().row_count() != COUNT || !attach(hwnd) {
            return abort_probe("interaction setup failed".into());
        }
        eprintln!(
            "viewport {:?}, scale {}",
            ui.window().size(),
            ui.window().scale_factor()
        );
        navigate(ui, 0);
    });
}

pub(super) fn click(ui: &Board, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
}

fn report(kind: &str, start: Instant) -> bool {
    let paints = take_paints();
    let times: Vec<_> = paints
        .iter()
        .filter(|&&p| p >= start)
        .map(|&p| (p - start).as_micros())
        .collect();
    eprintln!("paint_us {kind} {times:?}");
    !times.is_empty()
}

fn navigate(ui: Board, n: usize) {
    let desktop = n.is_multiple_of(2);
    let rapid = n >= 12;
    let t = Instant::now();
    click(&ui, 88., if desktop { 210. } else { 112. });
    if ui.get_desktop_view() != desktop {
        return abort_probe(format!("navigation {n} lost"));
    }
    let delay = if !rapid || n == 31 { 320 } else { 55 };
    slint::Timer::single_shot(Duration::from_millis(delay), move || {
        let kind = if rapid {
            "rapid"
        } else if desktop {
            "desktop"
        } else {
            "home"
        };
        if !report(kind, t) {
            return abort_probe(format!("missing paint {n}"));
        }
        if n == 31 {
            scroll(ui, Vec::with_capacity(100), Instant::now());
        } else {
            navigate(ui, n + 1);
        }
    });
}

fn scroll(ui: Board, mut inputs: Vec<Instant>, start: Instant) {
    let n = inputs.len();
    if n == 100 {
        // A slower input cadence can increase inter-paint gaps without increasing latency.
        // Associate each event with the first completed paint before the next input.
        let latency: Vec<_> = PAINTS.with_borrow(|paints| {
            inputs
                .iter()
                .enumerate()
                .map(|(i, &t)| {
                    paints
                        .get(paints.partition_point(|p| *p < t))
                        .filter(|p| inputs.get(i + 1).is_none_or(|next| *p < next))
                        .map(|p| (*p - t).as_micros())
                })
                .collect()
        });
        eprintln!("wheel_us {}", serde_json::to_string(&latency).unwrap());
        if !report("scroll", start) {
            return abort_probe("missing scroll paint".into());
        }
        if let Ok(hwnd) = desktop::hwnd(ui.window()) {
            detach(hwnd);
        }
        click(&ui, 320., 679.);
        if ui.get_detail().member_key != COUNT.to_string() {
            return abort_probe(format!(
                "last row unreachable: {}",
                ui.get_detail().member_key
            ));
        }
        slint::Timer::single_shot(Duration::from_millis(200), move || {
            save_billing_shot(&ui, "last-row");
            keyboard(ui, 0);
        });
        return;
    }
    inputs.push(Instant::now());
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(330., 316.),
        delta_x: 0.,
        delta_y: -380.,
    });
    slint::Timer::single_shot(
        Duration::from_millis(if n == 99 { 150 } else { 16 }),
        move || scroll(ui, inputs, start),
    );
}

// Cross more than one viewport so recycled rows must acquire keyboard focus.
fn keyboard(ui: Board, n: usize) {
    use slint::platform::Key;
    if ui.get_detail().member_key != (COUNT - n).to_string() {
        return abort_probe(format!(
            "focus lost after {n} keys: {}",
            ui.get_detail().member_key
        ));
    }
    if n == 16 {
        save_billing_shot(&ui, "keyboard");
        ui.set_query("订阅 500".into());
        ui.invoke_filter_changed();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            click(&ui, 315., 190.);
            if ui.get_rows().row_count() != 1
                || ui.get_detail().member_key != "500"
                || !ui.get_detail_open()
            {
                return abort_probe("filtered row no longer clickable".into());
            }
            slint::quit_event_loop().unwrap();
        });
        return;
    }
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::UpArrow.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::UpArrow.into(),
    });
    slint::Timer::single_shot(Duration::from_millis(65), move || keyboard(ui, n + 1));
}
