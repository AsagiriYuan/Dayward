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
    if !ui.window().is_fullscreen() {
        return abort_probe("Test window left borderless mode".into());
    }
    if let Err(error) = check_cover(&ui, &card, board, material) {
        return abort_probe(error);
    }
    PASSED.fetch_add(1, Ordering::Relaxed);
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
    let mode = if passive_requested() {
        "External window"
    } else {
        "Borderless"
    };
    eprintln!("{mode} focus and occlusion: {passed}/{total}");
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
        passive_sample(ui, cards, tray, 0, 0);
    });
}

fn passive_sample(ui: Board, cards: Rc<deck::Cards>, tray: Rc<tray::Tray>, n: usize, wait: u8) {
    let cover = COVER.get();
    let material = MATERIALS[n / PER_MATERIAL];
    let live = std::env::var_os("DAYWARD_RUN_WALLPAPER_ENGINE_TEST").is_some();
    if n.is_multiple_of(PER_MATERIAL) && wait == 0 {
        ui.set_desktop_material(material);
        ui.set_live_wallpaper(live && material == 2);
        ui.invoke_appearance_changed();
        tray.simulate_taskbar(true);
    }
    let card = cards.current();
    if ui.window().is_visible() {
        return abort_probe("Unexpected visible board during quiet launch".into());
    }
    if let Err(error) = check_cover(&ui, &card, cover, material) {
        return abort_probe(error);
    }
    let waiting = live && material == 2 && !card.get_live_frost_active();
    if waiting && wait >= 80 {
        return abort_probe(ui.get_live_wallpaper_status().to_string());
    }
    let (next, delay) = if waiting { (n, wait + 1) } else { (n + 1, 0) };
    PASSED.store(next, Ordering::Relaxed);
    if !waiting && next.is_multiple_of(PER_MATERIAL) {
        if !tray.is_visible() {
            return abort_probe("Tray missing after taskbar recovery".into());
        }
        eprintln!(
            "Quiet material {material}: {PER_MATERIAL} checks, live={}",
            card.get_live_frost_active()
        );
    }
    if next == MATERIALS.len() * PER_MATERIAL {
        if live {
            let cycles = if std::env::var_os("DAYWARD_RUN_WALLPAPER_STRESS_TEST").is_some() {
                20
            } else {
                1
            };
            suspend_capture(ui, card, tray, cycles);
        } else {
            tray.invoke(tray::Action::Exit);
        }
    } else {
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            passive_sample(ui, cards, tray, next, delay)
        });
    }
}

fn suspend_capture(ui: Board, card: Card, tray: Rc<tray::Tray>, remaining: u8) {
    if live_wallpaper::running_workers() != 1 {
        return abort_probe("Expected one live capture worker before fullscreen".into());
    }
    // Inject only monitor bounds. Let the real timer, capture thread and
    // wallpaper stream handle suspension and reconnection.
    live_wallpaper::TEST_COVER_MONITOR.set(true);
    wait_for_shutdown(ui, card, tray, remaining, 0);
}

fn wait_for_shutdown(ui: Board, card: Card, tray: Rc<tray::Tray>, remaining: u8, attempt: u8) {
    let disabled = remaining == 0;
    let cleared = !card.get_live_frost_active() && card.get_live_frost_image().size().width == 0;
    let paused = disabled || live_wallpaper::TEST_INTERVAL.get() == Duration::from_millis(500);
    if cleared && paused && live_wallpaper::running_workers() == 0 {
        if disabled {
            eprintln!("Wallpaper disabled: frame cleared, capture worker exited");
            tray.invoke(tray::Action::Exit);
        } else {
            live_wallpaper::TEST_COVER_MONITOR.set(false);
            verify_reconnect(ui, card, tray, remaining, 0);
        }
        return;
    }
    if attempt >= 40 {
        live_wallpaper::TEST_COVER_MONITOR.set(false);
        return abort_probe(format!(
            "Wallpaper shutdown timeout: cleared={cleared}, paused={paused}, workers={}",
            live_wallpaper::running_workers()
        ));
    }
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        wait_for_shutdown(ui, card, tray, remaining, attempt + 1)
    });
}

fn verify_reconnect(ui: Board, card: Card, tray: Rc<tray::Tray>, remaining: u8, attempt: u8) {
    if let Err(error) = check_cover(&ui, &card, COVER.get(), 2) {
        return abort_probe(error);
    }
    if !card.get_live_frost_active() {
        if attempt >= 40 {
            return abort_probe("Wallpaper did not resume".into());
        }
        slint::Timer::single_shot(Duration::from_millis(100), move || {
            verify_reconnect(ui, card, tray, remaining, attempt + 1)
        });
        return;
    }
    if live_wallpaper::TEST_INTERVAL.get() != live_wallpaper::FRAME_INTERVAL
        || card.get_live_frost_image().size().width == 0
    {
        return abort_probe("Capture resumed without a live frame at normal cadence".into());
    }
    eprintln!(
        "Wallpaper resumed in about {} ms, {} cycles left",
        attempt as u32 * 100,
        remaining - 1
    );
    if remaining > 1 {
        return suspend_capture(ui, card, tray, remaining - 1);
    }
    ui.set_live_wallpaper(false);
    ui.invoke_appearance_changed();
    if card.get_live_frost_active() || card.get_live_frost_image().size().width > 0 {
        return abort_probe("Disabled wallpaper still retains a captured frame".into());
    }
    wait_for_shutdown(ui, card, tray, 0, 0);
}

fn check_cover(ui: &Board, card: &Card, cover: HWND, material: i32) -> Result<(), String> {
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
        if IsWindowVisible(deck) == 0
            || GetWindowRect(deck, &mut r) == 0
            || GetWindowLongW(deck, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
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
