//! Screen snapshots are collected on layout changes or a new drag, never on each pointer tick.
use crate::Card;
use slint::ComponentHandle;
use windows_sys::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::{
        DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
        MONITORINFOEXW,
    },
    UI::{
        Shell::GetScaleFactorForMonitor,
        WindowsAndMessaging::{EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY},
    },
};

#[derive(Clone, Copy)]
pub(super) struct Screen {
    pub id: u64,
    pub bounds: RECT,
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
}

fn monitor_key(device: &[u16; 32]) -> u64 {
    let mut details = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let found = unsafe {
        EnumDisplayDevicesW(
            device.as_ptr(),
            0,
            &mut details,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    } != 0;
    // The GDI name can be reassigned after removing a display. Prefer the monitor
    // interface and store just its deterministic FNV-1a key in the local profile.
    let name: &[u16] = if found && details.DeviceID[0] != 0 {
        &details.DeviceID
    } else {
        device
    };
    name.iter()
        .copied()
        .take_while(|c| *c != 0)
        .flat_map(u16::to_le_bytes)
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, context: LPARAM) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return 1;
    }
    let work = info.monitorInfo.rcWork;
    if work.right <= work.left || work.bottom <= work.top {
        return 1;
    }
    let mut percent = 0;
    let dpi = if unsafe { GetScaleFactorForMonitor(monitor, &mut percent) } >= 0
        && (100..=500).contains(&percent)
    {
        (percent as u32 * 96 + 50) / 100
    } else {
        0
    };
    // EnumDisplayMonitors calls synchronously on the caller's thread.
    let screens = unsafe { &mut *(context as *mut Vec<Screen>) };
    screens.push(Screen {
        id: monitor_key(&info.szDevice),
        bounds: info.monitorInfo.rcMonitor,
        work,
        dpi,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_SCREENS: std::cell::RefCell<Option<Vec<Screen>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn available(card: &Card) -> Vec<Screen> {
    #[cfg(test)]
    if let Some(screens) = TEST_SCREENS.with_borrow(Clone::clone) {
        return screens;
    }
    let mut screens: Vec<Screen> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&raw mut screens) as isize,
        );
    }
    let fallback = crate::desktop::hwnd(card.window())
        .ok()
        .map(|w| unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(w) })
        .filter(|dpi| *dpi > 0)
        .unwrap_or(96);
    let single = screens.len() == 1;
    for screen in &mut screens {
        if single || screen.dpi == 0 {
            screen.dpi = fallback;
        }
    }
    screens
}
