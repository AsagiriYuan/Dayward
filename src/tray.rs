use std::{
    cell::Cell,
    mem::size_of,
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const ICON_ID: u32 = 1;
const APP_ICON_RESOURCE: usize = 101;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const CALLBACK: u32 = WM_APP + 1;
const REFIT: u32 = WM_APP + 2;
const SUBCLASS_ID: usize = 1;

fn receiver_title() -> Vec<u16> {
    #[cfg(not(test))]
    let name = "Dayward.MemberStore.Tray".to_owned();
    #[cfg(test)]
    let name = format!("Dayward.MemberStore.Test.{}.Tray", std::process::id());
    super::desktop::wide(&name)
}

fn post_to_receiver(msg: u32, wparam: WPARAM) -> bool {
    unsafe {
        let hwnd = FindWindowW(
            super::desktop::wide("STATIC").as_ptr(),
            receiver_title().as_ptr(),
        );
        !hwnd.is_null() && PostMessageW(hwnd, msg, wparam, 0) != 0
    }
}

// A second manual launch uses the same Open command as the tray menu.
pub fn request_open() -> bool {
    post_to_receiver(WM_COMMAND, Action::Open as usize)
}

pub fn request_layout() {
    post_to_receiver(REFIT, 0);
}

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Action {
    Open = 1,
    Hide = 2,
    Exit = 3,
    ClockChanged,
    Resume,
    WorkAreaChanged,
    Restore,
    Reminder,
}

struct State {
    visible: Cell<bool>,
    refresh_icon: Cell<bool>,
    desktop: Cell<bool>,
    taskbar_created: u32,
    action: Rc<dyn Fn(Action)>,
}

pub struct Tray {
    hwnd: HWND,
    state: Box<State>,
    #[cfg(test)]
    pub fail_next_registration: Cell<bool>,
}

impl Tray {
    pub fn new(action: impl Fn(Action) + 'static) -> std::io::Result<Self> {
        let state = Box::new(State {
            visible: Cell::new(false),
            refresh_icon: Cell::new(false),
            desktop: Cell::new(false),
            taskbar_created: unsafe {
                RegisterWindowMessageW(super::desktop::wide("TaskbarCreated").as_ptr())
            },
            action: Rc::new(action),
        });
        let class = super::desktop::wide("STATIC");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                receiver_title().as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error());
        }

        let data = (&*state as *const State) as usize;
        if unsafe { SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, data) } == 0 {
            let error = std::io::Error::last_os_error();
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err(error);
        }
        Ok(Self {
            hwnd,
            state,
            #[cfg(test)]
            fail_next_registration: Cell::new(false),
        })
    }

    fn set_visible(&self, visible: bool) -> bool {
        // Explorer can lose just this icon without broadcasting TaskbarCreated.
        // Probe on demand only. A missing rectangle can also be transient, so
        // let the shell confirm registration with ADD/MODIFY before giving up.
        if !self.state.refresh_icon.replace(false)
            && self.state.visible.get() == visible
            && (!visible || self.is_visible())
        {
            return true;
        }
        self.state.visible.set(false);
        #[cfg(test)]
        if visible && self.fail_next_registration.replace(false) {
            return false;
        }
        let mut icon = icon_data(self.hwnd);
        unsafe {
            if visible {
                // TaskbarCreated can also mean a DPI change with the icon still present.
                if icon.hIcon.is_null()
                    || (Shell_NotifyIconW(NIM_ADD, &icon) == 0
                        && Shell_NotifyIconW(NIM_MODIFY, &icon) == 0)
                {
                    return false;
                }
                icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                if Shell_NotifyIconW(NIM_SETVERSION, &icon) == 0 {
                    Shell_NotifyIconW(NIM_DELETE, &icon);
                    return false;
                }
            } else {
                Shell_NotifyIconW(NIM_DELETE, &icon);
            }
        }
        self.state.visible.set(visible);
        true
    }

    pub fn sync(&self, desktop: bool, background: bool) -> bool {
        self.state.desktop.set(desktop);
        self.set_visible(desktop || background)
    }

    pub fn retire(&self) {
        // Slint may retain callbacks after its event loop returns. Stop advertising
        // the receiver before the instance mutex is released, independent of Rc drops.
        unsafe {
            SetWindowTextW(self.hwnd, null());
        }
        self.set_visible(false);
    }

    pub fn notify(&self, title: &str, body: &str) -> bool {
        if !self.set_visible(true) {
            return false;
        }
        let mut icon = icon_data(self.hwnd);
        icon.uFlags = NIF_INFO;
        icon.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        copy_text(&mut icon.szInfoTitle, title);
        copy_text(&mut icon.szInfo, body);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &icon) != 0 }
    }

    pub fn is_visible(&self) -> bool {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        };
        let mut bounds = RECT::default();
        unsafe { Shell_NotifyIconGetRect(&id, &mut bounds) >= 0 }
    }

    #[cfg(test)]
    pub fn remove_icon_for_test(&self) {
        assert_ne!(
            unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(self.hwnd)) },
            0
        );
    }

    #[cfg(test)]
    pub fn simulate_taskbar(&self, remove_icon: bool) {
        assert_ne!(self.state.taskbar_created, 0);
        unsafe {
            if remove_icon {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(self.hwnd));
            }
            SendMessageW(self.hwnd, self.state.taskbar_created, 0, 0);
        }
    }

    #[cfg(test)]
    pub fn simulate_display_change(&self) {
        unsafe {
            SendMessageW(self.hwnd, WM_DISPLAYCHANGE, 32, 0);
        }
    }

    #[cfg(test)]
    pub fn simulate_resume(&self) {
        unsafe {
            SendMessageW(
                self.hwnd,
                WM_POWERBROADCAST,
                PBT_APMRESUMEAUTOMATIC as WPARAM,
                0,
            );
        }
    }

    #[cfg(test)]
    pub fn invoke(&self, action: Action) {
        unsafe {
            if matches!(action, Action::ClockChanged) {
                SendMessageW(self.hwnd, WM_TIMECHANGE, 0, 0);
            } else if matches!(action, Action::Open) {
                SendMessageW(self.hwnd, CALLBACK, 0, NIN_SELECT as LPARAM);
            } else if matches!(action, Action::Reminder) {
                SendMessageW(self.hwnd, CALLBACK, 0, NIN_BALLOONUSERCLICK as LPARAM);
            } else {
                SendMessageW(self.hwnd, WM_COMMAND, action as WPARAM, 0);
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.set_visible(false);
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(window_proc), SUBCLASS_ID);
            DestroyWindow(self.hwnd);
        }
    }
}

pub fn can_notify() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) >= 0 && state == QUNS_ACCEPTS_NOTIFICATIONS }
}

fn copy_text(dst: &mut [u16], text: &str) {
    let mut end = 0;
    for c in text.chars() {
        if end + c.len_utf16() >= dst.len() {
            break;
        }
        end += c.encode_utf16(&mut dst[end..]).len();
    }
    dst[end] = 0;
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: CALLBACK,
        hIcon: unsafe {
            LoadImageW(
                GetModuleHandleW(null()),
                APP_ICON_RESOURCE as *const u16,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            )
        },
        ..Default::default()
    };
    let name = super::desktop::wide("循日 Dayward");
    icon.szTip[..name.len()].copy_from_slice(&name);
    icon
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // Tray owns this state until it removes the subclass and destroys the window.
    let state = unsafe { &*(data as *const State) };
    if msg != 0 && msg == state.taskbar_created {
        state.refresh_icon.set(state.visible.get());
        queue(state, Action::Restore);
    }
    let resumed = msg == WM_POWERBROADCAST
        && matches!(
            wparam as u32,
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESTANDBY | PBT_APMRESUMECRITICAL
        );
    // A release can arrive before the deferred work-area refresh. Ordinary
    // per-monitor DPI changes during a deliberate drag must not cancel it.
    if resumed
        || msg == WM_DISPLAYCHANGE
        || (msg == WM_POWERBROADCAST && wparam as u32 == PBT_APMSUSPEND)
    {
        crate::placement::interrupt_drag();
    }
    if matches!(msg, WM_DISPLAYCHANGE | REFIT | WM_DPICHANGED)
        || (msg == WM_SETTINGCHANGE
            && matches!(wparam as u32, SPI_SETWORKAREA | SPI_SETLOGICALDPIOVERRIDE))
        || resumed
    {
        queue(state, Action::WorkAreaChanged);
    }
    if resumed {
        queue(state, Action::Resume);
    } else if matches!(
        msg,
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_TIMECHANGE | WM_SETTINGCHANGE
    ) {
        queue(state, Action::ClockChanged);
    }
    if msg == CALLBACK {
        let event = lparam as u32 & 0xffff;
        match event {
            NIN_SELECT | NIN_KEYSELECT => queue(state, Action::Open),
            NIN_BALLOONUSERCLICK => queue(state, Action::Reminder),
            WM_CONTEXTMENU => {
                let x = wparam as i16 as i32;
                let y = (wparam >> 16) as i16 as i32;
                show_menu(hwnd, x, y, state.desktop.get());
            }
            _ => {}
        }
        return 0;
    }
    if msg == WM_COMMAND {
        let action = match wparam & 0xffff {
            1 => Action::Open,
            2 => Action::Hide,
            3 => Action::Exit,
            _ => return 0,
        };
        queue(state, action);
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn queue(state: &State, action: Action) {
    let handler = state.action.clone();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || handler(action));
}

fn show_menu(hwnd: HWND, x: i32, y: i32, desktop: bool) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (action, label) in [
            (Action::Open, "打开看板"),
            (Action::Hide, "关闭桌面卡"),
            (Action::Exit, "退出循日"),
        ] {
            if !desktop && matches!(action, Action::Hide) {
                continue;
            }
            AppendMenuW(
                menu,
                MF_STRING,
                action as usize,
                super::desktop::wide(label).as_ptr(),
            );
        }
        let mut point = POINT { x, y };
        if x == -1 && y == -1 {
            GetCursorPos(&mut point);
        }
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if choice != 0 {
            PostMessageW(hwnd, WM_COMMAND, choice as usize, 0);
        } else {
            Shell_NotifyIconW(NIM_SETFOCUS, &icon_data(hwnd));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for_icon(tray: &Tray, expected: bool) -> bool {
        let start = Instant::now();
        while tray.is_visible() != expected {
            if start.elapsed() > Duration::from_millis(750) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    #[test]
    #[ignore = "requires an interactive Windows taskbar"]
    fn native_icon_lifecycle() {
        assert_eq!(std::env::var("DAYWARD_RUN_GUI_TEST").as_deref(), Ok("1"));
        let tray = Tray::new(|_| {}).unwrap();
        let mut late = 0;
        for _ in 0..40 {
            assert!(tray.sync(false, true));
            late += usize::from(!tray.is_visible());
            assert!(wait_for_icon(&tray, true), "icon never appeared");
            assert!(tray.sync(false, false));
            assert!(wait_for_icon(&tray, false), "icon never disappeared");
        }
        eprintln!("Delayed taskbar bounds after successful registration: {late}/40");
        assert!(tray.sync(true, false));
        assert!(wait_for_icon(&tray, true));
        // Drop just our own icon, without sending TaskbarCreated.
        tray.remove_icon_for_test();
        assert!(wait_for_icon(&tray, false));
        assert!(tray.sync(true, false));
        assert!(
            wait_for_icon(&tray, true),
            "stale cache after silent icon loss"
        );
        assert!(tray.sync(false, false));
        assert!(wait_for_icon(&tray, false));
    }
}
