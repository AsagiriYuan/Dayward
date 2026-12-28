//! Move the whole deck in physical desktop coordinates. Explorer child windows
//! only need parent-relative coordinates at the final SetWindowPos call.
use crate::{Board, Card, Deck, desktop, persist, store::Store};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::*,
    },
};
mod displays;
use displays::Screen;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Anchor {
    screen: u64,
    offset: [i32; 2],
    dpi: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    x: i32,
    y: i32,
    // Keep the bottom edge anchored when more cards are selected.
    right: bool,
    bottom: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<Anchor>,
}

fn dip(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

fn axis(value: i32, start: i32, end: i32, size: i32, margin: i32, far: bool) -> (i32, bool) {
    let last = (end - size).max(start);
    let gap = margin.min((last - start) / 2);
    if far || value >= last - gap * 2 {
        (last - gap, true)
    } else if value <= start + gap * 2 {
        (start + gap, false)
    } else {
        (value, false)
    }
}

fn fit(work: RECT, size: [i32; 2], dpi: u32, position: Option<Position>) -> Position {
    let Some(p) = position else {
        let gap = dip(24, dpi);
        return Position {
            x: (work.right - size[0] - gap).max(work.left),
            y: (work.top + gap).min((work.bottom - size[1]).max(work.top)),
            right: true,
            bottom: false,
            anchor: None,
        };
    };
    let gap = dip(12, dpi);
    let (x, right) = axis(p.x, work.left, work.right, size[0], gap, p.right);
    let (y, bottom) = axis(p.y, work.top, work.bottom, size[1], gap, p.bottom);
    Position {
        x,
        y,
        right,
        bottom,
        anchor: None,
    }
}

fn bounds(hwnd: HWND) -> Result<RECT, String> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return Err("无法读取桌面卡位置".into());
    }
    Ok(rect)
}

fn rescale(px: i32, from: u32, to: u32) -> i32 {
    (f64::from(px) * f64::from(to) / f64::from(from.max(1))).round() as i32
}

fn screen_at(screens: &[Screen], x: i32, y: i32) -> Option<Screen> {
    screens
        .iter()
        .find(|s| {
            let b = s.bounds;
            x >= b.left && x < b.right && y >= b.top && y < b.bottom
        })
        .copied()
}

// Absolute coordinates remain readable for legacy saves. Only an explicit drag
// commits an anchor. A missing monitor never replaces the saved preference.
fn target(
    screens: &[Screen],
    saved: Option<Position>,
    drag: Option<(POINT, Press)>,
) -> Option<(Screen, Option<Position>)> {
    let primary = *screens
        .iter()
        .find(|s| s.primary)
        .or_else(|| screens.first())?;
    if let Some((point, press)) = drag {
        let screen = screen_at(screens, point.x, point.y).unwrap_or(primary);
        return Some((
            screen,
            Some(Position {
                x: point.x - rescale(press.offset[0], press.dpi, screen.dpi),
                y: point.y - rescale(press.offset[1], press.dpi, screen.dpi),
                right: false,
                bottom: false,
                anchor: None,
            }),
        ));
    }
    if let Some(mut p) = saved {
        if let Some(a) = p.anchor {
            if let Some(screen) = screens.iter().find(|s| s.id == a.screen) {
                p.x = screen
                    .work
                    .left
                    .saturating_add(rescale(a.offset[0], a.dpi, screen.dpi));
                p.y = screen
                    .work
                    .top
                    .saturating_add(rescale(a.offset[1], a.dpi, screen.dpi));
                return Some((*screen, Some(p)));
            }
        } else if let Some(screen) = screen_at(screens, p.x, p.y) {
            return Some((screen, Some(p)));
        }
    }
    Some((primary, None))
}

fn position_on(screen: Screen, size: [i32; 2], point: Option<Position>) -> Position {
    let mut p = fit(screen.work, size, screen.dpi, point);
    p.anchor = Some(Anchor {
        screen: screen.id,
        offset: [p.x - screen.work.left, p.y - screen.work.top],
        dpi: screen.dpi,
    });
    p
}

// Keep the grip under the cursor while straddling a shared edge. Only the
// final drop and outer edges should constrain the whole card to one display.
fn cross_seam(
    screens: &[Screen],
    screen: Screen,
    cursor: POINT,
    raw: Position,
    mut fitted: Position,
) -> Position {
    let work = screen.work;
    let x = if fitted.right {
        work.right
    } else {
        work.left.saturating_sub(1)
    };
    let y = if fitted.bottom {
        work.bottom
    } else {
        work.top.saturating_sub(1)
    };
    let adjacent = |x, y| screen_at(screens, x, y).is_some_and(|other| other.id != screen.id);
    if raw.x != fitted.x && adjacent(x, cursor.y) {
        fitted.x = raw.x;
    }
    if raw.y != fitted.y && adjacent(cursor.x, y) {
        fitted.y = raw.y;
    }
    fitted
}

fn place(
    card: &Card,
    screens: &[Screen],
    saved: Option<Position>,
    drag: Option<(POINT, Press)>,
) -> Result<Position, String> {
    let hwnd = desktop::hwnd(card.window())?;
    let rect = bounds(hwnd)?;
    let (screen, point) = target(screens, saved, drag).ok_or("无法读取屏幕工作区")?;
    // Explorer's child windows can inherit the parent DPI across multiple screens.
    // Scale the whole scene and its physical HWND together, including on first show.
    let scale = screen.dpi as f32 / 96.;
    let changed = (card.window().scale_factor() - scale).abs() > 0.001;
    if changed {
        card.window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
    }
    let deck = card.global::<Deck>();
    let size = [
        (deck.get_card_width() * scale).round() as i32,
        (deck.get_row_height() * card.get_items().row_count().max(1) as f32 * scale).round() as i32,
    ];
    let mut position = position_on(screen, size, point);
    if card.get_dragging()
        && let (Some((cursor, _)), Some(raw)) = (drag, point)
    {
        position = cross_seam(screens, screen, cursor, raw, position);
    }
    let resized = [rect.right - rect.left, rect.bottom - rect.top] != size;
    if resized || (rect.left, rect.top) != (position.x, position.y) {
        let mut point = POINT {
            x: position.x,
            y: position.y,
        };
        unsafe {
            if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD != 0 {
                let parent = GetParent(hwnd);
                if parent.is_null() || ScreenToClient(parent, &mut point) == 0 {
                    return Err("无法换算桌面卡位置".into());
                }
            }
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | if resized { 0 } else { SWP_NOSIZE };
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                point.x,
                point.y,
                size[0],
                size[1],
                flags,
            ) == 0
            {
                return Err("移动桌面卡失败".into());
            }
        }
    }
    if changed || resized {
        card.invoke_repaint_desktop();
    }
    Ok(position)
}

// The tray HWND and the deck run on the same UI thread. Mark old input
// stale synchronously, without re-entering Slint from a Windows broadcast.
thread_local! {
    static INPUT_EPOCH: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn interrupt_drag() {
    INPUT_EPOCH.set(INPUT_EPOCH.get().wrapping_add(1));
}

#[derive(Clone, Copy)]
struct Press {
    epoch: u64,
    start: POINT,
    offset: [i32; 2],
    dpi: u32,
    threshold: i32,
    moved: bool,
}

struct Controller {
    data: Rc<RefCell<Store>>,
    ui: slint::Weak<Board>,
    card: slint::Weak<Card>,
    press: Cell<Option<Press>>,
    screens: RefCell<Vec<Screen>>,
    timer: Timer,
}

fn cursor() -> Option<POINT> {
    #[cfg(test)]
    if let Some(point) = TEST_CURSOR.get() {
        return Some(point);
    }
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(point)
}

fn button_down() -> bool {
    #[cfg(test)]
    if TEST_CURSOR.get().is_some() {
        return true;
    }
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(key as i32) < 0
    }
}

impl Controller {
    fn stop(&self, card: &Card) {
        self.timer.stop();
        self.press.set(None);
        card.set_dragging(false);
    }

    fn restore(&self) {
        let card = self.card.unwrap();
        if !card.window().is_visible() {
            return;
        }
        let screens = displays::available(&card);
        if self.press.get().is_some() {
            self.screens.replace(screens);
            return;
        }
        if let Err(error) = place(&card, &screens, self.data.borrow().desktop_position, None) {
            self.ui.unwrap().set_message(error.into());
        }
    }

    fn begin(self: &Rc<Self>) {
        let card = self.card.unwrap();
        self.stop(&card);
        let Some(start) = cursor() else { return };
        let Ok(hwnd) = desktop::hwnd(card.window()) else {
            return;
        };
        let Ok(rect) = bounds(hwnd) else { return };
        self.screens.replace(displays::available(&card));
        let dpi = (card.window().scale_factor() * 96.).round() as u32;
        self.press.set(Some(Press {
            epoch: INPUT_EPOCH.get(),
            start,
            offset: [start.x - rect.left, start.y - rect.top],
            dpi,
            threshold: dip(5, dpi).max(5),
            moved: false,
        }));
        // A non-activating desktop child may miss mouse-up outside its bounds.
        // Only sample during a press. No background polling while idle.
        let weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, Duration::from_millis(16), move || {
                if let Some(controller) = weak.upgrade() {
                    controller.update(!button_down());
                }
            });
    }

    fn update(&self, released: bool) {
        let Some(mut press) = self.press.get() else {
            return;
        };
        let card = self.card.unwrap();
        let ui = self.ui.unwrap();
        if !ui.get_desktop_visible() {
            self.stop(&card);
            return;
        }
        if press.epoch != INPUT_EPOCH.get() {
            self.stop(&card);
            if press.moved && desktop::window_alive(card.window()) {
                self.restore();
            }
            return;
        }
        let Some(point) = cursor() else {
            self.stop(&card);
            self.restore();
            return;
        };
        press.moved |= (point.x - press.start.x)
            .abs()
            .max((point.y - press.start.y).abs())
            >= press.threshold;
        if !press.moved || ui.get_desktop_locked() {
            if released {
                self.stop(&card);
                if !press.moved {
                    card.invoke_manage();
                }
            } else {
                self.press.set(Some(press));
            }
            return;
        }
        self.press.set(Some(press));
        card.set_dragging(!released);
        let result = place(&card, &self.screens.borrow(), None, Some((point, press)));
        let position = match result {
            Ok(p) => p,
            Err(error) => {
                self.stop(&card);
                self.restore();
                ui.set_message(error.into());
                return;
            }
        };
        if released {
            self.stop(&card);
            self.commit(Some(position), false);
        }
    }

    fn commit(&self, position: Option<Position>, locked: bool) {
        let ui = self.ui.unwrap();
        let mut next = self.data.borrow().clone();
        let moved = position != next.desktop_position;
        next.desktop_position = position;
        next.desktop_locked = locked;
        if let Err(error) = persist(&self.data, next) {
            ui.set_desktop_locked(self.data.borrow().desktop_locked);
            self.restore();
            ui.set_message(format!("保存桌面卡位置失败：{error}").into());
        } else {
            ui.set_desktop_locked(locked);
            ui.set_message("".into());
            if moved {
                self.restore();
            }
        }
    }
}

pub fn bind(ui: &Board, card: &Card, data: &Rc<RefCell<Store>>) {
    ui.set_desktop_locked(data.borrow().desktop_locked);
    let controller = Rc::new(Controller {
        data: data.clone(),
        ui: ui.as_weak(),
        card: card.as_weak(),
        press: Cell::new(None),
        screens: RefCell::new(Vec::new()),
        timer: Timer::default(),
    });
    let c = controller.clone();
    card.on_press(move || c.begin());
    let c = controller.clone();
    card.on_release(move || c.update(true));
    let c = controller.clone();
    card.on_restore_position(move || c.restore());
    let c = controller.clone();
    ui.on_lock_desktop(move |locked| {
        let position = c.data.borrow().desktop_position;
        c.commit(position, locked);
    });
    ui.on_reset_position(move || {
        let locked = controller.data.borrow().desktop_locked;
        controller.commit(None, locked);
    });
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_CURSOR: Cell<Option<POINT>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn test_layout(secondary: Option<(i32, u32)>) {
    let display = |id, left, dpi| {
        let bounds = RECT {
            left,
            top: 0,
            right: left + 640,
            bottom: 640,
        };
        Screen {
            id,
            primary: id == 1,
            bounds,
            work: bounds,
            dpi,
        }
    };
    let mut screens = vec![display(1, 0, 96)];
    if let Some((left, dpi)) = secondary {
        screens.push(display(2, left, dpi));
    }
    displays::TEST_SCREENS.set(Some(screens));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: u64, left: i32, top: i32, dpi: u32) -> Screen {
        let bounds = RECT {
            left,
            top,
            right: left + 1600,
            bottom: top + 960,
        };
        Screen {
            id,
            bounds,
            work: bounds,
            dpi,
            primary: id == 1,
        }
    }

    fn restore(screens: &[Screen], p: Position) -> Position {
        let (s, point) = target(screens, Some(p), None).unwrap();
        position_on(s, [dip(258, s.dpi), dip(116, s.dpi)], point)
    }

    #[test]
    fn legacy_coordinates_and_monitor_rearrangement() {
        let main = screen(1, 0, 0, 96);
        let left = screen(2, -1600, -200, 120);
        let old: Position =
            serde_json::from_str(r#"{"x":-1350,"y":-75,"right":false,"bottom":false}"#).unwrap();
        assert!(old.anchor.is_none());
        let saved = restore(&[main, left], old);
        assert_eq!((saved.x, saved.y), (-1350, -75));
        let bytes = serde_json::to_vec(&saved).unwrap();
        let reloaded: Position = serde_json::from_slice(&bytes).unwrap();
        // The old location is now occupied by another output.
        let fallback = restore(&[screen(3, -1600, -200, 120), main], reloaded);
        assert_eq!((fallback.x, fallback.y), (1318, 24));
        let mut right = screen(2, 1600, 0, 144);
        right.work.top = 48;
        let restored = restore(&[main, right], reloaded);
        assert_eq!((restored.x, restored.y), (1900, 198));
        assert_eq!(restore(&[main, left], restored), saved);
    }

    #[test]
    fn keep_grip_while_crossing_then_snap_on_release() {
        let main = screen(1, 0, 0, 96);
        let right = screen(2, 1600, 0, 144);
        let screens = [main, right];
        let press = Press {
            epoch: INPUT_EPOCH.get(),
            start: POINT { x: 400, y: 400 },
            offset: [60, 40],
            dpi: 96,
            threshold: 5,
            moved: true,
        };
        for (x, grip, drop) in [
            (1599, (1539, 260), (1330, 260)),
            (1600, (1510, 240), (1618, 240)),
            (3199, (2795, 240), (2795, 240)),
        ] {
            let cursor = POINT { x, y: 300 };
            let (s, raw) = target(&screens, None, Some((cursor, press))).unwrap();
            let fitted = position_on(s, [dip(258, s.dpi), dip(116, s.dpi)], raw);
            let moving = cross_seam(&screens, s, cursor, raw.unwrap(), fitted);
            assert_eq!((moving.x, moving.y), grip);
            assert_eq!((fitted.x, fitted.y), drop);
        }
    }

    #[test]
    fn taskbar_and_scaled_bottom_right_remain_visible() {
        let mut main = screen(1, 0, 0, 96);
        let mut p = position_on(main, [258, 116], None);
        p.right = true;
        p.bottom = true;
        main.dpi = 192;
        main.work.right -= 80;
        main.work.bottom -= 96;
        let restored = restore(&[main], p);
        assert_eq!(restored.x + 516, main.work.right - 24);
        assert_eq!(restored.y + 232, main.work.bottom - 24);
        assert!(target(&[], Some(p), None).is_none());
    }

    #[test]
    fn scale_and_snap_inside_work_area() {
        let work = RECT {
            left: -1920,
            top: 40,
            right: 0,
            bottom: 1080,
        };
        let size = [387, 174];
        let default = fit(work, size, 144, None);
        assert_eq!((default.x, default.y), (-423, 76));
        let edge = Position {
            x: -1918,
            y: 901,
            right: false,
            bottom: false,
            anchor: None,
        };
        let snapped = fit(work, size, 144, Some(edge));
        assert_eq!((snapped.x, snapped.y), (-1902, 888));
        let taller = fit(work, [387, 522], 144, Some(snapped));
        assert_eq!(taller.y + 522, 1062);
        let free = Position {
            x: -970,
            y: 330,
            ..edge
        };
        assert_eq!(fit(work, size, 144, Some(free)), free);
    }

    #[test]
    fn recovers_offscreen_or_oversized_deck() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 680,
        };
        let gone = Position {
            x: 3000,
            y: -300,
            right: false,
            bottom: false,
            anchor: None,
        };
        let p = fit(work, [258, 348], 96, Some(gone));
        assert_eq!((p.x, p.y), (1010, 12));
        let oversized = fit(work, [1600, 900], 96, Some(gone));
        assert_eq!((oversized.x, oversized.y), (0, 0));
    }
}
