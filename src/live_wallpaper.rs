use image::{Rgb, RgbImage};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl},
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
    window::Window,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow},
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub const FRAME_INTERVAL: Duration = Duration::from_millis(125);
const IDLE_INTERVAL: Duration = Duration::from_millis(500);

const BOARD: usize = 0;
const DECK: usize = 1;
const MOVE_SUBCLASS: usize = 1;
const MOVE_TIMER: usize = 0x4457;
const MOVE_INTERVAL_MS: u32 = 33;
const BOARD_TEXTURE_WIDTH: u32 = 480;

type Bounds = [i32; 4];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Crop {
    pixels: [u32; 4],
    viewport: Bounds,
    window_size: [i32; 2],
}

impl Crop {
    fn at(area: Bounds, overlap: Bounds, origin: [i32; 2]) -> Self {
        let [x, y, right, bottom] = overlap;
        let [ox, oy] = origin;
        let [wx, wy, wr, wb] = area;
        Self {
            pixels: [
                (x - ox) as u32,
                (y - oy) as u32,
                (right - ox) as u32,
                (bottom - oy) as u32,
            ],
            viewport: [x - wx, y - wy, right - x, bottom - y],
            window_size: [wr - wx, wb - wy],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Source {
    root: usize,
    renderer: usize,
    coverage: Bounds,
    origin: [i32; 2],
    crop: Crop,
}

impl Source {
    fn capture(&self, index: usize) -> Crop {
        if index == BOARD {
            // Keep the latest wallpaper across the whole display so moving the board
            // changes the view even when the wallpaper has not sent a new frame.
            Crop::at(self.coverage, self.coverage, self.origin)
        } else {
            self.crop
        }
    }
}

#[derive(Clone, Copy)]
struct Target {
    source: Option<Source>,
    area: Bounds,
    checked: Instant,
}

fn client_bounds(window: HWND) -> Option<Bounds> {
    use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};
    let mut area = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        if GetClientRect(window, &mut area) == 0 || ClientToScreen(window, &mut origin) == 0 {
            return None;
        }
    }
    Some([
        origin.x,
        origin.y,
        origin.x + area.right,
        origin.y + area.bottom,
    ])
}

fn bounds(rect: RECT) -> Bounds {
    [rect.left, rect.top, rect.right, rect.bottom]
}

fn intersection(a: Bounds, b: Bounds) -> Option<Bounds> {
    let overlap = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (overlap[0] < overlap[2] && overlap[1] < overlap[3]).then_some(overlap)
}

fn class_is(window: HWND, expected: &str) -> bool {
    let mut class = [0u16; 64];
    let size = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    size > 0
        && class[..size as usize]
            .iter()
            .copied()
            .eq(expected.encode_utf16())
}

fn rect(window: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    (unsafe { GetWindowRect(window, &mut area) } != 0).then_some(area)
}

fn contains(outer: RECT, inner: RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

fn capture_rect(window: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    let result = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut area as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if result >= 0 && area.right > area.left && area.bottom > area.top {
        Some(area)
    } else {
        rect(window)
    }
}

fn detect(area: Bounds, allow_partial: bool) -> Option<Source> {
    struct Search {
        area: Bounds,
        allow_partial: bool,
        best_pixels: i64,
        result: Option<Source>,
    }
    unsafe extern "system" fn inspect_renderer(window: HWND, state: LPARAM) -> i32 {
        let search = unsafe { &mut *(state as *mut Search) };
        if !(class_is(window, "WPEDesktopDX11Window") || class_is(window, "WPEVideoWallpaper"))
            || unsafe { IsWindowVisible(window) } == 0
        {
            return 1;
        }
        let Some(renderer) = rect(window).map(bounds) else {
            return 1;
        };
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        if !class_is(root, "Progman") && !class_is(root, "WorkerW") {
            return 1;
        }
        let Some(frame) = capture_rect(root).map(bounds) else {
            return 1;
        };
        let Some(coverage) = intersection(renderer, frame) else {
            return 1;
        };
        let Some(overlap) = intersection(search.area, coverage) else {
            return 1;
        };
        let [x, y, right, bottom] = overlap;
        let pixels = i64::from(right - x) * i64::from(bottom - y);
        if pixels <= search.best_pixels || (!search.allow_partial && overlap != search.area) {
            return 1;
        }
        let origin = [frame[0], frame[1]];
        let source = Source {
            root: root as usize,
            renderer: window as usize,
            coverage,
            origin,
            crop: Crop::at(search.area, overlap, origin),
        };
        search.best_pixels = pixels;
        search.result = Some(source);
        i32::from(overlap != search.area)
    }
    unsafe extern "system" fn inspect_root(root: HWND, state: LPARAM) -> i32 {
        if class_is(root, "Progman") || class_is(root, "WorkerW") {
            unsafe { EnumChildWindows(root, Some(inspect_renderer), state) };
        }
        let search = unsafe { &*(state as *const Search) };
        let [x, y, right, bottom] = search.area;
        i32::from(search.best_pixels < i64::from(right - x) * i64::from(bottom - y))
    }
    if area[0] >= area[2] || area[1] >= area[3] {
        return None;
    }
    let mut search = Search {
        area,
        allow_partial,
        best_pixels: 0,
        result: None,
    };
    unsafe { EnumWindows(Some(inspect_root), (&mut search as *mut Search) as LPARAM) };
    search.result
}

type CaptureError = Box<dyn std::error::Error + Send + Sync>;
type Crops = [Option<Crop>; 2];
type Images = [Option<(Crop, RgbImage)>; 2];
type CaptureRegions = std::sync::Arc<std::sync::Mutex<Crops>>;

struct BlurCapture {
    regions: CaptureRegions,
    output: SyncSender<Images>,
    last_frame: Option<Instant>,
    last_hash: [Option<(Crop, u64)>; 2],
}

impl GraphicsCaptureApiHandler for BlurCapture {
    type Flags = (CaptureRegions, SyncSender<Images>);
    type Error = CaptureError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (regions, output) = ctx.flags;
        Ok(Self {
            regions,
            output,
            last_frame: None,
            last_hash: [None; 2],
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), CaptureError> {
        let now = Instant::now();
        if self
            .last_frame
            .is_some_and(|last| now - last < FRAME_INTERVAL)
        {
            return Ok(());
        }
        self.last_frame = Some(now);
        let crops = *self.regions.lock().unwrap();
        let mut images = [None, None];
        let mut hashes = self.last_hash;
        for (index, crop) in crops.into_iter().enumerate() {
            let Some(crop) = crop else {
                hashes[index] = None;
                continue;
            };
            let [left, top, right, bottom] = crop.pixels;
            if right > frame.width() || bottom > frame.height() {
                continue;
            }
            let mut pixels = frame.buffer_crop(left, top, right, bottom)?;
            let stride = pixels.row_pitch() as usize;
            let max_width = if index == BOARD {
                BOARD_TEXTURE_WIDTH
            } else {
                86
            };
            let bitmap = downsample(
                pixels.as_raw_buffer(),
                stride,
                right - left,
                bottom - top,
                max_width,
            );
            use std::hash::{Hash, Hasher};
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            bitmap.as_raw().hash(&mut hash);
            let hash = Some((crop, hash.finish()));
            if hashes[index] != hash {
                let sigma = if index == BOARD { 5.5 } else { 4.0 };
                images[index] = Some((crop, image::imageops::blur(&bitmap, sigma)));
                hashes[index] = hash;
            }
        }
        if images.iter().all(Option::is_none) || self.output.try_send(images).is_ok() {
            self.last_hash = hashes;
        }
        Ok(())
    }
}

fn downsample(bgra: &[u8], stride: usize, width: u32, height: u32, max_width: u32) -> RgbImage {
    let out_width = width.min(max_width);
    let out_height = ((height * out_width + width / 2) / width).clamp(1, max_width.max(216));
    RgbImage::from_fn(out_width, out_height, |x, y| {
        let col = ((2 * x + 1) * width / (2 * out_width)) as usize;
        let row = ((2 * y + 1) * height / (2 * out_height)) as usize;
        let index = row * stride + col * 4;
        Rgb([bgra[index + 2], bgra[index + 1], bgra[index]])
    })
}

struct Stream {
    // Dropping the sender stops capture, even if the wallpaper has stopped producing frames.
    _stop: Sender<()>,
    regions: CaptureRegions,
    frames: Receiver<Images>,
}

impl Stream {
    fn start(root: usize, crops: Crops) -> std::io::Result<Self> {
        let (stop, stopped) = mpsc::channel();
        let (output, frames) = mpsc::sync_channel(1);
        let regions = CaptureRegions::new(std::sync::Mutex::new(crops));
        let capture_regions = regions.clone();
        let _worker = std::thread::Builder::new()
            .name("dayward-live-wallpaper".into())
            .spawn(move || {
                if stopped.try_recv() == Err(TryRecvError::Disconnected) {
                    return;
                }
                let interval = if GraphicsCaptureApi::is_minimum_update_interval_supported()
                    .unwrap_or(false)
                {
                    MinimumUpdateIntervalSettings::Custom(FRAME_INTERVAL)
                } else {
                    MinimumUpdateIntervalSettings::Default
                };
                let config = Settings::new(
                    Window::from_raw_hwnd(root as *mut _),
                    CursorCaptureSettings::WithoutCursor,
                    DrawBorderSettings::WithoutBorder,
                    SecondaryWindowSettings::Default,
                    interval,
                    DirtyRegionSettings::Default,
                    ColorFormat::Bgra8,
                    (capture_regions, output),
                );
                let Ok(capture) = BlurCapture::start_free_threaded(config) else {
                    return;
                };
                while stopped.recv_timeout(Duration::from_millis(250))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    if capture.is_finished() {
                        let _ = capture.wait();
                        return;
                    }
                    if unsafe { IsWindow(root as HWND) } == 0 {
                        break;
                    }
                }
                let _ = capture.stop();
            })?;
        #[cfg(test)]
        TEST_WORKERS.with_borrow_mut(|workers| workers.push(_worker));
        Ok(Self {
            _stop: stop,
            regions,
            frames,
        })
    }
}

fn is_full_screen(card: HWND, foreground: HWND) -> bool {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    if foreground.is_null()
        || foreground == card
        || foreground == unsafe { GetShellWindow() }
        || foreground == unsafe { GetDesktopWindow() }
    {
        return false;
    }
    let Some(bounds) = capture_rect(foreground) else {
        return false;
    };
    let monitor = unsafe { MonitorFromWindow(card, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return false;
    }
    #[cfg(test)]
    let bounds = if TEST_COVER_MONITOR.get() {
        info.rcMonitor
    } else {
        bounds
    };
    contains(bounds, info.rcMonitor)
}

fn wants_board(ui: &crate::Board) -> bool {
    ui.get_live_wallpaper()
        && ui.get_frosted_board()
        && !ui.get_board_acrylic_active()
        && ui.window().is_visible()
}

fn wants_deck(ui: &crate::Board) -> bool {
    ui.get_live_wallpaper() && ui.get_frosted_desktop() && ui.get_desktop_visible()
}

struct MoveHook {
    board: slint::Weak<crate::Board>,
    deck: std::rc::Weak<crate::deck::Cards>,
    state: RefCell<State>,
    timer: slint::Timer,
    window: Cell<HWND>,
    moving: Cell<bool>,
}

impl MoveHook {
    fn install(self: &Rc<Self>, window: HWND) {
        if self.window.get() == window {
            return;
        }
        unsafe {
            let previous = self.window.replace(std::ptr::null_mut());
            if !previous.is_null()
                && RemoveWindowSubclass(previous, Some(move_proc), MOVE_SUBCLASS) != 0
            {
                KillTimer(previous, MOVE_TIMER);
                self.moving.set(false);
                drop(Rc::from_raw(Rc::as_ptr(self)));
            }
            let data = Rc::into_raw(self.clone());
            if SetWindowSubclass(window, Some(move_proc), MOVE_SUBCLASS, data as usize) != 0 {
                self.window.set(window);
            } else {
                drop(Rc::from_raw(data));
            }
        }
    }
    fn tick(&self) -> bool {
        let (Some(ui), Some(card), Ok(mut state)) = (
            self.board.upgrade(),
            self.deck.upgrade(),
            self.state.try_borrow_mut(),
        ) else {
            return false;
        };
        let repaint = state.tick(&ui, &card.current());
        // While paused (e.g. a game covers this monitor), only check for
        // resumption. A move or settings change still updates immediately.
        let interval = state.interval();
        if self.timer.running() && self.timer.interval() != interval {
            self.timer.set_interval(interval);
        }
        #[cfg(test)]
        TEST_INTERVAL.set(self.timer.interval());
        repaint
    }

    fn paint_during_move(&self, hwnd: HWND) {
        if self.tick() {
            unsafe {
                RedrawWindow(
                    hwnd,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    RDW_INVALIDATE | RDW_UPDATENOW,
                );
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    static MOVING_WINDOW: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    static TEST_WORKERS: RefCell<Vec<std::thread::JoinHandle<()>>> = const { RefCell::new(Vec::new()) };
    pub(crate) static TEST_COVER_MONITOR: Cell<bool> = const { Cell::new(false) };
    pub(crate) static TEST_INTERVAL: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

// Only tests retain handles. Never block the UI thread waiting for capture shutdown.
#[cfg(test)]
pub(crate) fn running_workers() -> usize {
    TEST_WORKERS.with_borrow_mut(|workers| {
        workers.retain(|worker| !worker.is_finished());
        workers.len()
    })
}

unsafe extern "system" fn move_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if !matches!(message, WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_NCDESTROY)
        && !(message == WM_TIMER && wparam == MOVE_TIMER)
    {
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }
    let pointer = data as *const MoveHook;
    let hook = unsafe {
        Rc::increment_strong_count(pointer);
        Rc::from_raw(pointer)
    };
    match message {
        WM_ENTERSIZEMOVE => {
            if hook.board.upgrade().is_some_and(|ui| wants_board(&ui))
                && unsafe { SetTimer(hwnd, MOVE_TIMER, MOVE_INTERVAL_MS, None) } != 0
            {
                hook.moving.set(true);
                #[cfg(test)]
                MOVING_WINDOW.set(hwnd);
            }
        }
        WM_TIMER => {
            if hook.moving.get() {
                hook.paint_during_move(hwnd);
            }
            return 0;
        }
        WM_EXITSIZEMOVE => {
            if hook.moving.replace(false) {
                unsafe { KillTimer(hwnd, MOVE_TIMER) };
                #[cfg(test)]
                MOVING_WINDOW.set(std::ptr::null_mut());
                let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
                hook.paint_during_move(hwnd);
                return result;
            }
        }
        WM_NCDESTROY => unsafe {
            if hook.moving.replace(false) {
                KillTimer(hwnd, MOVE_TIMER);
            }
            RemoveWindowSubclass(hwnd, Some(move_proc), id);
            if hook.window.get() == hwnd {
                hook.window.set(std::ptr::null_mut());
            }
            drop(Rc::from_raw(pointer));
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub fn bind(ui: &crate::Board, cards: &Rc<crate::deck::Cards>) {
    use slint::{Timer, TimerMode};
    let hook = Rc::new(MoveHook {
        timer: Timer::default(),
        board: ui.as_weak(),
        deck: Rc::downgrade(cards),
        state: RefCell::new(State::default()),
        window: Cell::new(std::ptr::null_mut()),
        moving: Cell::new(false),
    });
    ui.on_refresh_live_wallpaper(move || {
        let (Some(ui), Some(card)) = (hook.board.upgrade(), hook.deck.upgrade()) else {
            return;
        };
        let card = card.current();
        let board_wants_live = wants_board(&ui);
        if !board_wants_live && !wants_deck(&ui) {
            hook.timer.stop();
            hook.state.borrow_mut().clear(&ui, &card);
            return;
        }
        if board_wants_live && let Ok(hwnd) = crate::desktop::hwnd(ui.window()) {
            hook.install(hwnd);
        }
        hook.tick();
        if !hook.timer.running() {
            let weak = Rc::downgrade(&hook);
            let interval = hook.state.borrow().interval();
            hook.timer.start(TimerMode::Repeated, interval, move || {
                if let Some(hook) = weak.upgrade()
                    && !hook.moving.get()
                {
                    hook.tick();
                }
            });
        }
    });
}

fn restore_desktop(ui: &crate::Board, card: &crate::Card, hwnd: HWND) {
    if ui.get_desktop_visible()
        && !card.get_acrylic_active()
        && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
    {
        if let Err(error) = crate::desktop::attach(card.window()) {
            ui.set_message(error.into());
        }
        card.invoke_restore_position();
        card.invoke_repaint_desktop();
    }
}

#[derive(Default)]
struct State {
    targets: [Option<Target>; 2],
    sessions: Vec<Session>,
    retry: Vec<(usize, Instant)>,
    displayed_crops: Crops,
    board_frame: Option<(usize, Crop)>,
    board_view: Option<(Crop, Crop)>,
}

struct Session {
    root: usize,
    stream: Stream,
    first_frame_deadline: Option<Instant>,
}

impl State {
    fn interval(&self) -> Duration {
        if self.sessions.is_empty() {
            IDLE_INTERVAL
        } else {
            FRAME_INTERVAL
        }
    }

    fn clear(&mut self, ui: &crate::Board, card: &crate::Card) {
        *self = Self::default();
        ui.set_board_live_view(Default::default());
        ui.set_board_live_image(Default::default());
        card.set_live_frost_active(false);
        card.set_live_frost_image(Default::default());
        if let Ok(hwnd) = crate::desktop::hwnd(card.window()) {
            restore_desktop(ui, card, hwnd);
        }
        card.invoke_repaint_desktop();
        ui.set_live_wallpaper_status("实时模糊会在磨砂界面显示时启动".into());
    }

    fn target(&mut self, index: usize, area: Option<Bounds>, now: Instant) -> Option<Source> {
        let Some(area) = area else {
            self.targets[index] = None;
            return None;
        };
        let target = self.targets[index].get_or_insert_with(|| Target {
            source: detect(area, index == BOARD),
            area,
            checked: now,
        });
        let renderer_closed = target
            .source
            .is_some_and(|source| unsafe { IsWindow(source.renderer as HWND) == 0 });
        if !renderer_closed && now - target.checked < Duration::from_secs(2) {
            if target.area == area {
                return target.source;
            }
            if let Some(source) = &mut target.source
                && intersection(source.coverage, area) == Some(area)
            {
                source.crop = Crop::at(area, area, source.origin);
                target.area = area;
                return Some(*source);
            }
        }
        *target = Target {
            source: detect(area, index == BOARD),
            area,
            checked: now,
        };
        target.source
    }

    fn tick(&mut self, ui: &crate::Board, card: &crate::Card) -> bool {
        use crate::{appearance, desktop};
        let now = Instant::now();
        let board = desktop::hwnd(ui.window()).ok();
        let deck = desktop::hwnd(card.window())
            .ok()
            .filter(|_| ui.get_desktop_visible());
        let foreground = unsafe { GetForegroundWindow() };
        let board_area = board
            .filter(|hwnd| {
                wants_board(ui)
                    && unsafe { IsIconic(*hwnd) } == 0
                    && !is_full_screen(*hwnd, foreground)
            })
            .and_then(client_bounds);
        let deck_area = deck
            .filter(|hwnd| {
                wants_deck(ui) && (Some(foreground) == board || !is_full_screen(*hwnd, foreground))
            })
            .and_then(rect)
            .map(bounds);
        let mut sources = [
            self.target(BOARD, board_area, now),
            self.target(DECK, deck_area, now),
        ];
        self.retry.retain(|(_, time)| now < *time);
        for source in &mut sources {
            if source.is_some_and(|source| self.retry.iter().any(|(root, _)| *root == source.root))
            {
                *source = None;
            }
        }

        if let Some(deck) = deck {
            // The board capture can also see the card if Explorer still hosts it.
            for source in sources.iter_mut().flatten() {
                let root = source.root as HWND;
                if unsafe { IsChild(root, deck) } != 0 {
                    if !desktop::separate_from_wallpaper(deck, root) {
                        self.retry.push((source.root, now + Duration::from_secs(3)));
                    } else {
                        card.invoke_repaint_desktop();
                    }
                }
            }
            for source in &mut sources {
                if source.is_some_and(|source| unsafe { IsChild(source.root as HWND, deck) } != 0) {
                    *source = None;
                }
            }
        }

        let crops_for = |root| {
            std::array::from_fn(|index| {
                sources[index]
                    .filter(|source| source.root == root)
                    .map(|source| source.capture(index))
            })
        };
        self.sessions
            .retain(|session| crops_for(session.root).iter().any(Option::is_some));
        for source in sources.iter().flatten() {
            if !self
                .sessions
                .iter()
                .any(|session| session.root == source.root)
            {
                match Stream::start(source.root, crops_for(source.root)) {
                    Ok(stream) => self.sessions.push(Session {
                        root: source.root,
                        stream,
                        first_frame_deadline: Some(now + Duration::from_secs(4)),
                    }),
                    Err(_) => self.retry.push((source.root, now + Duration::from_secs(3))),
                }
            }
        }

        if let Some(deck) = deck {
            if let Some(session) = self.sessions.first() {
                let root = unsafe { GetShellWindow() };
                let root = if root.is_null() {
                    session.root as HWND
                } else {
                    root
                };
                let _ = desktop::keep_above_wallpaper(deck, root);
            } else {
                restore_desktop(ui, card, deck);
            }
        }

        let mut board_repaint = false;
        self.sessions.retain_mut(|session| {
            let crops = crops_for(session.root);
            *session.stream.regions.lock().unwrap() = crops;
            match session.stream.frames.try_recv() {
                Ok(images) => {
                    session.first_frame_deadline = None;
                    for (index, image) in images.into_iter().enumerate() {
                        let Some((crop, image)) =
                            image.filter(|(crop, _)| crops[index] == Some(*crop))
                        else {
                            continue;
                        };
                        if index == BOARD {
                            ui.set_board_live_image(appearance::slint_bitmap(&image));
                            self.board_frame = Some((session.root, crop));
                            board_repaint = true;
                        } else {
                            card.set_live_frost_image(appearance::slint_bitmap(&image));
                            card.set_live_frost_active(true);
                            card.invoke_repaint_desktop();
                        }
                        self.displayed_crops[index] = Some(crop);
                    }
                    true
                }
                Err(TryRecvError::Empty)
                    if session
                        .first_frame_deadline
                        .is_none_or(|deadline| now < deadline) =>
                {
                    true
                }
                _ => {
                    self.retry
                        .push((session.root, now + Duration::from_secs(3)));
                    false
                }
            }
        });
        let board = sources[BOARD].filter(|source| {
            self.board_frame == Some((source.root, source.capture(BOARD)))
                && self
                    .sessions
                    .iter()
                    .any(|session| session.root == source.root)
        });
        let view = board.map(|source| (source.crop, source.capture(BOARD)));
        if self.board_view != view {
            board_repaint = true;
            self.board_view = view;
            if let Some(source) = board {
                let [x, y, _, _] = source.crop.viewport;
                let [left, top, right, bottom] = source.capture(BOARD).pixels.map(|n| n as f32);
                let [px, py, _, _] = source.crop.pixels.map(|n| n as f32);
                let [width, height] = source.crop.window_size.map(|n| n as f32);
                ui.set_board_live_view(crate::WallpaperView {
                    x: (x as f32 + left - px) / width,
                    y: (y as f32 + top - py) / height,
                    width: (right - left) / width,
                    height: (bottom - top) / height,
                });
            } else {
                ui.set_board_live_view(Default::default());
                ui.set_board_live_image(Default::default());
                self.board_frame = None;
            }
        }
        self.displayed_crops[BOARD] = view.map(|(crop, _)| crop);
        let deck_connected = sources[DECK].is_some_and(|source| {
            self.sessions
                .iter()
                .any(|session| session.root == source.root)
        });
        if !deck_connected && self.displayed_crops[DECK].take().is_some() {
            card.set_live_frost_active(false);
            card.set_live_frost_image(Default::default());
            card.invoke_repaint_desktop();
        }
        let status = match self.displayed_crops.map(|crop| crop.is_some()) {
            [true, true] => "主界面与桌面卡 · 最高 8 帧/秒",
            [true, false] => "主界面实时模糊 · 最高 8 帧/秒",
            [false, true] => "桌面卡实时模糊 · 最高 8 帧/秒",
            _ if !self.sessions.is_empty() => "正在连接 Wallpaper Engine",
            _ if !self.retry.is_empty() => "实时画面暂不可用 · 静态磨砂",
            _ if board_area.is_some() || deck_area.is_some() => "等待 Wallpaper Engine 的桌面画面",
            _ => "实时模糊已暂停",
        };
        if ui.get_live_wallpaper_status() != status {
            ui.set_live_wallpaper_status(status.into());
        }
        board_repaint
    }
}

#[cfg(test)]
pub fn verify_native_drag(ui: &crate::Board, done: impl FnOnce() + 'static) {
    let board = ui.as_weak();
    verify_move_size(ui, false, move || {
        verify_move_size(&board.unwrap(), true, done)
    });
}

#[cfg(test)]
fn verify_move_size(ui: &crate::Board, resize: bool, done: impl FnOnce() + 'static) {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{ClientToScreen, GetDC, GetPixel, ReleaseDC},
        },
    };
    const TEST_TIMER: usize = 0x4458;

    struct Drag {
        ui: slint::Weak<crate::Board>,
        position: RECT,
        resize: bool,
        samples: Vec<(f32, [u32; 7])>,
        result: Option<Result<(), String>>,
    }
    thread_local! { static TEST: RefCell<Option<Drag>> = const { RefCell::new(None) }; }

    unsafe extern "system" fn sample(hwnd: HWND, _: u32, _: usize, _: u32) {
        TEST.with_borrow_mut(|probe| {
            let Some(probe) = probe.as_mut() else { return };
            let active = MOVING_WINDOW.get() == hwnd;
            if active && let Some(ui) = probe.ui.upgrade() {
                let mut client = RECT::default();
                let pixels = unsafe {
                    GetClientRect(hwnd, &mut client);
                    let _ = DwmFlush();
                    let dc = GetDC(std::ptr::null_mut());
                    let pixels = std::array::from_fn(|index| {
                        // The left rail can stay fixed as the right edge moves.
                        // Sample the moving, unobstructed right gutter to check
                        // the newly exposed wallpaper, not the same screen pixels.
                        let x = client.right - (8. * ui.window().scale_factor()).round() as i32;
                        let mut point = POINT { x, y: client.bottom * (index as i32 + 2) / 10 };
                        ClientToScreen(hwnd, &mut point);
                        if WindowFromPoint(point) != hwnd {
                            return u32::MAX;
                        }
                        GetPixel(dc, point.x, point.y)
                    });
                    ReleaseDC(std::ptr::null_mut(), dc);
                    pixels
                };
                let view = ui.get_board_live_view();
                probe.samples.push((if probe.resize { view.width } else { view.x }, pixels));
                if probe.samples.len() < 3 {
                    let step = probe.samples.len() as i32 * 150;
                    let position = probe.position;
                    let (left, width, flags) = if probe.resize {
                        (position.left, position.right - position.left + step, 0)
                    } else {
                        (position.left + step, 0, SWP_NOSIZE)
                    };
                    unsafe {
                        SetWindowPos(
                            hwnd, std::ptr::null_mut(), left, position.top,
                            width, position.bottom - position.top,
                            flags | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    return;
                }
                let views_changed = probe.samples.windows(2).all(|pair| pair[0].0 != pair[1].0);
                let visible = probe.samples.iter().all(|frame| !frame.1.contains(&u32::MAX));
                let visible_pixels_changed = probe.samples.windows(2).all(|pair| pair[0].1 != pair[1].1);
                eprintln!("Wallpaper Engine during native {}: {:?}", if probe.resize { "resize" } else { "move" }, probe.samples);
                probe.result = Some(if !visible {
                    Err("Wallpaper probe covered or outside the display; repeat with an unobstructed window".into())
                } else if views_changed && visible_pixels_changed {
                    Ok(())
                } else {
                    Err(format!("viewport changed: {views_changed}, composited pixels changed: {visible_pixels_changed}"))
                });
            } else {
                probe.result = Some(Err("the Win32 move loop did not start".into()));
            }
            unsafe {
                KillTimer(hwnd, TEST_TIMER);
                PostMessageW(hwnd, WM_CANCELMODE, 0, 0);
                PostMessageW(hwnd, WM_KEYDOWN, 0x1b, 0); // Escape completes a keyboard move.
            }
        });
    }

    let hwnd = crate::desktop::hwnd(ui.window()).unwrap();
    let position = rect(hwnd).unwrap();
    TEST.with_borrow_mut(|current| {
        *current = Some(Drag {
            ui: ui.as_weak(),
            position,
            resize,
            samples: Vec::new(),
            result: None,
        });
    });
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        assert_ne!(SetTimer(hwnd, TEST_TIMER, 260, Some(sample)), 0);
        assert_ne!(
            PostMessageW(
                hwnd,
                WM_SYSCOMMAND,
                (if resize { SC_SIZE } else { SC_MOVE }) as usize,
                0
            ),
            0
        );
    }
    slint::Timer::single_shot(Duration::from_millis(1200), move || {
        unsafe {
            KillTimer(hwnd, TEST_TIMER);
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                position.left,
                position.top,
                position.right - position.left,
                position.bottom - position.top,
                SWP_NOACTIVATE,
            );
        }
        let result = TEST.with_borrow_mut(|current| current.take().and_then(|probe| probe.result));
        match result {
            Some(Ok(())) => done(),
            Some(Err(error)) => crate::native_tests::abort_probe(error),
            None => crate::native_tests::abort_probe("Wallpaper probe timed out".into()),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
        PAINTSTRUCT, UpdateWindow,
    };

    #[test]
    #[ignore = "requires a Windows 11 interactive desktop and Graphics Capture"]
    fn live_frames_are_blurred_and_change_with_the_source() {
        static SECOND_FRAME: AtomicBool = AtomicBool::new(false);
        unsafe extern "system" fn paint(hwnd: HWND, message: u32, w: usize, l: isize) -> isize {
            if message != WM_PAINT {
                return unsafe { DefWindowProcW(hwnd, message, w, l) };
            }
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let color = if SECOND_FRAME.load(Ordering::Relaxed) {
                    0x00ff0000
                } else {
                    0x000000ff
                };
                for (left, right, rgb) in [(0, 129, color), (129, 258, 0)] {
                    let brush = CreateSolidBrush(rgb);
                    FillRect(
                        dc,
                        &RECT {
                            left,
                            top: 0,
                            right,
                            bottom: 174,
                        },
                        brush,
                    );
                    DeleteObject(brush);
                }
                EndPaint(hwnd, &ps);
            }
            0
        }

        let fixture = crate::native_tests::TestWindow::new(
            "DaywardWallpaperCaptureFixture",
            Some(paint),
            RECT {
                left: 48,
                top: 48,
                right: 48 + 258,
                bottom: 48 + 174,
            },
        );
        let source_hwnd = fixture.0;
        unsafe {
            ShowWindow(source_hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(source_hwnd);
            let crop = Crop {
                pixels: [0, 0, 258, 174],
                viewport: [0, 0, 258, 174],
                window_size: [258, 174],
            };
            let stream = Stream::start(source_hwnd as usize, [Some(crop), Some(crop)]).unwrap();
            let recv = |channel: usize| {
                let until = Instant::now() + Duration::from_secs(5);
                loop {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    assert!(
                        Instant::now() < until,
                        "timed out waiting for color channel {channel}"
                    );
                    match stream.frames.recv_timeout(Duration::from_millis(20)) {
                        Ok([Some((_, board)), Some((_, deck))])
                            if deck.get_pixel(16, 28)[channel] > 220 =>
                        {
                            return [board, deck];
                        }
                        Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(error) => panic!("capture ended: {error}"),
                    }
                }
            };
            let first = recv(0);
            let board_midpoint = first[BOARD].width() / 2 - 1;
            assert!((20..235).contains(&first[BOARD].get_pixel(board_midpoint, 28)[0]));
            assert!((20..235).contains(&first[DECK].get_pixel(42, 28)[0]));
            std::thread::sleep(FRAME_INTERVAL * 2);
            SECOND_FRAME.store(true, Ordering::Relaxed);
            InvalidateRect(source_hwnd, std::ptr::null(), 0);
            UpdateWindow(source_hwnd);
            let second = recv(2);
            assert_ne!(first[BOARD], second[BOARD]);
            assert_ne!(first[DECK], second[DECK]);
            assert!((20..235).contains(&second[BOARD].get_pixel(board_midpoint, 28)[2]));
            assert!((20..235).contains(&second[DECK].get_pixel(42, 28)[2]));
            drop(stream);
        }
    }
}
