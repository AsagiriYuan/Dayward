use crate::{Board, Theme, desktop};
use slint::ComponentHandle;
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    },
    UI::{
        Controls::MARGINS,
        WindowsAndMessaging::{GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, WS_CHILD, WS_EX_LAYERED},
    },
};

// Windows 11 24H2 added support for the Slint software surface's premultiplied alpha.
const DWMWA_REDIRECTIONBITMAP_ALPHA: i32 = 39;

pub fn apply_to_board(ui: &Board) {
    let Ok(window) = desktop::hwnd(ui.window()) else {
        return;
    };
    ui.set_board_acrylic_active(set(
        window,
        ui.get_prefer_acrylic_board(),
        ui.global::<Theme>().get_dark(),
    ));
}

pub fn set(window: HWND, enabled: bool, dark: bool) -> bool {
    let style = unsafe { GetWindowLongW(window, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
    if style & WS_CHILD != 0 || ex_style & WS_EX_LAYERED != 0 {
        return false;
    }
    let set_dwm = |attribute: i32, value: i32| unsafe {
        DwmSetWindowAttribute(
            window,
            attribute as u32,
            (&value as *const i32).cast(),
            size_of_val(&value) as u32,
        ) >= 0
    };
    set_dwm(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    let active = enabled
        && set_dwm(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW)
        && set_dwm(DWMWA_REDIRECTIONBITMAP_ALPHA, 1);
    if !active {
        set_dwm(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
        set_dwm(DWMWA_REDIRECTIONBITMAP_ALPHA, 0);
    }
    let _ = unsafe { DwmExtendFrameIntoClientArea(window, &MARGINS::default()) };
    active
}
#[cfg(test)]
pub fn verify_composited_board(ui: &Board) {
    let window = desktop::hwnd(ui.window()).unwrap();
    let weak = ui.as_weak();
    verify_composited_window(window, true, move || {
        assert!(weak.unwrap().get_board_acrylic_active());
    });
}

#[cfg(test)]
pub fn verify_composited_card(card: &crate::Card, done: impl FnOnce() + 'static) {
    verify_composited_window(desktop::hwnd(card.window()).unwrap(), false, done);
}

#[cfg(test)]
fn verify_composited_window(window: HWND, activate: bool, done: impl FnOnce() + 'static) {
    use std::{ptr::null_mut as nil, time::Duration};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                BeginPaint, ClientToScreen, CreateSolidBrush, DeleteObject, EndPaint, FillRect,
                GetDC, GetPixel, InvalidateRect, PAINTSTRUCT, ReleaseDC, UpdateWindow,
            },
        },
        System::Threading::{AttachThreadInput, GetCurrentThreadId},
        UI::WindowsAndMessaging::*,
    };

    unsafe extern "system" fn paint(hwnd: HWND, message: u32, w: usize, l: isize) -> isize {
        if message != WM_PAINT {
            return unsafe { DefWindowProcW(hwnd, message, w, l) };
        }
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut area = RECT::default();
            GetClientRect(hwnd, &mut area);
            let color = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32;
            let brushes = [
                CreateSolidBrush(color),
                CreateSolidBrush(color ^ 0x0000ffff),
            ];
            for (stripe, x) in (area.left..area.right).step_by(4).enumerate() {
                let part = RECT {
                    left: x,
                    right: (x + 4).min(area.right),
                    ..area
                };
                FillRect(dc, &part, brushes[stripe % 2]);
            }
            for brush in brushes {
                DeleteObject(brush);
            }
            EndPaint(hwnd, &ps);
        }
        0
    }

    fn sample(window: HWND, activate: bool) -> [u32; 16] {
        unsafe {
            let mut area = RECT::default();
            GetClientRect(window, &mut area);
            let mut position = POINT {
                x: area.right / 2,
                y: if activate { area.bottom * 3 / 4 } else { 8 },
            };
            ClientToScreen(window, &mut position);
            let _ = DwmFlush();
            if !activate {
                assert_eq!(WindowFromPoint(position), window);
            }
            let dc = GetDC(nil());
            let result = std::array::from_fn(|x| GetPixel(dc, position.x + x as i32, position.y));
            ReleaseDC(nil(), dc);
            result
        }
    }

    if !activate {
        eprintln!(
            "deck start focus: {}",
            unsafe { GetForegroundWindow() } == window
        );
    }
    let previous = unsafe { GetForegroundWindow() };
    let fixture = unsafe {
        let mut area = RECT::default();
        GetWindowRect(window, &mut area);
        let backdrop =
            crate::native_tests::TestWindow::new("DaywardAcrylicFixture", Some(paint), area);
        let fixture = backdrop.0;
        SetWindowLongPtrW(fixture, GWLP_USERDATA, 0x001020ff);
        SetWindowPos(
            fixture,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetWindowPos(
            window,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        if !activate {
            SetWindowPos(
                fixture,
                window,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        if activate {
            let test_thread = GetCurrentThreadId();
            let foreground_thread = GetWindowThreadProcessId(previous, nil());
            let linked = foreground_thread != 0
                && foreground_thread != test_thread
                && AttachThreadInput(test_thread, foreground_thread, 1) != 0;
            BringWindowToTop(window);
            SetForegroundWindow(window);
            if linked {
                AttachThreadInput(test_thread, foreground_thread, 0);
            }
        }
        UpdateWindow(fixture);
        backdrop
    };

    slint::Timer::single_shot(Duration::from_millis(300), move || {
        let first_focused = unsafe { GetForegroundWindow() } == window;
        let first = sample(window, activate);
        unsafe {
            SetWindowLongPtrW(fixture.0, GWLP_USERDATA, 0x00ff6010);
            InvalidateRect(fixture.0, std::ptr::null(), 0);
            UpdateWindow(fixture.0);
        }
        slint::Timer::single_shot(Duration::from_millis(320), move || {
            let second_focused = unsafe { GetForegroundWindow() } == window;
            let second = sample(window, activate);

            unsafe {
                SetWindowPos(
                    window,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            drop(fixture);
            if first_focused && second_focused && !previous.is_null() && previous != window {
                unsafe { SetForegroundWindow(previous) };
            }
            let spread = |pixels: [u32; 16]| {
                let min = pixels.iter().map(|c| c & 0xff).min().unwrap();
                let max = pixels.iter().map(|c| c & 0xff).max().unwrap();
                max - min
            };
            eprintln!(
                "Acrylic backdrop sample: {:06x} → {:06x}, stripe spread {} → {}, focus {first_focused} → {second_focused}",
                first[0],
                second[0],
                spread(first),
                spread(second)
            );
            assert!(first.iter().chain(&second).all(|pixel| *pixel != u32::MAX));
            assert_ne!(
                first, second,
                "Acrylic client pixels should follow the window underneath"
            );
            let limit = if activate { 45 } else { 8 };
            assert!(
                spread(first) < limit && spread(second) < limit,
                "native acrylic must blur the stripes"
            );
            assert!(
                activate || (!first_focused && !second_focused),
                "the desktop card took focus"
            );
            done();
        });
    });
}

#[cfg(test)]
pub static SHELL_CHECK_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub fn verify_show_desktop(board: &Board, card: &crate::Card, done: impl FnOnce() + 'static) {
    use std::{
        cell::Cell,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        rc::Rc,
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        System::Threading::CREATE_NO_WINDOW,
        UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindowVisible, WindowFromPoint},
    };
    let hwnd = desktop::hwnd(card.window()).unwrap();
    let board = desktop::hwnd(board.window()).unwrap();
    let marker =
        std::env::temp_dir().join(format!("Dayward-ShowDesktop-{}.txt", std::process::id()));
    let mut child = Command::new("pwsh.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Sta",
            "-Command",
            r#"
            $ErrorActionPreference='Stop'
            $shell=New-Object -ComObject Shell.Application
            $shell.ToggleDesktop()
            try {
                [IO.File]::WriteAllText($env:DAYWARD_DESKTOP_PROBE, 'visible')
                Start-Sleep -Milliseconds 1500
            } finally {
                $shell.ToggleDesktop()
                [IO.File]::WriteAllText($env:DAYWARD_DESKTOP_PROBE, 'restored')
            }
        "#,
        ])
        .env("DAYWARD_DESKTOP_PROBE", &marker)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();

    let observed = Rc::new(Cell::new(false));
    let marker_check = marker.clone();
    let sample = observed.clone();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(110),
        move || {
            if !std::fs::read_to_string(&marker_check).is_ok_and(|stage| stage == "visible") {
                return;
            }
            let mut area = RECT::default();
            let center = unsafe {
                GetWindowRect(hwnd, &mut area);
                POINT {
                    x: (area.left + area.right) / 2,
                    y: (area.top + area.bottom) / 2,
                }
            };
            let hit = unsafe { WindowFromPoint(center) };
            let hidden = unsafe { IsIconic(board) != 0 || IsWindowVisible(board) == 0 };
            if !sample.get() {
                use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
                let mut class = [0u16; 128];
                let len = unsafe { GetClassNameW(hit, class.as_mut_ptr(), class.len() as i32) };
                let kind = String::from_utf16_lossy(&class[..len as usize]);
                eprintln!(
                    "Shell sample at ({},{}): board hidden={hidden}, deck visible={}, minimized={}, hit={kind} matches={}",
                    center.x, center.y, unsafe { IsWindowVisible(hwnd) }, unsafe { IsIconic(hwnd) }, hit == hwnd
                );
            }
            if hidden && hit == hwnd {
                sample.set(true);
            }
        },
    );
    slint::Timer::single_shot(Duration::from_millis(4200), move || {
        timer.stop();
        let restored = std::fs::read_to_string(&marker).is_ok_and(|stage| stage == "restored");
        if restored {
            let _ = std::fs::remove_file(&marker);
        }
        let status = child.try_wait().unwrap();
        eprintln!(
            "Show Desktop restored: {restored}; card visible above shell: {}",
            observed.get()
        );
        if !(status.is_some_and(|state| state.success()) && restored && observed.get()) {
            // Report outside the native callback so the test can unwind and clean up.
            SHELL_CHECK_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
            slint::quit_event_loop().unwrap();
            return;
        }
        done();
    });
}
