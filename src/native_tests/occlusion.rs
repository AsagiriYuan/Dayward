//! Opt-in borderless-window regression. No game, input injection or display mode change.
use super::*;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{
        GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        IsWindowVisible, WS_EX_TOPMOST, WindowFromPoint,
    },
};

const PER_MATERIAL: usize = 18;
const MATERIALS: [i32; 3] = [0, 1, 2];
static PASSED: AtomicUsize = AtomicUsize::new(0);

pub fn start(ui: Board, card: Card, tray: Rc<tray::Tray>) {
    PASSED.store(0, Ordering::Relaxed);
    ui.window().set_fullscreen(true);
    // Login launches need not be foreground. Establish the test precondition
    // once, before sampling; never restore focus during the measurement.
    desktop::activate(ui.window());
    slint::Timer::single_shot(Duration::from_millis(550), move || {
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != desktop::hwnd(ui.window()).unwrap() {
            abort_probe(format!(
                "No foreground baseline before card changes; deck foreground={}",
                foreground == desktop::hwnd(card.window()).unwrap()
            ));
            return;
        }
        sample(ui, card, tray, 0);
    });
}

fn sample(ui: Board, card: Card, tray: Rc<tray::Tray>, n: usize) {
    let material = MATERIALS[n / PER_MATERIAL];
    if n.is_multiple_of(PER_MATERIAL) {
        ui.set_desktop_material(material);
        ui.invoke_appearance_changed();
        // Exercise delayed card reattachment while the cover is still in front.
        tray.simulate_taskbar(true);
    }
    let board = desktop::hwnd(ui.window()).unwrap();
    let deck = desktop::hwnd(card.window()).unwrap();
    let mut r = RECT::default();
    let (visible, covered, focused, topmost) = unsafe {
        let visible = IsWindowVisible(deck) != 0 && GetWindowRect(deck, &mut r) != 0;
        let center = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        (
            visible,
            GetAncestor(WindowFromPoint(center), GA_ROOT) == board,
            GetForegroundWindow() == board,
            GetWindowLongW(deck, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0,
        )
    };
    let active =
        ui.get_desktop_material() == material && card.get_acrylic_active() == (material == 1);
    if ui.window().is_fullscreen() && visible && covered && focused && !topmost && active {
        PASSED.fetch_add(1, Ordering::Relaxed);
    } else {
        let deck_focused = unsafe { GetForegroundWindow() } == deck;
        eprintln!(
            "Cover sample {n}, material {material}: visible={visible}, covered={covered}, focused={focused}, deck focused={deck_focused}, topmost={topmost}, active={active}"
        );
    }
    if n + 1 == PER_MATERIAL * MATERIALS.len() {
        ui.window().set_fullscreen(false);
        ui.invoke_desktop();
        slint::quit_event_loop().unwrap();
    } else {
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            sample(ui, card, tray, n + 1)
        });
    }
}

pub fn assert_complete() {
    let passed = PASSED.load(Ordering::Relaxed);
    let total = PER_MATERIAL * MATERIALS.len();
    eprintln!("Borderless focus and occlusion: {passed}/{total}");
    assert_eq!(passed, total);
}
