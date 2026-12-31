//! Opt-in borderless-window regression. No game, input injection or display mode change.
use super::*;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use windows_sys::Win32::UI::{
    Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
    WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WS_EX_NOACTIVATE},
};
use windows_sys::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{
        GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        IsWindowVisible, WS_EX_TOPMOST, WindowFromPoint,
    },
};

const PER_MATERIAL: usize = 18;
const MATERIALS: [i32; 2] = [0, 1];
static PASSED: AtomicUsize = AtomicUsize::new(0);

// Catch brief focus steals between samples. Only subscribe to this test
// process. Passive mode permits no Dayward foreground window, even at launch.
struct FocusWatch(HWINEVENTHOOK);

thread_local! {
    static ALLOWED: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    static UNEXPECTED: Cell<u32> = const { Cell::new(0) };
}

unsafe extern "system" fn foreground_event(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if !hwnd.is_null() && hwnd != ALLOWED.get() {
        UNEXPECTED.set(UNEXPECTED.get().saturating_add(1));
    }
}

impl FocusWatch {
    fn start(allowed: HWND) -> Result<Self, String> {
        ALLOWED.set(allowed);
        UNEXPECTED.set(0);
        let handle = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(foreground_event),
                std::process::id(),
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "Foreground event hook: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }
}

impl Drop for FocusWatch {
    fn drop(&mut self) {
        unsafe {
            UnhookWinEvent(self.0);
        }
    }
}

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
        match FocusWatch::start(foreground) {
            Ok(watch) => sample(ui, card, tray, 0, watch),
            Err(reason) => abort_probe(reason),
        }
    });
}

fn sample(ui: Board, card: Card, tray: Rc<tray::Tray>, n: usize, watch: FocusWatch) {
    let material = MATERIALS[n / PER_MATERIAL];
    if n.is_multiple_of(PER_MATERIAL) {
        ui.set_desktop_material(material);
        ui.invoke_appearance_changed();
        // Exercise delayed card reattachment while the cover is still in front.
        tray.simulate_taskbar(true);
    } else if n % PER_MATERIAL == PER_MATERIAL / 2 {
        tray.simulate_resume();
    }
    let board = desktop::hwnd(ui.window()).unwrap();
    if !ui.window().is_fullscreen() {
        return abort_probe("Test window left borderless mode".into());
    }
    if let Err(error) = check_cover(&ui, &card, board, material) {
        return abort_probe(error);
    }
    PASSED.fetch_add(1, Ordering::Relaxed);
    if n + 1 == PER_MATERIAL * MATERIALS.len() {
        // Stop observing before deliberately returning focus to the desktop.
        drop(watch);
        ui.window().set_fullscreen(false);
        ui.invoke_desktop();
        // The next native_flow restart verifies the original solid fixture.
        ui.set_desktop_material(0);
        ui.invoke_appearance_changed();
        slint::quit_event_loop().unwrap();
    } else {
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            sample(ui, card, tray, n + 1, watch)
        });
    }
}

pub fn assert_complete() {
    let passed = PASSED.load(Ordering::Relaxed);
    let total = PER_MATERIAL * MATERIALS.len();
    let mode = if passive_requested() {
        "External window"
    } else {
        "Borderless"
    };
    eprintln!(
        "{mode} focus and occlusion: {passed}/{total}, unexpected foreground events: {}",
        UNEXPECTED.get()
    );
    assert_eq!(UNEXPECTED.get(), 0);
    assert_eq!(passed, total);
}

// Exercise a real foreground window without reading its contents or activating
// the board. Only our own deck and disposable profile are modified.
pub fn passive_requested() -> bool {
    std::env::var_os("DAYWARD_RUN_PASSIVE_TEST").is_some()
}

thread_local! {
    static COVER: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

pub fn run_passive() {
    motion::seed();
    let mut data = store::load().unwrap();
    let window = unsafe { GetForegroundWindow() };
    let mut area = RECT::default();
    assert!(!window.is_null() && unsafe { GetWindowRect(window, &mut area) } != 0);
    // Validate against the actual DPI-scaled deck in check_cover.
    assert!(area.right > area.left && area.bottom > area.top);
    COVER.set(window);
    data.desktop_position = Some(
        serde_json::from_value(serde_json::json!({
            "x": (area.left + area.right) / 2 - 130,
            "y": (area.top + area.bottom) / 2 - 60,
            "right": false, "bottom": false
        }))
        .unwrap(),
    );
    data.desktop_enabled = true;
    store::save(&data).unwrap();
    let _watch = FocusWatch::start(std::ptr::null_mut()).unwrap();
    run_with_launch(login::Launch::Quiet).unwrap();
    if let Some(error) = PROBE_ERROR.get() {
        panic!("Passive desktop test: {error}");
    }
    assert_complete();
}

pub fn start_passive(board: &Board, cards: Rc<deck::Cards>, tray: Rc<tray::Tray>) {
    PASSED.store(0, Ordering::Relaxed);
    let ui = board.clone_strong();
    slint::Timer::single_shot(Duration::from_millis(550), move || {
        passive_sample(ui, cards, tray, 0);
    });
}

fn passive_sample(ui: Board, cards: Rc<deck::Cards>, tray: Rc<tray::Tray>, n: usize) {
    let cover = COVER.get();
    let material = MATERIALS[n / PER_MATERIAL];
    if n.is_multiple_of(PER_MATERIAL) {
        ui.set_desktop_material(material);
        ui.invoke_appearance_changed();
        tray.simulate_taskbar(true);
    } else if n % PER_MATERIAL == PER_MATERIAL / 2 {
        tray.simulate_resume();
    }
    let card = cards.current();
    if ui.window().is_visible() {
        return abort_probe("Unexpected visible board during quiet launch".into());
    }
    if let Err(error) = check_cover(&ui, &card, cover, material) {
        return abort_probe(error);
    }
    let next = n + 1;
    PASSED.store(next, Ordering::Relaxed);
    if next.is_multiple_of(PER_MATERIAL) && !tray.is_visible() {
        return abort_probe("Tray missing after taskbar recovery".into());
    }
    if next == MATERIALS.len() * PER_MATERIAL {
        tray.invoke(tray::Action::Exit);
    } else {
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            passive_sample(ui, cards, tray, next)
        });
    }
}

fn check_cover(ui: &Board, card: &Card, cover: HWND, material: i32) -> Result<(), String> {
    if UNEXPECTED.get() != 0 {
        return Err(format!(
            "Unexpected Dayward activation events: {}",
            UNEXPECTED.get()
        ));
    }
    let deck = desktop::hwnd(card.window())?;
    let mut r = RECT::default();
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground != cover {
            return Err(format!(
                "Foreground changed, deck focused={}",
                foreground == deck
            ));
        }
        let style = GetWindowLongW(deck, GWL_EXSTYLE) as u32;
        if style & WS_EX_NOACTIVATE == 0 {
            return Err("Card lost WS_EX_NOACTIVATE".into());
        }
        if IsWindowVisible(deck) == 0
            || GetWindowRect(deck, &mut r) == 0
            || style & WS_EX_TOPMOST != 0
        {
            return Err("Card hidden or topmost".into());
        }
        if r.right <= r.left || r.bottom <= r.top {
            return Err("Card has no area".into());
        }
        for (x, y) in [
            ((r.left + r.right) / 2, (r.top + r.bottom) / 2),
            (r.left, r.top),
            (r.right - 1, r.top),
            (r.left, r.bottom - 1),
            (r.right - 1, r.bottom - 1),
        ] {
            if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != cover {
                return Err(format!("Card not fully covered, material={material}"));
            }
        }
    }
    if ui.get_desktop_material() != material || card.get_acrylic_active() != (material == 1) {
        return Err("Requested material unavailable".into());
    }
    Ok(())
}
