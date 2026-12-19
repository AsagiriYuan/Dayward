use std::{ffi::c_void, ptr::null_mut as nil};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::{
            DWMNCRP_DISABLED, DWMNCRP_ENABLED, DWMWA_NCRENDERING_POLICY,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND,
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BLENDFUNCTION, CreateCompatibleDC,
            CreateDIBSection, CreateRoundRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
            RDW_INVALIDATE, RDW_NOFRAME, RDW_UPDATENOW, RedrawWindow, SelectObject, SetWindowRgn,
        },
    },
    UI::{
        Controls::MARGINS,
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
unsafe extern "system" fn find_view(top: HWND, out: LPARAM) -> BOOL32 {
    let cls = wide("SHELLDLL_DefView");
    let view = unsafe { FindWindowExW(top, nil(), cls.as_ptr(), std::ptr::null()) };
    if !view.is_null() {
        unsafe { *(out as *mut HWND) = view };
        0
    } else {
        1
    }
}
type BOOL32 = i32;
pub fn hwnd(window: &slint::Window) -> Result<HWND, String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    let Ok(handle) = handle.window_handle() else {
        return Err("无法取得桌面卡窗口。".into());
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err("桌面卡需要 Windows 窗口。".into());
    };
    let hwnd = handle.hwnd.get() as HWND;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != std::process::id() {
        return Err("原窗口已失效。".into());
    }
    Ok(hwnd)
}

pub fn window_alive(window: &slint::Window) -> bool {
    hwnd(window).is_ok()
}

const FRAME_STYLE: u32 = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
const FRAME_EX_STYLE: u32 =
    WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME | WS_EX_STATICEDGE | WS_EX_APPWINDOW;

const DESKTOP_SUBCLASS: usize = 1;
const CORNER_RADIUS_DIP: u32 = 18;

fn corner_diameter(dpi: u32) -> i32 {
    (CORNER_RADIUS_DIP * 2 * dpi + 48) as i32 / 96
}

fn update_corner_region(window: HWND) {
    unsafe {
        let mut bounds = RECT::default();
        if GetWindowRect(window, &mut bounds) == 0 {
            return;
        }
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let dpi = GetDpiForWindow(window);
        let diameter = corner_diameter(if dpi == 0 { 96 } else { dpi })
            .min(width)
            .min(height);
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if !region.is_null() && SetWindowRgn(window, region, 1) == 0 {
            // Windows owns the region only after a successful call.
            DeleteObject(region);
        }
    }
}

// Show Desktop may move Explorer above a visible, non-activating DWM popup.
// Check only visible Acrylic cards, and never raise one over an application.
const ACRYLIC_SHELL_TIMER: usize = 0x44575941;

fn restore_shell_order(card: HWND) {
    unsafe {
        let mut bounds = RECT::default();
        if IsWindowVisible(card) == 0
            || IsIconic(card) != 0
            || GetWindowRect(card, &mut bounds) == 0
        {
            return;
        }
        let hit = WindowFromPoint(POINT {
            x: (bounds.left + bounds.right) / 2,
            y: (bounds.top + bounds.bottom) / 2,
        });
        if hit.is_null() || hit == card {
            return;
        }
        let root = GetAncestor(hit, GA_ROOT);
        if root.is_null() || root == card {
            return;
        }
        let view = FindWindowExW(
            root,
            nil(),
            windows_sys::w!("SHELLDLL_DefView"),
            std::ptr::null(),
        );
        if !view.is_null() && (hit == root || hit == view || IsChild(view, hit) != 0) {
            keep_above_wallpaper(card, root);
        }
    }
}

// Explorer and the window backend may trigger frame recalculation after SetParent.
unsafe extern "system" fn deck_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    acrylic: usize,
) -> LRESULT {
    match message {
        WM_NCCALCSIZE | WM_NCPAINT => return 0,
        // Keep the transient material composed without activating the desktop card.
        WM_NCACTIVATE if acrylic != 0 => return unsafe { DefWindowProcW(hwnd, message, 1, -1) },
        WM_NCACTIVATE => return 1,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_TIMER if wparam == ACRYLIC_SHELL_TIMER => {
            if acrylic != 0 {
                restore_shell_order(hwnd);
            }
            return 0;
        }
        WM_SHOWWINDOW if acrylic != 0 => unsafe {
            if wparam == 0 {
                KillTimer(hwnd, ACRYLIC_SHELL_TIMER);
            } else {
                SetTimer(hwnd, ACRYLIC_SHELL_TIMER, 500, None);
            }
        },
        WM_NCDESTROY => unsafe {
            KillTimer(hwnd, ACRYLIC_SHELL_TIMER);
            RemoveWindowSubclass(hwnd, Some(deck_window_proc), id);
        },
        _ => {}
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if matches!(message, WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT) {
        crate::tray::request_layout();
    }
    if acrylic == 0
        && (message == WM_SIZE || message == WM_DPICHANGED_AFTERPARENT)
        && unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED == 0 }
    {
        update_corner_region(hwnd);
    }
    result
}

pub fn attach(window: &slint::Window) -> Result<(), String> {
    let card = hwnd(window)?;
    unsafe {
        let mut view: *mut c_void = nil();
        EnumWindows(Some(find_view), (&mut view as *mut HWND) as isize);
        if view.is_null() {
            return Err("当前桌面层不可用，可继续使用看板。".into());
        }
        KillTimer(card, ACRYLIC_SHELL_TIMER);
        if SetWindowSubclass(card, Some(deck_window_proc), DESKTOP_SUBCLASS, 0) == 0 {
            return Err("无法关闭桌面卡的系统标题栏。".into());
        }
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 0,
        };
        let _ = DwmExtendFrameIntoClientArea(card, &margins);
        let corner = DWMWCP_DEFAULT;
        let _ = DwmSetWindowAttribute(
            card,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            size_of_val(&corner) as u32,
        );
        let policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            card,
            DWMWA_NCRENDERING_POLICY as u32,
            (&policy as *const i32).cast(),
            size_of::<i32>() as u32,
        );

        let style = GetWindowLongW(card, GWL_STYLE) as u32;
        SetWindowLongW(
            card,
            GWL_STYLE,
            ((style & !(WS_POPUP | FRAME_STYLE)) | WS_CHILD) as i32,
        );
        SetWindowLongW(
            card,
            GWL_EXSTYLE,
            ((GetWindowLongW(card, GWL_EXSTYLE) as u32 & !FRAME_EX_STYLE)
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW) as i32,
        );
        if GetParent(card) != view {
            SetParent(card, view);
        }
        if GetParent(card) != view {
            return Err("桌面挂载失败，请继续使用看板。".into());
        }
        if SetWindowPos(
            card,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) == 0
        {
            return Err("桌面卡定位失败".into());
        }
        if GetWindowLongW(card, GWL_EXSTYLE) as u32 & WS_EX_LAYERED == 0 {
            update_corner_region(card);
        }
        RedrawWindow(
            card,
            std::ptr::null(),
            nil(),
            RDW_INVALIDATE | RDW_NOFRAME | RDW_UPDATENOW,
        );
        Ok(())
    }
}

pub fn separate_from_wallpaper(card: HWND, source: HWND) -> bool {
    unsafe {
        if IsChild(source, card) == 0 {
            return true;
        }
        let mut position = RECT::default();
        if GetWindowRect(card, &mut position) == 0 {
            return false;
        }
        SetParent(card, nil());
        if IsChild(source, card) != 0 {
            return false;
        }
        let style = GetWindowLongW(card, GWL_STYLE) as u32;
        SetWindowLongW(
            card,
            GWL_STYLE,
            ((style & !(WS_CHILD | FRAME_STYLE)) | WS_POPUP) as i32,
        );
        SetWindowPos(
            card,
            HWND_BOTTOM,
            position.left,
            position.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) != 0
            && keep_above_wallpaper(card, source)
    }
}

pub fn keep_above_wallpaper(card: HWND, source: HWND) -> bool {
    unsafe {
        if IsWindow(source) == 0 {
            return false;
        }
        if GetAncestor(card, GA_ROOT) != card {
            return IsChild(source, card) == 0;
        }
        if IsIconic(card) != 0 {
            ShowWindow(card, SW_SHOWNOACTIVATE);
        }
        // Keep the popup immediately above the desktop shell in the normal Z order.
        let above = GetWindow(source, GW_HWNDPREV);
        if above == card && IsWindowVisible(card) != 0 {
            return true;
        }
        let insert_after = if above.is_null()
            || (GetWindowLongW(above, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST) != 0
        {
            HWND_TOP
        } else if above == card {
            GetWindow(card, GW_HWNDPREV)
        } else {
            above
        };
        SetWindowPos(
            card,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) != 0
    }
}

pub fn set_card_acrylic(window: &slint::Window, enable: bool, dark: bool) -> Result<bool, String> {
    let card = hwnd(window)?;
    if !enable {
        crate::acrylic::set(card, false, dark);
        attach(window)?;
        return Ok(false);
    }
    unsafe {
        let root = GetAncestor(card, GA_ROOT);
        let shell = if root == card { GetShellWindow() } else { root };
        if shell.is_null() {
            return Ok(false);
        }
        if !separate_from_wallpaper(card, shell) {
            attach(window)?;
            return Ok(false);
        }
        if SetWindowSubclass(card, Some(deck_window_proc), DESKTOP_SUBCLASS, 1) == 0 {
            attach(window)?;
            return Ok(false);
        }
        // DWM needs a captioned top-level redirection surface; WM_NCCALCSIZE hides its frame.
        let style = GetWindowLongW(card, GWL_STYLE) as u32;
        let ex = GetWindowLongW(card, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            card,
            GWL_STYLE,
            ((style & !WS_CHILD) | WS_POPUP | WS_CAPTION) as i32,
        );
        SetWindowLongW(card, GWL_EXSTYLE, (ex & !WS_EX_LAYERED) as i32);
        SetWindowRgn(card, nil(), 0);
        let policy = DWMNCRP_ENABLED;
        DwmSetWindowAttribute(
            card,
            DWMWA_NCRENDERING_POLICY as u32,
            (&policy as *const i32).cast(),
            size_of_val(&policy) as u32,
        );
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            card,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            size_of_val(&corner) as u32,
        );
        let native = crate::acrylic::set(card, true, dark);
        SetWindowPos(
            card,
            nil(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        if native
            && keep_above_wallpaper(card, shell)
            && SetTimer(card, ACRYLIC_SHELL_TIMER, 500, None) != 0
        {
            PostMessageW(card, WM_NCACTIVATE, 1, -1);
            RedrawWindow(
                card,
                std::ptr::null(),
                nil(),
                RDW_INVALIDATE | RDW_UPDATENOW,
            );
            return Ok(true);
        }
        crate::acrylic::set(card, false, dark);
        attach(window)?;
        Ok(false)
    }
}

pub fn recolor_card_acrylic(window: &slint::Window, dark: bool) {
    if let Ok(card) = hwnd(window) {
        crate::acrylic::set(card, true, dark);
        unsafe { PostMessageW(card, WM_NCACTIVATE, 1, -1) };
    }
}

fn corner_alpha(x: i32, y: i32, width: i32, height: i32, radius: f32) -> u8 {
    let edge_x = x.min(width - x - 1) as f32 + 0.5;
    let edge_y = y.min(height - y - 1) as f32 + 0.5;
    if edge_x >= radius || edge_y >= radius {
        return 255;
    }
    let distance = (radius - edge_x).hypot(radius - edge_y);
    ((radius + 0.5 - distance).clamp(0., 1.) * 255.).round() as u8
}

fn premultiplied_bgra(src: &slint::Rgba8Pixel, alpha: u8) -> [u8; 4] {
    let channel = |n: u8| (u16::from(n) * u16::from(alpha) / 255) as u8;
    [channel(src.b), channel(src.g), channel(src.r), alpha]
}

fn rounded_bgra(
    pixels: &[slint::Rgba8Pixel],
    output: &mut [[u8; 4]],
    width: i32,
    height: i32,
    radius: f32,
) {
    // Keep the linear pass free of pixel coordinates and edge branches.
    for (dst, src) in output.iter_mut().zip(pixels) {
        *dst = premultiplied_bgra(src, src.a);
    }
    // Mirror coverage, never the underlying colors. Re-read the original
    // alpha to avoid rounding twice on translucent wallpaper edges.
    for y in 0..radius.floor() as i32 {
        for x in 0..radius.floor() as i32 {
            let mask = corner_alpha(x, y, width, height, radius);
            if mask == 255 {
                continue;
            }
            for row in [y, height - 1 - y] {
                for col in [x, width - 1 - x] {
                    let i = row as usize * width as usize + col as usize;
                    let alpha = (u16::from(mask) * u16::from(pixels[i].a) / 255) as u8;
                    output[i] = premultiplied_bgra(&pixels[i], alpha);
                }
            }
        }
    }
}

pub fn present_rounded(window: &slint::Window) {
    let Ok(hwnd) = hwnd(window) else { return };
    let old = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if old & WS_EX_NOACTIVATE == 0 {
        return;
    }
    let Ok(snapshot) = window.take_snapshot() else {
        return;
    };
    let (width, height) = (snapshot.width() as i32, snapshot.height() as i32);
    if width <= 0 || height <= 0 {
        return;
    }
    let dpi = (window.scale_factor() * 96.).round() as u32;
    let radius = corner_diameter(dpi).min(width).min(height) as f32 / 2.;
    unsafe {
        let dc = CreateCompatibleDC(nil());
        if dc.is_null() {
            return;
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of_val(&info.bmiHeader) as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = nil();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, nil(), 0);
        if bitmap.is_null() || bits.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
            return;
        }
        let previous = SelectObject(dc, bitmap);
        if previous.is_null() {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return;
        }
        let output =
            std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), snapshot.as_slice().len());
        rounded_bgra(snapshot.as_slice(), output, width, height, radius);

        let was_layered = old & WS_EX_LAYERED != 0;
        if !was_layered {
            SetWindowLongW(hwnd, GWL_EXSTYLE, (old | WS_EX_LAYERED) as i32);
        }
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let origin = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let applied = UpdateLayeredWindow(
            hwnd,
            nil(),
            std::ptr::null(),
            &size,
            dc,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        ) != 0;
        if applied && !was_layered {
            SetWindowRgn(hwnd, nil(), 1);
        } else if !applied {
            SetWindowLongW(hwnd, GWL_EXSTYLE, (old & !WS_EX_LAYERED) as i32);
            update_corner_region(hwnd);
            RedrawWindow(hwnd, std::ptr::null(), nil(), RDW_INVALIDATE | RDW_NOFRAME);
        }
        SelectObject(dc, previous);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

#[cfg(test)]
pub fn uses_alpha_edges(window: &slint::Window) -> bool {
    hwnd(window)
        .is_ok_and(|hwnd| unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0 })
}
#[cfg(test)]
pub fn has_no_frame(window: &slint::Window) -> bool {
    let Ok(hwnd) = hwnd(window) else { return false };
    unsafe {
        SendMessageW(hwnd, WM_NCPAINT, 1, 0);
        let mut outer = std::mem::zeroed::<RECT>();
        let mut inner = std::mem::zeroed::<RECT>();
        GetWindowTextLengthW(hwnd) == 0
            && GetWindowRect(hwnd, &mut outer) != 0
            && GetClientRect(hwnd, &mut inner) != 0
            && (GetWindowLongW(hwnd, GWL_STYLE) as u32 & FRAME_STYLE) == 0
            && (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & FRAME_EX_STYLE) == 0
            && outer.right - outer.left == inner.right - inner.left
            && outer.bottom - outer.top == inner.bottom - inner.top
    }
}

pub fn preserve_desktop_focus(
    window: &slint::Window,
    show: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let previous = unsafe { GetForegroundWindow() };
    let result = show();
    if let Ok(card) = hwnd(window) {
        unsafe {
            if GetForegroundWindow() == card && previous != card && IsWindowVisible(previous) != 0 {
                SetForegroundWindow(previous);
            }
        }
    }
    result
}

pub fn activate(window: &slint::Window) {
    if let Ok(hwnd) = hwnd(window) {
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(test)]
pub fn has_round_corners(window: &slint::Window) -> bool {
    if uses_alpha_edges(window) {
        return true;
    }
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, GetWindowRgn, PtInRegion};
    let Ok(window) = hwnd(window) else {
        return false;
    };
    unsafe {
        let mut bounds = RECT::default();
        if GetWindowRect(window, &mut bounds) == 0 {
            return false;
        }
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_null() {
            return false;
        }
        let rounded = GetWindowRgn(window, region) > 1
            && PtInRegion(region, width / 2, 0) != 0
            && PtInRegion(region, width / 2, height - 1) != 0
            && [
                (0, 0),
                (width - 1, 0),
                (0, height - 1),
                (width - 1, height - 1),
            ]
            .into_iter()
            .all(|(x, y)| PtInRegion(region, x, y) == 0);
        DeleteObject(region);
        rounded
    }
}

#[cfg(test)]
#[test]
fn rounded_pixels_match_reference() {
    use std::{hint::black_box, time::Instant};
    for (width, height, dpi) in [
        (1, 1, 96),
        (17, 13, 144),
        (224, 68, 96),
        (258, 348, 96),
        (323, 435, 120),
        (387, 522, 144),
        (608, 792, 192),
    ] {
        let radius = corner_diameter(dpi).min(width).min(height) as f32 / 2.;
        let pixels: Vec<_> = (0..width * height)
            .map(|i| slint::Rgba8Pixel {
                r: i as u8,
                g: (i / 7) as u8,
                b: (i / 11) as u8,
                a: (i * 37) as u8,
            })
            .collect();
        let reference = |pixels: &[slint::Rgba8Pixel], output: &mut [[u8; 4]]| {
            for (index, (dst, src)) in output.iter_mut().zip(pixels).enumerate() {
                let index = index as i32;
                let coverage = corner_alpha(index % width, index / width, width, height, radius);
                let alpha = (u16::from(coverage) * u16::from(src.a) / 255) as u8;
                let premultiply = |n: u8| (u16::from(n) * u16::from(alpha) / 255) as u8;
                *dst = [
                    premultiply(src.b),
                    premultiply(src.g),
                    premultiply(src.r),
                    alpha,
                ];
            }
        };
        let mut expected = vec![[0; 4]; pixels.len()];
        let mut actual = expected.clone();
        reference(&pixels, &mut expected);
        rounded_bgra(&pixels, &mut actual, width, height, radius);
        assert!(expected == actual, "{width}x{height} at {dpi} dpi");
        if width >= 258 && std::env::var_os("DAYWARD_BENCH_PIXELS").is_some() {
            type Draw<'a> = dyn Fn(&[slint::Rgba8Pixel], &mut [[u8; 4]]) + 'a;
            let measure = |draw: &Draw<'_>, buf: &mut [[u8; 4]]| {
                let start = Instant::now();
                for _ in 0..150 {
                    draw(black_box(&pixels), black_box(buf));
                }
                start.elapsed() / 150
            };
            let old = measure(&reference, &mut expected);
            let new = measure(
                &|src, dst| rounded_bgra(src, dst, width, height, radius),
                &mut actual,
            );
            eprintln!("BGRA {width}x{height}: {old:?} -> {new:?}");
        }
    }
}

#[cfg(test)]
#[test]
fn corner_scales_with_dpi() {
    assert_eq!(corner_diameter(96), 36);
    assert_eq!(corner_diameter(144), 54);
    assert_eq!(corner_diameter(192), 72);
    assert_eq!(corner_alpha(0, 0, 258, 120, 18.), 0);
    assert_eq!(corner_alpha(30, 0, 258, 120, 18.), 255);
    assert!((0..18).any(|x| (1..255).contains(&corner_alpha(x, 0, 258, 120, 18.))));
}

#[cfg(test)]
pub fn has_window_icon(window: &slint::Window) -> bool {
    hwnd(window).is_ok_and(|hwnd| unsafe {
        SendMessageW(hwnd, WM_GETICON, ICON_SMALL as WPARAM, 0) != 0
            || SendMessageW(hwnd, WM_GETICON, ICON_BIG as WPARAM, 0) != 0
    })
}

pub struct WallpaperArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub monitor_width: i32,
    pub monitor_height: i32,
}

pub fn wallpaper_area(window: &slint::Window) -> Option<WallpaperArea> {
    let window = hwnd(window).ok()?;
    unsafe {
        let display = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..std::mem::zeroed()
        };
        let mut card = RECT::default();
        if GetMonitorInfoW(display, &mut monitor) == 0 || GetWindowRect(window, &mut card) == 0 {
            return None;
        }
        Some(WallpaperArea {
            x: card.left - monitor.rcMonitor.left,
            y: card.top - monitor.rcMonitor.top,
            width: card.right - card.left,
            height: card.bottom - card.top,
            monitor_width: monitor.rcMonitor.right - monitor.rcMonitor.left,
            monitor_height: monitor.rcMonitor.bottom - monitor.rcMonitor.top,
        })
    }
}

pub fn choose_wallpaper(window: &slint::Window) -> std::io::Result<Option<String>> {
    choose_file(
        window,
        "选择动态壁纸的截图",
        "图片文件 (*.png; *.jpg; *.jpeg; *.bmp; *.webp)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp\0",
        None,
    )
    .map(|path| path.map(|p| p.to_string_lossy().into_owned()))
}

pub fn choose_file(
    window: &slint::Window,
    caption: &str,
    types: &str,
    save_as: Option<&str>,
) -> std::io::Result<Option<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut path = [0u16; 32768];
    let filter = wide(types);
    let title = wide(caption);
    let mut flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT;
    let extension = wide("json");
    if let Some(suggested) = save_as {
        let name = wide(suggested);
        path[..name.len()].copy_from_slice(&name);
        flags |= OFN_NOTESTFILECREATE;
    } else {
        flags |= OFN_FILEMUSTEXIST;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd(window).unwrap_or(nil()),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrTitle: title.as_ptr(),
        lpstrDefExt: if save_as.is_some() {
            extension.as_ptr()
        } else {
            std::ptr::null()
        },
        Flags: flags,
        ..Default::default()
    };
    unsafe {
        let result = if save_as.is_some() {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        };
        if result == 0 {
            return match CommDlgExtendedError() {
                0 => Ok(None),
                error => Err(std::io::Error::other(format!("文件对话框错误 {error}"))),
            };
        }
    }
    let length = path
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(path.len());
    Ok(Some(std::ffi::OsString::from_wide(&path[..length]).into()))
}
