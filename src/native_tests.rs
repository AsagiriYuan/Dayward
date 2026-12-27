use super::*;
mod motion;
mod occlusion;
mod studio;
use slint::Model;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, RegisterClassW, UnregisterClassW, WNDCLASSW, WNDPROC,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    },
};

// Report environmental failures after returning from the native event loop.
// A panic inside the callback can strand a test window and its temporary profile.
static PROBE_ERROR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(super) fn abort_probe(reason: String) {
    let _ = PROBE_ERROR.set(reason);
    let _ = slint::quit_event_loop();
}

// Both graphics tests own a hidden, non-activating window and its registered class.
pub(crate) struct TestWindow(pub HWND, Vec<u16>);

impl TestWindow {
    pub fn new(name: &str, paint: WNDPROC, area: RECT) -> Self {
        let class = desktop::wide(name);
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let definition = WNDCLASSW {
                lpfnWndProc: paint,
                lpszClassName: class.as_ptr(),
                hInstance: module,
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&definition), 0);
            let window = Self(
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    class.as_ptr(),
                    WS_POPUP,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    module,
                    std::ptr::null(),
                ),
                class,
            );
            assert!(!window.0.is_null());
            window
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                DestroyWindow(self.0);
            }
            UnregisterClassW(self.1.as_ptr(), GetModuleHandleW(std::ptr::null()));
        }
    }
}

fn source(ui: &Board, name: &str) -> i32 {
    ui.get_all_rows()
        .iter()
        .find(|item| item.label == name)
        .unwrap()
        .source
}

fn deck_origin(card: &Card) -> (i32, i32) {
    let mut rect = RECT::default();
    let hwnd = desktop::hwnd(card.window()).unwrap();
    assert_ne!(
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect) },
        0
    );
    (rect.left, rect.top)
}

// Exercise Slint pointer dispatch and the actual desktop HWND without moving the user's mouse.
fn pointer(card: &Card, (x, y): (i32, i32), pressed: bool) {
    use slint::platform::{PointerEventButton, WindowEvent};
    placement::TEST_CURSOR.set(Some(windows_sys::Win32::Foundation::POINT {
        x: x + 30,
        y: y + 30,
    }));
    let button = PointerEventButton::Left;
    let position = slint::LogicalPosition::new(30., 30.);
    card.window().dispatch_event(if pressed {
        WindowEvent::PointerPressed { position, button }
    } else {
        WindowEvent::PointerReleased { position, button }
    });
    if !pressed {
        placement::TEST_CURSOR.set(None);
    }
}

const CUSTOM_ORIGIN: (i32, i32) = (166, 153);

pub(super) fn schedule(
    ui: &Board,
    cards: &Rc<deck::Cards>,
    test_tray: Rc<tray::Tray>,
    data: &Store,
    launch: login::Launch,
) {
    if std::env::var_os("DAYWARD_STUDIO_TEST").is_some() {
        studio::start(ui, cards.current());
        return;
    }
    // Preserve the baseline editor and calendar viewport for coordinate-driven tests.
    ui.set_expanded_rail(true);
    ui.window().set_size(slint::LogicalSize::new(780., 570.));
    if let Some(dir) = std::env::var_os("DAYWARD_MOTION_CAPTURE") {
        motion::start(ui, std::path::PathBuf::from(dir));
        return;
    }
    if launch == login::Launch::Quiet {
        if occlusion::passive_requested() {
            occlusion::start_passive(ui, cards.clone(), test_tray);
            return;
        }
        verify_quiet(ui, cards.clone(), test_tray, data);
        return;
    }
    let card = cards.current();
    let w = ui.as_weak();
    let c = card.as_weak();
    let restart = data.members.iter().any(|member| member.pinned);
    let expected_enabled = data.desktop_enabled;
    let saved_appearance = data.appearance;
    if restart {
        let board = ui.as_weak();
        let deck = card.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(130), move || {
            let u = board.unwrap();
            if !expected_enabled && std::env::var_os("DAYWARD_WIDE_PREVIEW").is_none() {
                u.window().set_size(slint::PhysicalSize::new(530, 455));
            }
            u.set_appearance(if expected_enabled { 0 } else { 1 });
            apply_appearance(&u, &deck.unwrap());
        });
    }
    let verify_acrylic = !restart && std::env::var_os("DAYWARD_RUN_ACRYLIC_TEST").is_some();
    if !restart && std::env::var_os("DAYWARD_RUN_FIRST_PAGE").is_some() {
        preview_first_page(ui);
        return;
    }
    if !restart {
        // The journal starts on opaque paper. Keep the sampling area clear
        // of the editor drawer until both Acrylic frames have been checked.
        if verify_acrylic {
            ui.set_board_material(1);
        }
        let board = ui.as_weak();
        let delay = if verify_acrylic { 1020 } else { 130 };
        slint::Timer::single_shot(std::time::Duration::from_millis(delay), move || {
            let ui = board.unwrap();
            ui.invoke_create();
            ui.set_member_name("金额焦点测试".into());
            ui.set_paid_amount("12.345".into());
            ui.set_open_date(2);
            ui.window().take_snapshot().unwrap();
            ui.invoke_commit();
            assert_eq!(ui.get_open_date(), 0);
            ui.window().take_snapshot().unwrap();
        });
    }
    let test_delay = if verify_acrylic { 1450 } else { 500 };
    slint::Timer::single_shot(std::time::Duration::from_millis(test_delay), move || {
        let u = w.unwrap();
        assert!(desktop::has_window_icon(u.window()));
        if !restart {
            use slint::platform::WindowEvent;
            assert!(!u.get_payment_focus());
            u.window()
                .dispatch_event(WindowEvent::KeyPressed { text: "8".into() });
            u.window()
                .dispatch_event(WindowEvent::KeyReleased { text: "8".into() });
            assert!(u.get_paid_amount().contains('8') && u.get_payment_error().is_empty());
            u.set_editing(false);
            u.set_settings_view(true);
            u.set_dynamic_colors(true);
            u.set_desktop_material(2);
            u.set_board_material(2);
            let fixture = store::path().unwrap().with_file_name("wallpaper-test.png");
            std::fs::create_dir_all(fixture.parent().unwrap()).unwrap();
            image::RgbImage::from_pixel(360, 240, image::Rgb([160, 92, 143]))
                .save(&fixture)
                .unwrap();
            u.set_wallpaper_source(fixture.to_string_lossy().into_owned().into());
            u.invoke_appearance_changed();
            let saved = store::load().unwrap();
            assert!(saved.dynamic_colors);
            assert!(saved.frosted_desktop);
            assert!(saved.frosted_board);
            assert!(!saved.prefer_acrylic_board);
            assert!(!u.get_board_acrylic_active());
            assert!(saved.wallpaper_source.ends_with("wallpaper-test.png"));
            assert!(u.global::<Theme>().get_dynamic());
            u.set_settings_view(false);
        } else {
            assert!(u.get_dynamic_colors());
            assert!(u.get_frosted_desktop());
            assert!(u.get_wallpaper_source().ends_with("wallpaper-test.png"));
            assert_eq!(u.get_board_frost_image().size().width, 620);
        }
        if restart {
            let card = c.unwrap();
            assert_eq!(u.get_desktop_count(), 1);
            assert_eq!(u.get_desktop_visible(), expected_enabled);
            assert_eq!(card.window().is_visible(), expected_enabled);
            if expected_enabled {
                assert!(desktop::has_round_corners(card.window()));
                assert!(u.get_desktop_locked());
                assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
                let original_frost = card.get_frost_image();
                let original_active = card.get_frost_active();
                let sample = image::RgbImage::from_pixel(258, 348, image::Rgb([212, 86, 37]));
                card.set_frost_active(false);
                let plain = card.window().take_snapshot().unwrap();
                card.set_frost_image(appearance::slint_bitmap(&sample));
                card.set_frost_active(true);
                let frosted = card.window().take_snapshot().unwrap();
                let pixel = (32 * plain.width() + 10) as usize;
                assert_ne!(plain.as_slice()[pixel], frosted.as_slice()[pixel]);
                card.set_frost_image(original_frost);
                card.set_frost_active(original_active);
            }
            verify_page_materials(&u, &card);
            u.set_appearance(saved_appearance);
            apply_appearance(&u, &card);
            assert_eq!(test_tray.is_visible(), expected_enabled);
            if expected_enabled && std::env::var_os("DAYWARD_RUN_OCCLUSION_TEST").is_some() {
                occlusion::start(u, card, test_tray);
                return;
            }
            if expected_enabled && std::env::var_os("DAYWARD_RUN_DECK_ACRYLIC_TEST").is_some() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    GWL_EXSTYLE, GetWindowLongW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                };
                let hwnd = desktop::hwnd(card.window()).unwrap();
                u.set_desktop_material(1);
                u.invoke_appearance_changed();
                assert!(card.get_acrylic_active());
                assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
                assert!(store::load().unwrap().prefer_acrylic_desktop);
                // Keep the stripe sampler away from other windows at the custom location.
                u.invoke_lock_desktop(false);
                u.invoke_reset_position();
                let anchor = deck_origin(&card);
                // Reserve the top-right slot for an already running Dayward.
                let moved = (
                    (anchor.0 - card.window().size().width as i32 - 64).max(48),
                    anchor.1 + 6,
                );
                pointer(&card, anchor, true);
                pointer(&card, moved, false);
                assert_eq!(deck_origin(&card), moved);
                let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
                assert_eq!(ex & (WS_EX_NOACTIVATE | WS_EX_LAYERED), WS_EX_NOACTIVATE);
                let board = u.clone_strong();
                let deck = card.clone_strong();
                let probe = card.clone_strong();
                let check_material = move || {
                    acrylic::verify_composited_card(&probe, move || {
                        u.set_desktop_material(0);
                        u.invoke_appearance_changed();
                        assert_eq!(deck_origin(&card), moved);
                        assert!(!card.get_acrylic_active());
                        assert_eq!(desktop_material(&store::load().unwrap()), 0);
                        u.set_desktop_material(2);
                        u.invoke_appearance_changed();
                        assert_eq!(deck_origin(&card), moved);
                        assert_eq!(desktop_material(&store::load().unwrap()), 2);
                        slint::Timer::single_shot(
                            std::time::Duration::from_millis(160),
                            move || {
                                assert!(desktop::has_round_corners(card.window()));
                                assert!(card.get_frost_active());
                                u.invoke_desktop();
                                assert!(!store::load().unwrap().desktop_enabled);
                                slint::quit_event_loop().unwrap();
                            },
                        );
                    });
                };
                if std::env::var_os("DAYWARD_RUN_SHOW_DESKTOP_TEST").is_some() {
                    acrylic::verify_show_desktop(&board, &deck, check_material);
                } else {
                    // Finish the pending backend style/position updates before bringing
                    // the test pattern and card to the sampling plane.
                    slint::Timer::single_shot(
                        std::time::Duration::from_millis(260),
                        check_material,
                    );
                }
                return;
            }
            if expected_enabled && std::env::var_os("DAYWARD_RUN_WALLPAPER_FALLBACK_TEST").is_some()
            {
                // Run only with no supported Wallpaper Engine renderer on this desktop.
                u.set_live_wallpaper(true);
                u.invoke_appearance_changed();
                u.invoke_edit(0);
                slint::Timer::single_shot(std::time::Duration::from_millis(550), move || {
                    assert!(
                        u.get_live_wallpaper_status()
                            .contains("等待 Wallpaper Engine")
                    );
                    assert_eq!(u.get_board_live_view().width, 0.);
                    assert_eq!(u.get_board_frost_image().size().width, 620);
                    assert!(!card.get_live_frost_active());
                    assert!(card.get_frost_active());
                    u.set_live_wallpaper(false);
                    u.invoke_appearance_changed();
                    u.invoke_desktop();
                    slint::quit_event_loop().unwrap();
                });
                return;
            }
            if expected_enabled && std::env::var_os("DAYWARD_RUN_WALLPAPER_ENGINE_TEST").is_some() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetWindowLongW, WS_EX_NOACTIVATE,
                };
                let hwnd = desktop::hwnd(card.window()).unwrap();
                u.global::<Deck>().set_size_index(2);
                u.global::<Deck>().set_compact(true);
                u.invoke_save_style(false);
                u.set_live_wallpaper(true);
                u.invoke_appearance_changed();
                u.invoke_edit(0);
                assert!(u.get_editing());
                assert!(store::load().unwrap().live_wallpaper);
                slint::Timer::single_shot(std::time::Duration::from_millis(2500), move || {
                    if u.get_board_live_view().width <= 0. {
                        abort_probe(u.get_live_wallpaper_status().to_string());
                        return;
                    }
                    assert!(u.get_editing());
                    assert!(u.get_board_live_image().size().width >= 192);
                    u.set_editing(false);
                    assert!(card.get_live_frost_active());
                    let live = card.get_live_frost_image().size();
                    assert_eq!(live.width, 86);
                    assert!(live.height.abs_diff(23) <= 1, "304 x 82 crop: {live:?}");
                    assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
                    u.invoke_lock_desktop(false);
                    pointer(&card, CUSTOM_ORIGIN, true);
                    pointer(&card, (288, 180), false);
                    assert_eq!(deck_origin(&card), (288, 180));
                    assert_eq!(unsafe { GetAncestor(hwnd, GA_ROOT) }, hwnd);
                    assert_ne!(
                        unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE,
                        0
                    );
                    let run_drag = std::env::var_os("DAYWARD_RUN_WALLPAPER_DRAG_TEST").is_some();
                    let ui = u.clone_strong();
                    let finish = move || {
                        let first_pixels = u.get_board_live_image().to_rgb8().unwrap();
                        let live_board = u.window().take_snapshot().unwrap();
                        u.invoke_desktop();
                        assert!(!store::load().unwrap().desktop_enabled);
                        slint::Timer::single_shot(
                            std::time::Duration::from_millis(600),
                            move || {
                                assert!(u.get_board_live_view().width > 0.);
                                assert!(!card.get_live_frost_active());
                                assert!(u.get_live_wallpaper_status().contains("主界面实时模糊"));
                                let next_pixels = u.get_board_live_image().to_rgb8().unwrap();
                                eprintln!(
                                    "Wallpaper Engine board pixels changed: {}",
                                    first_pixels.as_slice() != next_pixels.as_slice()
                                );
                                u.set_live_wallpaper(false);
                                u.invoke_appearance_changed();
                                u.invoke_reset_style();
                                assert!(!store::load().unwrap().live_wallpaper);
                                assert_eq!(u.get_board_live_view().width, 0.);
                                assert_eq!(u.get_board_frost_image().size().width, 620);
                                let static_board = u.window().take_snapshot().unwrap();
                                let y = live_board.height() - 36;
                                let gutter = (u.get_rail_width() * u.window().scale_factor())
                                    .round() as u32
                                    + 6;
                                let corner = (y * live_board.width() + gutter) as usize;
                                assert_ne!(
                                    live_board.as_slice()[corner],
                                    static_board.as_slice()[corner]
                                );
                                slint::quit_event_loop().unwrap();
                            },
                        );
                    };
                    if run_drag {
                        live_wallpaper::verify_native_drag(&ui, finish);
                    } else {
                        finish();
                    }
                });
                return;
            }
            if expected_enabled {
                verify_style_resize(u, card);
                return;
            }
            if store::load().unwrap().card_style.compact {
                let deck = u.global::<Deck>();
                assert_eq!(deck.get_size_index(), 0);
                assert!(deck.get_compact());
                assert_eq!(deck.get_transparency(), 25.);
                u.invoke_reset_style();
                assert_eq!(deck.get_size_index(), 1);
                assert!(!deck.get_compact());
                assert_eq!(deck.get_transparency(), 14.);
                assert_eq!(
                    store::load().unwrap().card_style,
                    store::CardStyle::default()
                );
            }
            verify_tray_reminders(u, test_tray);
            return;
        }
        u.invoke_create();
        u.set_member_name("桌面测试".into());
        u.set_start(parts(today()));
        u.set_has_start(true);
        u.set_end(parts(today() + chrono::Days::new(31)));
        u.set_pinned(true);
        u.invoke_commit();
        assert_eq!(store::load().unwrap().members.len(), 1);
        for mode in [1, 0, 2, 3] {
            u.set_appearance(mode);
            u.invoke_appearance_changed();
            assert_eq!(store::load().unwrap().appearance, mode);
        }
        assert!(u.get_rows().row_data(0).unwrap().fraction >= 0.);
        assert_eq!(
            u.get_rows().row_data(0).unwrap().progress_note,
            "周期剩余 100%"
        );
        assert_eq!(u.invoke_month_length(2028, 2), 29);
        assert_eq!(u.invoke_month_length(2027, 2), 28);
        u.invoke_edit(0);
        u.set_start(parts(today() + chrono::Days::new(1)));
        u.invoke_commit();
        let upcoming = u.get_rows().row_data(0).unwrap();
        assert_eq!(upcoming.remaining, "尚未开通");
        assert_eq!(upcoming.fraction, -1.0);
        u.invoke_desktop();
        eprintln!("desktop probe: {}", u.get_message());
        if c.unwrap().window().is_visible() {
            c.unwrap().invoke_manage();
        }
        u.invoke_edit(0);
        u.set_member_name("更新".into());
        u.invoke_commit();
        assert_eq!(store::load().unwrap().members[0].name, "更新");
        u.invoke_edit(0);
        u.invoke_erase();
        assert!(store::load().unwrap().members.is_empty());
        verify_import(&u);
        verify_renewal(&u, &c.unwrap());
        u.invoke_create();
        u.set_member_name("闰年周期".into());
        u.set_start(DateParts {
            year: 2028,
            month: 1,
            day: 31,
        });
        u.set_date_mode(1);
        u.set_period_unit(1);
        u.set_period_amount("0".into());
        u.invoke_commit();
        assert!(u.get_editing());
        u.set_period_amount("1".into());
        assert_eq!(
            u.invoke_period_preview(u.get_start(), "1".into(), 1),
            "2028-02-29"
        );
        u.invoke_commit();
        let saved = store::load().unwrap();
        assert_eq!(saved.members[0].end.to_string(), "2028-02-29");
        assert_eq!(saved.members[0].period.unwrap().amount, 1);
        u.invoke_create();
        u.set_member_name("早期记录".into());
        u.set_end(DateParts {
            year: 2000,
            month: 1,
            day: 1,
        });
        u.invoke_commit();
        u.set_filter(2);
        u.invoke_filter_changed();
        let expired = u.get_rows().row_data(0).unwrap();
        assert_eq!(u.get_rows().row_count(), 1);
        assert_eq!(expired.label, "早期记录");
        u.invoke_edit(expired.source);
        assert_eq!(u.get_member_name(), "早期记录");
        assert_eq!(u.get_date_mode(), 0);
        assert_eq!(u.get_open_date(), 0);
        assert!(!u.get_more_options());
        assert_eq!(u.get_end().year, 2000);
        u.set_filter(0);
        u.invoke_filter_changed();
        assert_eq!(u.get_expired_count(), 1);
        assert_eq!(u.get_rows().row_count(), 2);
        assert_eq!(
            u.get_rows().row_data(1).unwrap().member_key,
            expired.member_key
        );
        let period_row = u.get_rows().iter().find(|r| r.label == "闰年周期").unwrap();
        u.invoke_edit(period_row.source);
        assert_eq!(u.get_date_mode(), 1);
        assert_eq!(u.get_period_amount(), "1");
        u.set_date_mode(0);
        u.set_start(parts(today()));
        u.set_has_start(false);
        u.invoke_commit();
        let row = u.get_rows().iter().find(|r| r.label == "闰年周期").unwrap();
        assert_eq!(row.fraction, -1.0);
        assert_eq!(row.progress_note, "补填开通日后显示进度");
        for name in ["桌面卡 A", "桌面卡 B", "桌面卡 C", "桌面卡 D"] {
            u.invoke_create();
            u.set_member_name(name.into());
            u.set_end(parts(today() + chrono::Days::new(31)));
            u.invoke_commit();
        }
        for name in ["桌面卡 A", "桌面卡 B", "桌面卡 C", "桌面卡 D"] {
            u.invoke_desktop_select(source(&u, name), true);
        }
        let card = c.unwrap();
        assert_eq!(u.get_desktop_count(), 3);
        assert_eq!(card.get_items().row_count(), 3);
        let items = card.get_items();
        let all_rows = u.get_all_rows();
        for filter in [1, 2, 0] {
            u.set_filter(filter);
            u.invoke_filter_changed();
            assert!(u.get_all_rows() == all_rows);
            assert!(card.get_items() == items);
            assert!(u.get_rows().iter().all(|row| match filter {
                1 => row.soon,
                2 => row.expired,
                _ => true,
            }));
        }
        assert_eq!(
            store::load()
                .unwrap()
                .members
                .iter()
                .filter(|m| m.pinned)
                .count(),
            3
        );
        assert!(
            !u.get_all_rows()
                .row_data(source(&u, "桌面卡 D") as usize)
                .unwrap()
                .pinned
        );
        u.invoke_desktop();
        assert!(u.get_desktop_visible(), "{}", u.get_message());
        assert!(desktop::has_no_frame(card.window()));
        assert!(desktop::has_round_corners(card.window()));
        u.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        assert!(!u.window().is_visible());
        assert!(card.window().is_visible());
        let original = deck_origin(&card);
        pointer(&card, original, true);
        placement::TEST_CURSOR.set(Some(windows_sys::Win32::Foundation::POINT {
            x: 240,
            y: 240,
        }));
        slint::Timer::single_shot(std::time::Duration::from_millis(85), move || {
            capture_deck(&card);
            assert!(card.get_dragging());
            assert_eq!(deck_origin(&card), (210, 210));
            assert!(store::load().unwrap().desktop_position.is_none());
            pointer(&card, CUSTOM_ORIGIN, false);
            assert!(!card.get_dragging());
            assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
            assert!(!u.window().is_visible());
            u.invoke_lock_desktop(true);
            pointer(&card, CUSTOM_ORIGIN, true);
            pointer(&card, original, false);
            assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
            assert!(!u.window().is_visible());
            pointer(&card, CUSTOM_ORIGIN, true);
            pointer(&card, (CUSTOM_ORIGIN.0 + 1, CUSTOM_ORIGIN.1), false);
            assert!(u.window().is_visible());
            assert!(card.window().is_visible());
            u.invoke_desktop();
            assert!(!card.window().is_visible());
            u.invoke_desktop();
            assert!(u.get_desktop_visible(), "{}", u.get_message());
            assert!(desktop::has_no_frame(card.window()));
            assert!(desktop::has_round_corners(card.window()));
            slint::Timer::single_shot(std::time::Duration::from_millis(220), move || {
                assert_eq!(deck_origin(&card), CUSTOM_ORIGIN);
                assert!(desktop::has_no_frame(card.window()));
                assert!(desktop::has_round_corners(card.window()));
                assert!(
                    desktop::uses_alpha_edges(card.window()),
                    "desktop layer should support antialiasing"
                );
                assert_eq!(u.get_board_frost_image().size().width, 620);
                for name in ["桌面卡 A", "桌面卡 B", "桌面卡 C"] {
                    u.invoke_desktop_select(source(&u, name), false);
                }
                assert!(!u.get_desktop_visible());
                assert!(!card.window().is_visible());
                assert!(!store::load().unwrap().desktop_enabled);
                u.invoke_desktop_select(source(&u, "桌面卡 A"), true);
                u.invoke_desktop();
                u.window()
                    .dispatch_event(slint::platform::WindowEvent::CloseRequested);
                slint::Timer::single_shot(std::time::Duration::from_millis(160), move || {
                    assert!(test_tray.is_visible());
                    assert!(!u.window().is_visible());
                    u.set_appearance(3);
                    u.set_scheme(2);
                    test_tray.invoke(tray::Action::ClockChanged);
                    test_tray.invoke(tray::Action::Open);
                    slint::Timer::single_shot(std::time::Duration::from_millis(100), move || {
                        assert!(u.window().is_visible());
                        assert!(u.get_scheme() == 0 || u.get_scheme() == 1);
                        u.set_scheme(2);
                        test_tray.remove_icon_for_test();
                        test_tray.simulate_resume();
                        slint::Timer::single_shot(
                            std::time::Duration::from_millis(120),
                            move || {
                                assert!(
                                    test_tray.is_visible(),
                                    "desktop-only tray missing after resume"
                                );
                                test_tray.invoke(tray::Action::Hide);
                                slint::Timer::single_shot(
                                    std::time::Duration::from_millis(100),
                                    move || {
                                        assert!(!card.window().is_visible());
                                        assert!(!test_tray.is_visible());
                                        assert_eq!(u.get_desktop_count(), 1);
                                        u.invoke_desktop();
                                        u.window().dispatch_event(
                                            slint::platform::WindowEvent::CloseRequested,
                                        );
                                        slint::Timer::single_shot(
                                            std::time::Duration::from_millis(100),
                                            move || {
                                                assert!(test_tray.is_visible());
                                                test_tray.invoke(tray::Action::Exit);
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    });
                });
            });
        });
    });
}

fn preview_backup(ui: &Board) {
    let path = store::path().unwrap().with_file_name("循日备份.json");
    std::fs::write(
        &path,
        r#"{"version":1,"appearance":1,"members":[
        {"id":1,"name":"夸克网盘","end":"2027-01-22","pinned":true},
        {"id":2,"name":"哔哩哔哩大会员","end":"2027-02-15","pinned":false},
        {"id":3,"name":"ChatGPT Plus","end":"2027-03-20","pinned":true}
    ]}"#,
    )
    .unwrap();
    backup::TEST_FILE.set(Some(path));
    ui.invoke_backup_file(false);
    assert!(ui.get_importing(), "{}", ui.get_message());
}

// Only the test process's owned modal dialog receives messages. No global input.
fn pick_backup(ui: &Board, path: &std::path::Path, save: bool) {
    if std::env::var_os("DAYWARD_RUN_FILE_DIALOG_TEST").is_none() {
        backup::TEST_FILE.set(Some(path.to_owned()));
        ui.invoke_backup_file(save);
        return;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn find_name(hwnd: HWND, out: isize) -> i32 {
        unsafe {
            let mut class = [0u16; 16];
            // The Windows 11 Save and Open dialogs expose different filename edits.
            if matches!(GetDlgCtrlID(hwnd), 1001 | 1148)
                && GetClassNameW(hwnd, class.as_mut_ptr(), 16) == 4
                && class[..5] == desktop::wide("Edit")
                && IsWindowVisible(hwnd) != 0
            {
                *(out as *mut HWND) = hwnd;
                return 0;
            }
        }
        1
    }
    let owner = desktop::hwnd(ui.window()).unwrap() as usize;
    let name = desktop::wide(path.to_str().unwrap());
    let title = desktop::wide(if save {
        "导出循日备份"
    } else {
        "选择循日备份"
    });
    let worker = std::thread::spawn(move || unsafe {
        let mut submitted = false;
        for attempt in 0..120 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let dlg = FindWindowW(desktop::wide("#32770").as_ptr(), title.as_ptr());
            let mut pid = 0;
            GetWindowThreadProcessId(dlg, &mut pid);
            if pid != std::process::id()
                || GetWindow(dlg, GW_OWNER) != owner as HWND
                || IsWindowVisible(dlg) == 0
            {
                if submitted {
                    return;
                }
                continue;
            }
            if attempt == 119 {
                PostMessageW(dlg, WM_COMMAND, IDCANCEL as usize, 0);
                break;
            }
            if submitted {
                continue;
            }
            let mut input: HWND = std::ptr::null_mut();
            EnumChildWindows(dlg, Some(find_name), (&raw mut input) as isize);
            if input.is_null() {
                continue;
            }
            if SendMessageW(input, WM_SETTEXT, 0, name.as_ptr() as isize) == 0 {
                continue;
            }
            let mut actual = vec![0u16; name.len() + 1];
            let len = SendMessageW(
                input,
                WM_GETTEXT,
                actual.len(),
                actual.as_mut_ptr() as isize,
            ) as usize;
            if actual[..=len] != name {
                continue;
            }
            PostMessageW(dlg, WM_COMMAND, IDOK as usize, 0);
            submitted = true;
        }
        panic!("Missing owned file picker");
    });
    ui.invoke_backup_file(save);
    worker.join().unwrap();
    eprintln!("Windows file dialog completed (export={save})");
}

fn verify_import(ui: &Board) {
    let main = store::path().unwrap();
    let original = std::fs::read(&main).unwrap();
    ui.set_settings_view(true);
    ui.set_backup_view(true);
    let empty = main.with_file_name("空白 备份.json");
    pick_backup(ui, &empty, true);
    assert!(empty.is_file(), "{}", ui.get_message());
    preview_backup(ui);
    ui.invoke_cancel_import();
    assert_eq!(std::fs::read(&main).unwrap(), original);
    preview_backup(ui);
    ui.invoke_apply_import();
    assert_eq!(ui.get_all_rows().row_count(), 3, "{}", ui.get_message());
    assert_eq!(ui.get_desktop_count(), 2);
    assert_eq!(store::load().unwrap().members.len(), 3);
    preview_backup(ui);
    assert_eq!(ui.get_add_count(), 0);
    ui.invoke_cancel_import();
    let amounts = main.with_file_name("消费.json");
    let mut paid = store::load().unwrap();
    paid.members[0].payments.update("19.90", None).unwrap();
    paid.protect_payments();
    std::fs::write(&amounts, serde_json::to_vec(&paid).unwrap()).unwrap();
    pick_backup(ui, &amounts, false);
    assert_eq!(ui.get_payment_count(), 1);
    ui.invoke_toggle_payment(0);
    assert_eq!(ui.get_payment_count(), 0);
    assert!(!ui.get_import_rows().row_data(0).unwrap().selected);
    ui.invoke_toggle_payment(0);
    ui.invoke_apply_import();
    assert_eq!(ui.get_spending_total(), "19.90");
    paid.members[0].payments.update("12", None).unwrap();
    std::fs::write(&amounts, serde_json::to_vec(&paid).unwrap()).unwrap();
    pick_backup(ui, &amounts, false);
    assert_eq!(ui.get_payment_count(), 0);
    assert!(ui.get_import_rows().row_data(0).unwrap().selectable);
    save_billing_shot(ui, "amount-conflict");
    let width = ui
        .window()
        .size()
        .to_logical(ui.window().scale_factor())
        .width;
    board_click(ui, width - 129., 172.);
    assert_eq!(ui.get_payment_count(), 1);
    assert!(ui.get_import_rows().row_data(0).unwrap().selected);
    ui.invoke_apply_import();
    assert_eq!(ui.get_spending_total(), "12.00");
    pick_backup(ui, &empty, false);
    assert!(ui.get_importing() && ui.get_import_rows().row_count() == 0);
    ui.set_replace_all(true);
    ui.set_restore_settings(true);
    ui.invoke_apply_import();
    assert_eq!(ui.get_desktop_count(), 0, "{}", ui.get_message());
    assert!(store::load().unwrap().members.is_empty());
    ui.set_settings_view(false);
    ui.set_backup_view(false);
}

fn preview_first_page(ui: &Board) {
    use std::time::Duration;
    let ui = ui.clone_strong();
    ui.set_scheme(0);
    ui.window().set_size(slint::LogicalSize::new(780., 570.));
    slint::Timer::single_shot(Duration::from_millis(750), move || {
        save_billing_shot(&ui, "first-page");
        ui.global::<Theme>().set_reduce_motion(true);
        board_click(&ui, 90., 128.);
        save_billing_shot(&ui, "empty-ledger");
        board_click(&ui, 488., 403.);
        if !ui.get_editing() {
            return abort_probe("Empty ledger add failed".into());
        }
        ui.set_editing(false);
        board_click(&ui, 90., 171.);
        save_billing_shot(&ui, "empty-desktop");
        board_click(&ui, 488., 407.);
        if !ui.get_editing() {
            return abort_probe("Empty desktop add failed".into());
        }
        ui.set_editing(false);
        board_click(&ui, 90., 84.);
        board_click(&ui, 488., 340.);
        if !ui.get_backup_view() || !ui.get_settings_view() {
            return abort_probe("Restore did not open backup settings".into());
        }
        ui.set_settings_view(false);
        ui.global::<Theme>().set_reduce_motion(true);
        ui.set_scheme(1);
        ui.window().set_size(slint::LogicalSize::new(490., 355.));
        slint::Timer::single_shot(Duration::from_millis(350), move || {
            save_billing_shot(&ui, "first-page-dark");
            ui.set_spending_open(true);
            save_billing_shot(&ui, "empty-ledger-dark");
            ui.set_spending_open(false);
            ui.set_desktop_view(true);
            save_billing_shot(&ui, "empty-desktop-dark");
            ui.set_desktop_view(false);
            ui.set_scheme(0);
            ui.window().set_size(slint::LogicalSize::new(780., 570.));
            slint::Timer::single_shot(Duration::from_millis(300), move || {
                board_click(&ui, 710., 30.);
                if !ui.get_editing() {
                    return abort_probe("Add action did not open editor".into());
                }
                ui.set_member_name("阅读季卡".into());
                board_click(&ui, 560., 154.);
                for (x, unit) in [(466., 0), (585., 2), (526., 1)] {
                    board_click(&ui, x, 414.);
                    if ui.get_date_mode() != 1 || ui.get_period_unit() != unit {
                        return abort_probe(format!("Period selector did not select {unit}"));
                    }
                }
                ui.set_period_amount("3".into());
                save_billing_shot(&ui, "first-period");
                ui.global::<Theme>().set_reduce_motion(false);
                board_click(&ui, 570., 528.);
                if ui.get_editing() || ui.get_all_rows().row_count() != 1 {
                    return abort_probe(format!("Save failed: {}", ui.get_message()));
                }
                slint::Timer::single_shot(Duration::from_millis(500), move || {
                    save_billing_shot(&ui, "first-saved");
                    ui.set_picked_date("2025-01-01".into());
                    ui.invoke_filter_changed();
                    if ui.get_rows().row_count() != 0 {
                        return abort_probe("Unmatched date should have no results".into());
                    }
                    board_click(&ui, 482., 116.);
                    if !ui.get_picked_date().is_empty() || ui.get_rows().row_count() != 1 {
                        return abort_probe("Clear date filter did not restore the member".into());
                    }
                    slint::quit_event_loop().unwrap();
                });
            });
        });
    });
}

fn save_billing_shot(ui: &Board, name: &str) {
    if let Some(dir) = std::env::var_os("DAYWARD_FORM_PREVIEW_DIR") {
        let shot = ui.window().take_snapshot().unwrap();
        image::save_buffer(
            std::path::Path::new(&dir).join(format!("{name}.png")),
            shot.as_bytes(),
            shot.width(),
            shot.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

fn verify_renewal(ui: &Board, card: &Card) {
    let now = today();
    ui.invoke_create();
    ui.set_member_name("ChatGPT Plus".into());
    ui.set_pinned(true);
    ui.set_end(parts(now - chrono::Days::new(12)));
    assert!(ui.get_paid_amount().is_empty());
    ui.set_paid_amount("12.345".into());
    ui.set_open_date(2);
    ui.invoke_commit();
    assert!(ui.get_editing() && ui.get_payment_error().contains("实付金额"));
    assert_eq!(ui.get_open_date(), 0);
    assert!(ui.get_message().is_empty() && ui.get_payment_focus());
    save_billing_shot(ui, "amount-error");
    assert!(store::load().unwrap().members.is_empty());
    ui.set_paid_amount("12.50".into());
    ui.invoke_commit();
    assert_eq!(ui.get_spending_total(), "12.50");
    assert_eq!(store::load().unwrap().version, store::PAYMENT_VERSION);
    let before = store::load().unwrap().members.remove(0);
    assert!(before.icon.is_empty());
    assert_eq!(card.get_items().row_data(0).unwrap().badge.key, "openai");
    ui.invoke_edit(0);
    assert_eq!(ui.get_paid_amount(), "12.50");
    ui.set_paid_amount("19.90".into());
    ui.set_icon_key("star".into());
    ui.invoke_commit();
    ui.invoke_edit(0);
    assert_eq!(ui.get_icon_key(), "star");
    ui.set_member_name("夸克网盘".into());
    ui.invoke_commit();
    assert_eq!(card.get_items().row_data(0).unwrap().badge.key, "star");
    ui.invoke_edit(0);
    ui.set_icon_key("".into());
    ui.invoke_commit();
    assert_eq!(card.get_items().row_data(0).unwrap().badge.key, "quark");
    assert!(store::load().unwrap().members[0].icon.is_empty());
    assert_eq!(ui.get_spending_total(), "19.90");
    assert_eq!(ui.get_spending_count(), "1 笔");
    ui.invoke_edit(0);
    ui.invoke_begin_renewal();
    assert!(ui.get_renew_paid().is_empty());
    ui.set_renew_paid("-2".into());
    ui.invoke_commit();
    assert!(ui.get_renewing() && ui.get_payment_error().contains("实付金额"));
    assert_eq!(ui.get_spending_total(), "19.90");
    ui.set_renew_paid("9.99".into());
    assert!(ui.get_renewing());
    assert_eq!(date_from_parts(ui.get_renew_base()), Some(now));
    ui.set_renew_preset(3);
    ui.set_custom_unit(0);
    ui.set_custom_amount("0".into());
    ui.invoke_commit();
    assert!(ui.get_editing() && ui.get_renewing());
    assert_eq!(store::load().unwrap().members[0].end, before.end);
    ui.set_custom_amount("30".into());
    ui.set_renew_base(parts(now - chrono::Days::new(1)));
    ui.invoke_commit();
    assert!(ui.get_renewing() && ui.get_message().contains("重新确认"));
    assert_eq!(store::load().unwrap().members[0].end, before.end);
    let end = now + chrono::Days::new(30);
    assert_eq!(ui.get_renew_preview().as_str(), end.to_string());
    ui.invoke_commit();
    let saved = store::load().unwrap().members.remove(0);
    assert_eq!(saved.start, Some(now));
    assert_eq!(saved.payments.amount(), "29.89");
    board_click(ui, 77., 481.); // Expand the on-demand calendar.
    // Navigate to the actual due month, including a possible year boundary.
    for _ in 0..2 {
        if ui.get_calendar_cells().iter().any(|cell| cell.marked) {
            break;
        }
        board_click(ui, 169., 264.);
    }
    let index = ui
        .get_calendar_cells()
        .iter()
        .position(|cell| cell.marked)
        .unwrap();
    board_click(
        ui,
        26. + 24. * (index % 7) as f32,
        319. + 31. * (index / 7) as f32,
    );
    assert_eq!(ui.get_picked_date().as_str(), end.to_string());
    assert_eq!(ui.get_rows().row_count(), 1);
    board_click(ui, 56., 264.);
    assert_eq!(ui.get_month_offset(), 0);
    assert!(ui.get_picked_date().is_empty());
    board_click(ui, 84., 128.);
    assert!(ui.get_spending_open());
    board_click(ui, 342., 278.);
    assert_eq!(ui.get_bill_source(), 0);
    assert_eq!(ui.get_bill_item().label, "夸克网盘");
    assert_eq!(ui.get_bill_entries().row_count(), 2);
    assert_eq!(ui.get_bill_entries().row_data(0).unwrap().amount, "9.99");
    assert_eq!(ui.get_bill_entries().row_data(1).unwrap().amount, "19.90");
    save_billing_shot(ui, "journal-lines");
    board_click(ui, 90., 84.);
    assert!(!ui.get_spending_open());
    assert_eq!(ui.get_spending_total(), "29.89");
    assert_eq!(saved.end, end);
    assert_eq!(saved.id, before.id);
    assert!(saved.pinned);
    assert_eq!(ui.get_filter(), 0);
    assert_eq!(card.get_items().row_data(0).unwrap().percent, 100);
    ui.invoke_edit(0);
    ui.set_start(parts(now - chrono::Days::new(10)));
    ui.set_period_amount("40".into());
    ui.invoke_begin_renewal();
    assert_eq!(ui.get_paid_amount(), "9.99");
    assert!(ui.get_renew_paid().is_empty());
    ui.set_renew_preset(1);
    let next = end.checked_add_months(chrono::Months::new(3)).unwrap();
    assert_eq!(ui.get_renew_preview().as_str(), next.to_string());
    ui.invoke_commit();
    ui.invoke_commit();
    let saved = store::load().unwrap().members.remove(0);
    assert_eq!(saved.end, next);
    assert_eq!(saved.payments.amount(), "29.89");
    assert_eq!(ui.get_spending_count(), "2 笔");
    let row = card.get_items().row_data(0).unwrap();
    assert_eq!(row.date.as_str(), next.to_string());
    assert!(row.fraction > 0. && row.fraction < 1.);
    assert_eq!(row.fraction, ui.get_rows().row_data(0).unwrap().fraction);
    ui.invoke_edit(0);
    assert!(ui.get_paid_amount().is_empty());
    ui.invoke_erase();
    assert_eq!(ui.get_spending_rows().row_count(), 0);
    assert_eq!(ui.get_spending_total(), "0.00");
}

fn board_click(ui: &Board, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};

    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window().take_snapshot().unwrap();
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
}

fn verify_preset_picker(ui: &Board) {
    use slint::platform::{Key, WindowEvent};
    let snapshot = |name: &str| {
        let shot = ui.window().take_snapshot().unwrap();
        if let Some(dir) = std::env::var_os("DAYWARD_FORM_PREVIEW_DIR") {
            image::save_buffer(
                std::path::PathBuf::from(dir).join(name),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    };
    let press = |key: Key| {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    };
    ui.invoke_create();
    let presets = ui.get_platform_options();
    assert_eq!(presets.row_count(), 20);
    let end = ui.get_end();
    board_click(ui, 525., 414.);
    for c in ["1", "9", ".", "9"] {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: c.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: c.into() });
    }
    assert_eq!(ui.get_paid_amount(), "19.9");
    for i in 1..presets.row_count() {
        let option = presets.row_data(i).unwrap();
        ui.invoke_choose_preset(i as i32);
        assert_eq!(ui.get_member_name(), option.preset);
        assert_eq!(ui.get_active_preset(), i as i32);
        assert_eq!(ui.get_draft_icon().key, option.key);
    }
    ui.invoke_choose_preset(0);
    assert!(ui.get_member_name().is_empty() && ui.get_icon_key().is_empty());
    board_click(ui, 400., 106.);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: "A".into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: "A".into() });
    assert_eq!(ui.get_member_name(), "A");
    ui.set_member_name("".into());
    board_click(ui, 560., 152.);
    assert_eq!(ui.get_date_mode(), 1);
    board_click(ui, 442., 152.);
    assert_eq!(ui.get_date_mode(), 0);
    board_click(ui, 205., 106.);
    snapshot("preset-menu.png");
    press(Key::DownArrow);
    press(Key::Return);
    assert_eq!(ui.get_member_name(), "云端书房");
    assert_eq!(ui.get_draft_icon().key, "custom");
    snapshot("preset-custom.png");
    board_click(ui, 205., 106.);
    press(Key::End);
    press(Key::Escape);
    assert_eq!(ui.get_member_name(), "云端书房");
    board_click(ui, 205., 106.);
    board_click(ui, 205., 230.);
    assert_eq!(ui.get_member_name(), "夸克网盘");
    board_click(ui, 580., 106.);
    assert!(ui.get_choosing_icon());
    ui.invoke_pick_icon(icons::resolve("", "openai"));
    assert_eq!(ui.get_member_name(), "ChatGPT Plus");
    snapshot("preset-linked.png");
    assert_eq!(
        presets
            .row_data(ui.get_active_preset() as usize)
            .unwrap()
            .key,
        "openai"
    );
    ui.set_member_name("我的第二个账号".into());
    ui.invoke_pick_icon(icons::resolve("", "bilibili"));
    assert_eq!(ui.get_member_name(), "我的第二个账号");
    assert_eq!(ui.get_paid_amount(), "19.9");
    assert_eq!(ui.get_end(), end);
    ui.invoke_create();
    ui.set_member_name("B 站大会员".into());
    assert_eq!(ui.get_draft_icon().key, "bilibili");
    assert!(ui.get_active_preset() > 0);
    ui.set_member_name("云端书房".into());
    assert_eq!(ui.get_active_preset(), 1);
    assert!(icons::selection(ui).unwrap().1.is_some());
    ui.invoke_pick_icon(icons::resolve("", "cloud"));
    assert_eq!(ui.get_active_preset(), 0);
    assert_eq!(ui.get_member_name(), "云端书房");
    ui.set_editing(false);
}

fn verify_custom_platform(ui: &Board, card: &Card) {
    let index = source(ui, "桌面卡 A");
    ui.invoke_edit(index);
    board_click(ui, 192., 106.);
    board_click(ui, 430., 55.);
    assert!(ui.get_customizing());
    ui.set_platform_name("云端书房".into());
    ui.invoke_apply_platform();
    assert!(!ui.get_message().is_empty() && ui.get_customizing());
    icons::load_image(ui, std::path::Path::new("design/icons/dayward-app-64.png"));
    assert!(ui.get_message().is_empty());
    ui.invoke_apply_platform();
    assert_eq!(ui.get_member_name(), "桌面卡 A");
    assert_eq!(ui.get_active_preset(), 1);
    assert!(!ui.get_choosing_icon());
    assert!(
        store::load().unwrap().members[index as usize]
            .platform
            .is_none()
    );
    ui.invoke_commit();
    assert_eq!(
        card.get_items().row_data(0).unwrap().badge.title,
        "云端书房"
    );
    assert_eq!(ui.get_preview_row().badge.key, "custom");
    assert_eq!(
        icons::for_member(&store::load().unwrap().members[index as usize]).title,
        "云端书房"
    );
    ui.invoke_create();
    ui.set_choosing_icon(true);
    let options = ui.get_icon_options();
    assert_eq!(options.row_count(), 24);
    assert!(
        options
            .iter()
            .all(|i| i.key != "steam" && i.key != "deepseek")
    );
    board_click(ui, 210., 106.);
    assert_eq!(ui.get_member_name(), "云端书房");
    assert_eq!(ui.get_active_preset(), 1);
    ui.set_editing(false);
    verify_preset_picker(ui);
    ui.invoke_edit(index);
    assert_eq!(ui.get_custom_icon().title, "云端书房");
    ui.set_icon_key("bilibili".into());
    ui.invoke_commit();
    assert_eq!(ui.get_icon_options().row_count(), 23);
    assert!(
        store::load().unwrap().members[index as usize]
            .platform
            .is_none()
    );
}

fn verify_style_resize(ui: Board, card: Card) {
    ui.global::<Theme>().set_reduce_motion(true);
    use std::time::Duration;
    if std::env::var_os("DAYWARD_RUN_STYLE_INPUT_TEST").is_some() {
        ui.set_desktop_view(true);
        let click = |x, y| board_click(&ui, x, y);
        // Logical coordinates for the default 780 x 570 window.
        click(710., 38.);
        assert!(ui.get_style_view());
        click(555., 264.);
        assert_eq!(store::load().unwrap().card_style.size, 0);
        click(250., 354.);
        assert!(store::load().unwrap().card_style.compact);
        click(602., 312.);
        let fade = store::load().unwrap().card_style.transparency.unwrap();
        assert!((23..=26).contains(&fade));
        click(690., 354.);
        assert_eq!(
            store::load().unwrap().card_style,
            store::CardStyle::default()
        );
        ui.set_desktop_view(false);
        click(77., 534.);
        assert!(ui.get_settings_view());
        let old_theme = ui.get_appearance();
        for (i, x) in [445., 527., 608., 690.].into_iter().enumerate() {
            click(x, 93.);
            assert_eq!(store::load().unwrap().appearance, i as i32);
        }
        click(445., 93.);
        click(315., 207.);
        assert_eq!(ui.get_preference_page(), 1);
        let material = ui.get_board_material();
        let deck_material = ui.get_desktop_material();
        for (i, x) in [514., 601., 688.].into_iter().enumerate() {
            click(x, 139.);
            assert_eq!(board_material(&store::load().unwrap()), i as i32);
        }
        click(514., 139.);
        click(514., 184.);
        assert_eq!((ui.get_board_material(), ui.get_desktop_material()), (0, 0));
        click(514. + deck_material as f32 * 87., 184.);
        click(514. + material as f32 * 87., 139.);
        assert_eq!(
            (ui.get_board_material(), ui.get_desktop_material()),
            (material, deck_material)
        );
        click(263., 84.);
        assert_eq!(ui.get_preference_page(), 0);
        click(315., 252.);
        assert_eq!(ui.get_preference_page(), 2);
        save_billing_shot(&ui, "startup-input");
        click(712., 140.);
        assert!(ui.get_login_enabled() && !ui.get_quiet_login());
        click(712., 187.);
        assert!(ui.get_quiet_login());
        click(712., 140.);
        assert!(!ui.get_login_enabled() && !ui.get_quiet_login());
        click(263., 84.);
        click(315., 297.);
        assert_eq!(ui.get_preference_page(), 3);
        click(263., 84.);
        click(445. + old_theme as f32 * 82., 93.);
        assert_eq!(ui.get_appearance(), old_theme);
        click(710., 38.);
        assert!(ui.get_backup_view());
        click(590., 38.);
        assert!(ui.get_reminder_view());
        click(712., 92.);
        assert!(store::load().unwrap().reminders.enabled);
        save_billing_shot(&ui, "reminder-input");
        click(490., 201.);
        assert_eq!(store::load().unwrap().reminders.days, [true, true, false]);
        click(490., 201.);
        click(712., 92.);
        assert_eq!(
            store::load().unwrap().reminders,
            reminders::Settings::default()
        );
        click(90., 84.);
        assert!(!ui.get_settings_view());
        let index = source(&ui, "桌面卡 A");
        let before = store::load().unwrap().members[index as usize].clone();
        ui.invoke_edit(index);
        click(192., 106.);
        assert!(ui.get_choosing_icon());
        click(210., 163.);
        assert!(!ui.get_choosing_icon());
        assert_eq!(ui.get_icon_key(), "bilibili");
        assert!(
            store::load().unwrap().members[index as usize]
                .icon
                .is_empty()
        );
        click(192., 106.);
        click(537., 54.);
        assert!(ui.get_icon_key().is_empty());
        click(192., 106.);
        click(210., 163.);
        click(580., 38.);
        assert!(ui.get_renewing());
        click(447., 285.);
        let end = before
            .end
            .checked_add_months(chrono::Months::new(12))
            .unwrap();
        assert_eq!(ui.get_renew_preview().as_str(), end.to_string());
        click(470., 464.);
        assert!(ui.get_editing() && !ui.get_renewing());
        assert_eq!(
            store::load().unwrap().members[index as usize].end,
            before.end
        );
        click(580., 38.);
        click(447., 285.);
        click(566., 464.);
        assert!(!ui.get_editing());
        let saved = store::load().unwrap();
        let renewed = &saved.members[saved.member_index(before.id).unwrap()];
        assert_eq!(renewed.end, end);
        assert_eq!(renewed.start, None);
        assert!(renewed.pinned);
        assert_eq!(renewed.icon, "bilibili");
        assert_eq!(card.get_items().row_data(0).unwrap().badge.key, "bilibili");
        assert_eq!(ui.get_preview_row().badge.key, "bilibili");
        assert_eq!(
            ui.get_all_rows()
                .row_data(source(&ui, "桌面卡 A") as usize)
                .unwrap()
                .badge
                .key,
            "bilibili"
        );
        assert!(renewed.reminded_days.is_empty());
        assert_eq!(
            card.get_items().row_data(0).unwrap().date.as_str(),
            end.to_string()
        );
        verify_custom_platform(&ui, &card);
    }
    let check_size = |card: &Card, w: f32, h: f32| {
        let size = card
            .window()
            .size()
            .to_logical(card.window().scale_factor());
        assert!(
            (size.width - w).abs() <= 1. && (size.height - h).abs() <= 1.,
            "{size:?}, expected {w} x {h}"
        );
        assert_eq!(deck_origin(card), CUSTOM_ORIGIN);
        assert!(desktop::has_round_corners(card.window()));
    };
    check_size(&card, 258., 116.);
    capture_deck(&card);
    ui.global::<Deck>().set_size_index(2);
    ui.invoke_save_style(false);
    slint::Timer::single_shot(Duration::from_millis(220), move || {
        check_size(&card, 304., 132.);
        ui.set_desktop_material(0);
        ui.invoke_appearance_changed();
        let deck = ui.global::<Deck>();
        assert_eq!(deck.get_transparency(), 0.);
        deck.set_size_index(0);
        deck.set_compact(true);
        ui.invoke_save_style(false);
        deck.set_transparency(25.);
        ui.invoke_preview_transparency(25);
        assert_eq!(card.global::<Deck>().get_transparency(), 25.);
        assert_eq!(store::load().unwrap().card_style.transparency, None);
        ui.invoke_save_style(true);
        slint::Timer::single_shot(Duration::from_millis(220), move || {
            check_size(&card, 224., 68.);
            capture_deck(&card);
            let frame = card.window().take_snapshot().unwrap();
            let sample = frame.as_slice()[((frame.height() / 2) * frame.width() + 8) as usize];
            assert!(
                (190..=192).contains(&sample.a),
                "background alpha {sample:?}"
            );
            assert!(frame.as_slice().iter().any(|p| p.a == 255));
            ui.set_desktop_material(2);
            ui.invoke_appearance_changed();
            assert_eq!(store::load().unwrap().card_style.transparency, Some(25));
            ui.invoke_reset_position();
            assert!(store::load().unwrap().desktop_position.is_none());
            assert_ne!(deck_origin(&card), CUSTOM_ORIGIN);
            ui.invoke_desktop();
            assert!(!store::load().unwrap().desktop_enabled);
            slint::quit_event_loop().unwrap();
        });
    });
}

fn verify_quiet(ui: &Board, cards: Rc<deck::Cards>, tray: Rc<tray::Tray>, data: &Store) {
    use std::time::Duration;
    let expected = data.desktop_enabled;
    let reminders = data.reminders.enabled;
    let ui = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(450), move || {
        let ui = ui.unwrap();
        assert!(ui.get_started());
        assert!(!ui.window().is_visible());
        // No TaskbarCreated broadcast: the first post-resume tray registration
        // fails. A quiet session must recover without activating the board.
        let original = std::fs::read(store::path().unwrap()).unwrap();
        let before = cards.current();
        let origin = expected.then(|| deck_origin(&before));
        tray.remove_icon_for_test();
        tray.fail_next_registration.set(true);
        if expected && reminders {
            let hwnd = desktop::hwnd(before.window()).unwrap();
            assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        }
        tray.simulate_resume();
        slint::Timer::single_shot(Duration::from_millis(850), move || {
            if tray.fail_next_registration.get() || !tray.is_visible() || ui.window().is_visible() {
                return abort_probe(format!(
                    "resume lost tray or revealed board: desktop={expected}, reminders={reminders}"
                ));
            }
            let current = cards.current();
            if current.window().is_visible() != expected
                || (expected
                    && (!desktop::window_alive(current.window())
                        || Some(deck_origin(&current)) != origin
                        || !desktop::has_no_frame(current.window())))
            {
                return abort_probe("resume did not restore desktop window".into());
            }
            if std::fs::read(store::path().unwrap()).unwrap() != original {
                return abort_probe("resume modified membership data".into());
            }
            eprintln!("Resume without shell event: desktop={expected}, reminders={reminders}");
            verify_quiet_shell(ui, cards, tray, expected, reminders);
        });
    });
}

fn verify_quiet_shell(
    ui: Board,
    cards: Rc<deck::Cards>,
    tray: Rc<tray::Tray>,
    expected: bool,
    reminders: bool,
) {
    use std::time::Duration;
    let card = cards.current();
    assert_eq!(card.window().is_visible(), expected);
    assert_eq!(ui.get_reminders_enabled(), reminders);
    assert!(tray.is_visible());
    let origin = expected.then(|| deck_origin(&card));
    let locked = ui.get_desktop_locked();
    let size = card.window().size();
    let original = std::fs::read(store::path().unwrap()).unwrap();
    if expected && !reminders {
        let hwnd = desktop::hwnd(card.window()).unwrap();
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        assert!(!desktop::window_alive(card.window()));
    }
    tray.simulate_taskbar(!reminders);
    tray.simulate_taskbar(false);
    slint::Timer::single_shot(Duration::from_millis(850), move || {
        assert!(tray.is_visible() && !ui.window().is_visible());
        assert_eq!(std::fs::read(store::path().unwrap()).unwrap(), original);
        let active = cards.current();
        assert_eq!(active.window().is_visible(), expected);
        if expected {
            assert!(desktop::has_no_frame(active.window()));
            assert_eq!(Some(deck_origin(&active)), origin);
            assert_eq!(active.window().size(), size);
            assert_eq!(ui.get_desktop_locked(), locked);
            assert_eq!(active.get_items().row_count(), 1);
            assert!(desktop::uses_alpha_edges(active.window()));
        }
        // The login command never opens a second instance or reveals the board.
        run_with_launch(login::Launch::Login).unwrap();
        assert!(!ui.window().is_visible());
        run_with_launch(login::Launch::Manual).unwrap();
        slint::Timer::single_shot(Duration::from_millis(240), move || {
            assert!(ui.window().is_visible());
            assert_eq!(tray.is_visible(), expected || reminders);
            eprintln!(
                "Quiet login restored desktop={expected}, reminders={reminders}, manual launch reopened the board"
            );
            if expected && reminders {
                verify_mixed_dpi(ui, active, tray);
            } else {
                tray.invoke(tray::Action::Exit);
            }
        });
    });
}

fn verify_mixed_dpi(ui: Board, card: Card, tray: Rc<tray::Tray>) {
    use std::time::Duration;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let check = |card: &Card, origin: (i32, i32), size: (u32, u32), scale: f32| {
        let mut rect = RECT::default();
        assert_ne!(
            unsafe { GetWindowRect(desktop::hwnd(card.window()).unwrap(), &mut rect) },
            0
        );
        assert_eq!((rect.left, rect.top), origin);
        assert_eq!(card.window().scale_factor(), scale);
        assert_eq!(
            (
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32
            ),
            size
        );
        let frame = card.window().take_snapshot().unwrap();
        assert_eq!((frame.width(), frame.height()), size);
        if let Some(folder) = std::env::var_os("DAYWARD_FORM_PREVIEW_DIR") {
            image::save_buffer(
                std::path::PathBuf::from(folder)
                    .join(format!("card-{}.png", (scale * 100.) as u32)),
                frame.as_bytes(),
                frame.width(),
                frame.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        assert!(desktop::has_no_frame(card.window()));
        assert!(desktop::uses_alpha_edges(card.window()));
        eprintln!("Simulated display scale {scale}, physical card {size:?} at {origin:?}");
    };
    let wait = Duration::from_millis(350);
    ui.invoke_lock_desktop(false);
    ui.invoke_reset_style();
    ui.invoke_reset_position();
    placement::test_layout(Some((640, 144)));
    card.invoke_restore_position();
    slint::Timer::single_shot(wait, move || {
        check(&card, (358, 24), (258, 116), 1.);
        pointer(&card, (358, 24), true);
        pointer(&card, (805, 165), false);
        slint::Timer::single_shot(wait, move || {
            check(&card, (790, 150), (387, 174), 1.5);
            ui.invoke_lock_desktop(true);
            let bytes = std::fs::read(store::path().unwrap()).unwrap();
            placement::test_layout(None);
            tray::request_layout();
            tray::request_layout();
            slint::Timer::single_shot(wait, move || {
                check(&card, (358, 24), (258, 116), 1.);
                assert_eq!(std::fs::read(store::path().unwrap()).unwrap(), bytes);
                placement::test_layout(Some((660, 120)));
                tray::request_layout();
                slint::Timer::single_shot(wait, move || {
                    check(&card, (785, 125), (323, 145), 1.25);
                    assert_eq!(std::fs::read(store::path().unwrap()).unwrap(), bytes);
                    assert!(ui.get_desktop_locked());
                    tray.invoke(tray::Action::Exit);
                });
            });
        });
    });
}

fn verify_tray_reminders(ui: Board, tray: Rc<tray::Tray>) {
    assert!(!tray.is_visible());
    ui.set_settings_view(true);
    ui.set_reminder_view(true);
    ui.set_reminders_enabled(true);
    ui.invoke_save_reminders();
    assert!(
        store::load().unwrap().reminders.enabled,
        "{}",
        ui.get_message()
    );
    // Registration and the first shell-provided bounds can arrive separately.
    // Do not sync again until we have checked the original registration.
    slint::Timer::single_shot(std::time::Duration::from_millis(160), move || {
        verify_reminder_close(ui, tray);
    });
}

fn verify_reminder_close(ui: Board, tray: Rc<tray::Tray>) {
    use slint::platform::WindowEvent;
    assert!(tray.is_visible(), "{}", ui.get_reminder_summary());
    ui.set_remind_three(false);
    ui.invoke_save_reminders();
    assert!(ui.get_remind_three());
    ui.set_remind_one(true);
    ui.set_remind_seven(true);
    ui.set_quiet_hours(1);
    ui.invoke_save_reminders();
    let s = store::load().unwrap().reminders;
    assert!(s.enabled && s.days == [true; 3] && s.quiet == 1);
    if std::env::var_os("DAYWARD_RUN_NOTIFICATION_TEST").is_some() {
        ui.invoke_test_notification();
        assert!(ui.get_reminder_status().starts_with("已提交"));
        eprintln!("Windows accepted test notification");
    }
    tray.remove_icon_for_test();
    tray.fail_next_registration.set(true);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(ui.window().is_visible() && ui.get_reminders_enabled());
    assert!(!tray.is_visible() && ui.get_message().contains("系统托盘不可用"));
    assert!(store::load().unwrap().reminders.enabled);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    slint::Timer::single_shot(std::time::Duration::from_millis(260), move || {
        assert!(tray.is_visible() && !ui.window().is_visible());
        assert!(ui.get_message().is_empty());
        tray.invoke(tray::Action::Reminder);
        slint::Timer::single_shot(std::time::Duration::from_millis(120), move || {
            assert!(ui.window().is_visible());
            assert!(!ui.get_settings_view());
            assert_eq!(ui.get_filter(), 1);
            ui.set_reminders_enabled(false);
            ui.invoke_save_reminders();
            assert!(!tray.is_visible());
            ui.window().dispatch_event(WindowEvent::CloseRequested);
        });
    });
}

fn journal_samples() -> Vec<Row> {
    [
        "夸克网盘",
        "哔哩哔哩大会员",
        "ChatGPT Plus",
        "网易云音乐",
        "私人阅读计划",
    ]
    .into_iter()
    .zip([9, 17, 23, 26, 29])
    .enumerate()
    .map(|(i, (name, days))| Row {
        source: i as i32,
        label: name.into(),
        badge: icons::resolve(name, ""),
        calendar: members::calendar_date(today() + chrono::Days::new(days as u64), today()),
        days,
        date: (today() + chrono::Days::new(days as u64))
            .to_string()
            .into(),
        remaining: store::countdown(days).into(),
        soon: days <= 14,
        fraction: days as f32 / 30.,
        percent: (days * 100 + 15) / 30,
        progress_note: format!("周期剩余 {}%", (days * 100 + 15) / 30).into(),
        ..Default::default()
    })
    .collect::<Vec<_>>()
}

fn capture_deck(card: &Card) {
    let Some(folder) = std::env::var_os("DAYWARD_FORM_PREVIEW_DIR") else {
        return;
    };
    let original = card.get_items();
    let count = original.row_count();
    let rows = journal_samples()
        .into_iter()
        .take(count)
        .collect::<Vec<_>>();
    card.set_items(slint::ModelRc::new(slint::VecModel::from(rows)));
    let dynamic = card.global::<Theme>().get_dynamic();
    let scheme = card.get_scheme();
    card.global::<Theme>().set_dynamic(false);
    for (mode, name) in [(0, "light"), (1, "dark")] {
        card.set_scheme(mode);
        let frame = card.window().take_snapshot().unwrap();
        let layout = if card.global::<Deck>().get_compact() {
            "compact"
        } else {
            "standard"
        };
        image::save_buffer(
            std::path::Path::new(&folder).join(format!("deck-{count}-{layout}-{name}.png")),
            frame.as_bytes(),
            frame.width(),
            frame.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    card.set_items(original);
    card.set_scheme(scheme);
    card.global::<Theme>().set_dynamic(dynamic);
}

fn verify_page_materials(ui: &Board, card: &Card) {
    ui.global::<Theme>().set_reduce_motion(true);
    let theme = ui.get_appearance();
    let original_material = ui.get_board_material();
    let original_bitmap = ui.get_board_frost_image();
    let preview_dir = std::env::var_os("DAYWARD_FORM_PREVIEW_DIR").map(std::path::PathBuf::from);
    if let Some(path) = &preview_dir {
        std::fs::create_dir_all(path).unwrap();
    }
    let wallpaper = image::RgbImage::from_fn(620, 400, |x, y| {
        if x < 310 {
            image::Rgb([252, 246, 230 - y as u8 / 8])
        } else {
            image::Rgb([30, 43 + y as u8 / 8, 75])
        }
    });
    ui.set_board_frost_image(appearance::slint_bitmap(&wallpaper));

    let original_row = ui.get_preview_row();
    let actual_rows = ui.get_rows();
    let expired = ui.get_expired_count();
    for page in [
        "board",
        "desktop",
        "style",
        "settings",
        "reminders",
        "backup",
        "import",
        "replace",
        "create",
        "edit",
        "icons",
        "custom",
        "renew",
    ] {
        ui.set_editing(false);
        ui.set_desktop_view(matches!(page, "desktop" | "style"));
        ui.set_style_view(page == "style");
        if page == "board" {
            let sample = journal_samples();
            ui.set_expired_count(0);
            ui.set_rows(slint::ModelRc::new(slint::VecModel::from(sample)));
        }
        if page == "style" {
            ui.set_preview_row(Row {
                label: "夸克网盘".into(),
                badge: icons::resolve("夸克网盘", ""),
                date: (today() + chrono::Days::new(9)).to_string().into(),
                days: 9,
                calendar: members::calendar_date(today() + chrono::Days::new(9), today()),
                remaining: "还剩 9 天".into(),
                soon: true,
                fraction: 0.3,
                percent: 30,
                ..Default::default()
            });
        }
        ui.set_settings_view(matches!(
            page,
            "settings" | "reminders" | "backup" | "import" | "replace"
        ));
        ui.set_reminder_view(page == "reminders");
        ui.set_backup_view(matches!(page, "backup" | "import" | "replace"));
        if matches!(page, "import" | "replace") {
            preview_backup(ui);
            ui.set_replace_all(page == "replace");
        }
        if page == "settings" {
            ui.invoke_read_login();
            assert!(!ui.get_login_enabled() && !ui.get_login_blocked());
            ui.set_login_enabled(true);
            ui.invoke_save_login();
            assert!(ui.get_login_enabled() && !ui.get_quiet_login());
            ui.set_quiet_login(true);
            ui.invoke_save_login();
            ui.invoke_read_login();
            assert!(ui.get_login_enabled() && ui.get_quiet_login());
        }
        if page == "reminders" {
            ui.set_reminders_enabled(true);
            ui.invoke_save_reminders();
            assert!(ui.get_reminder_summary().contains("下次提醒"));
        }
        if page == "create" {
            ui.invoke_create();
            ui.invoke_pick_icon(icons::resolve("", "bilibili"));
            ui.set_paid_amount("25.00".into());
            ui.set_end(parts(today() + chrono::Days::new(18)));
        } else if page == "edit" {
            ui.invoke_edit(0);
            ui.set_icon_key("".into());
            ui.set_member_name("哔哩哔哩大会员".into());
            ui.set_more_options(true);
            ui.set_open_date(2);
        } else if matches!(page, "icons" | "custom") {
            ui.invoke_edit(0);
            ui.set_icon_key("bilibili".into());
            ui.set_choosing_icon(true);
            if page == "custom" {
                ui.set_customizing(true);
                ui.set_member_name("".into());
                ui.set_platform_name("云端书房".into());
                icons::load_image(ui, std::path::Path::new("design/icons/dayward-app-64.png"));
            }
        } else if page == "renew" {
            ui.invoke_edit(0);
            ui.set_icon_key("".into());
            ui.set_member_name("夸克网盘".into());
            ui.set_date_mode(0);
            ui.set_has_start(true);
            ui.set_start(parts(today() - chrono::Days::new(21)));
            ui.set_end(parts(today() + chrono::Days::new(9)));
            ui.invoke_begin_renewal();
            ui.set_renew_paid("18.90".into());
            if theme != 0 {
                ui.set_renew_preset(3);
            }
        }
        let open_area = |snapshot: &slint::SharedPixelBuffer<slint::Rgba8Pixel>| {
            snapshot.as_slice()[(snapshot.width() * (snapshot.height() / 2) + 7) as usize]
        };
        ui.set_board_material(0);
        let solid = ui.window().take_snapshot().unwrap();
        ui.set_board_material(2);
        let frosted = ui.window().take_snapshot().unwrap();
        let scale = ui.window().scale_factor();
        if ui.get_editing() {
            // Sample the opaque right inset of the centered sheet, inside its rounded edge.
            let paper = |shot: &slint::SharedPixelBuffer<slint::Rgba8Pixel>| {
                shot.as_slice()[(shot.width() * (shot.height() / 2)
                    + (shot.width() + (ui.get_editor_width() * scale) as u32) / 2
                    - 5) as usize]
            };
            assert_eq!(paper(&solid).a, 255);
            assert_eq!(paper(&solid), paper(&frosted));
        } else {
            assert_ne!(
                open_area(&solid),
                open_area(&frosted),
                "{page} wallpaper backdrop"
            );
        }
        ui.set_board_material(1);
        ui.set_board_acrylic_active(true);
        let acrylic = ui.window().take_snapshot().unwrap();
        let margin = acrylic.as_slice().chunks_exact(acrylic.width() as usize);
        assert!(
            margin.clone().all(|row| row[7].a > 0),
            "{page} acrylic navigation tint"
        );
        if !ui.get_editing() {
            let gap = (ui.get_rail_width() * scale).round() as usize + 6;
            // Studio draws one continuous translucent list surface up to the divider.
            // Other pages leave the gutter clear. Catch opaque bands in either layout.
            let alpha = acrylic.as_slice()[gap].a;
            if page == "board" {
                assert!((223..=225).contains(&alpha), "Studio list alpha {alpha}");
            } else {
                assert_eq!(alpha, 0, "{page} acrylic gutter");
            }
            assert!(
                margin.clone().all(|row| row[gap].a == alpha),
                "{page} uneven acrylic gutter"
            );
        }
        ui.set_board_acrylic_active(false);
        if let Some(path) = &preview_dir {
            let screen = if page == "edit" { "editor" } else { page };
            let mode = if theme == 0 { "light" } else { "dark" };
            let snapshot = if !matches!(page, "desktop" | "edit") {
                &solid
            } else {
                &frosted
            };
            image::save_buffer(
                path.join(format!("{screen}-{mode}.png")),
                snapshot.as_bytes(),
                snapshot.width(),
                snapshot.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
            if page == "board" {
                let snap = |name: &str| {
                    let shot = ui.window().take_snapshot().unwrap();
                    image::save_buffer(
                        path.join(format!("{name}-{mode}.png")),
                        shot.as_bytes(),
                        shot.width(),
                        shot.height(),
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                };
                let dynamic = ui.global::<Theme>().get_dynamic();
                let all = ui.get_all_rows();
                ui.global::<Theme>().set_dynamic(false);
                ui.set_board_material(0);
                ui.set_all_rows(ui.get_rows());
                crate::journal::refresh(ui);
                snap("pine");
                let rows = ui.get_rows().iter().collect::<Vec<_>>();
                let actual = store::load().unwrap();
                let mut sample = actual.clone();
                sample.members = vec![actual.members[0].clone(); rows.len()];
                for (m, (a, b)) in sample.members.iter_mut().zip([
                    ("18.90", Some("18.90")),
                    ("25", None),
                    ("148", None),
                    ("8.80", Some("8.80")),
                    ("", None),
                ]) {
                    m.payments.update(a, b).unwrap();
                }
                spending::refresh(ui, &sample, &rows);
                assert_eq!(ui.get_spending_total(), "228.40");
                assert_eq!(
                    ui.get_spending_rows().row_data(0).unwrap().label,
                    "ChatGPT Plus"
                );
                snap("spending");
                let size = ui.window().size().to_logical(ui.window().scale_factor());
                board_click(ui, size.width - 70., size.height - 27.);
                assert!(ui.get_spending_open());
                snap("breakdown");
                board_click(
                    ui,
                    ui.get_rail_width() / 2.,
                    if size.height < 520. { 70. } else { 84. },
                );
                assert!(!ui.get_spending_open());
                spending::refresh(ui, &actual, &all.iter().collect::<Vec<_>>());
                let mut long = ui.get_rows().row_data(0).unwrap();
                long.label = "超长名称测试 · 私人云存储家庭共享年度会员（备用账号）".into();
                long.soon = false;
                long.days = 119;
                long.calendar = members::calendar_date(today() + chrono::Days::new(119), today());
                long.remaining = store::countdown(119).into();
                long.fraction = -1.;
                long.progress_note = "补填开通日后显示进度".into();
                ui.set_rows(slint::ModelRc::new(slint::VecModel::from(vec![long])));
                snap("long-name");
                ui.set_rows(Default::default());
                ui.set_all_rows(Default::default());
                crate::journal::refresh(ui);
                snap("empty");
                ui.set_all_rows(all);
                ui.global::<Theme>().set_dynamic(dynamic);
            }
            if matches!(
                page,
                "style" | "create" | "settings" | "edit" | "renew" | "reminders"
            ) {
                let dynamic = ui.global::<Theme>().get_dynamic();
                ui.global::<Theme>().set_dynamic(false);
                ui.set_board_material(0);
                save_billing_shot(ui, &format!("paper-{page}-{mode}"));
                ui.global::<Theme>().set_dynamic(dynamic);
            }
            if page == "desktop" {
                let locked = ui.get_desktop_locked();
                ui.set_desktop_locked(false);
                ui.set_board_material(0);
                let unlocked = ui.window().take_snapshot().unwrap();
                image::save_buffer(
                    path.join(format!("{screen}-{mode}-unlocked.png")),
                    unlocked.as_bytes(),
                    unlocked.width(),
                    unlocked.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                ui.set_desktop_locked(locked);
            }
        }
        if page == "board" {
            ui.set_rows(actual_rows.clone());
            crate::journal::refresh(ui);
            ui.set_expired_count(expired);
        }
        if page == "settings" {
            ui.set_login_enabled(false);
            ui.invoke_save_login();
            let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey_with_flags(
                    login::key_path(),
                    winreg::enums::KEY_QUERY_VALUE | winreg::enums::KEY_SET_VALUE,
                )
                .unwrap();
            assert_eq!(
                key.get_raw_value("Dayward").unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
            key.set_value("Dayward", &"unrelated").unwrap();
            ui.invoke_read_login();
            assert!(ui.get_login_blocked());
            ui.set_login_enabled(true);
            ui.invoke_save_login();
            assert_eq!(key.get_value::<String, _>("Dayward").unwrap(), "unrelated");
            key.delete_value("Dayward").unwrap();
            ui.invoke_read_login();
        }
        if matches!(page, "import" | "replace") {
            ui.invoke_cancel_import();
        }
        if page == "reminders" {
            ui.set_reminders_enabled(false);
            ui.invoke_save_reminders();
        }
    }
    ui.set_preview_row(original_row);
    ui.set_renewing(false);
    ui.set_desktop_view(false);
    ui.set_settings_view(false);
    ui.set_editing(false);
    ui.set_board_material(original_material);
    ui.set_board_frost_image(original_bitmap);
    apply_appearance(ui, card);
}

#[test]
#[ignore = "requires an interactive Windows desktop and DAYWARD_RUN_GUI_TEST=1"]
fn native_flow() {
    assert_eq!(
        std::env::var_os("DAYWARD_RUN_GUI_TEST").as_deref(),
        Some(std::ffi::OsStr::new("1"))
    );
    let test_dir = tempfile::tempdir().unwrap();
    // The test binary only has access to a disposable non-startup registry path here.
    let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (_, created) = root.create_subkey(login::key_path()).unwrap();
    assert_eq!(created, winreg::enums::REG_CREATED_NEW_KEY);
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .delete_subkey(login::key_path());
        }
    }
    let _cleanup = Cleanup;
    let path = test_dir.path().join("members.json");
    store::TEST_PATH.set(path.clone()).unwrap();
    if std::env::var_os("DAYWARD_STUDIO_TEST").is_some() {
        studio::seed();
        run().unwrap();
        assert!(PROBE_ERROR.get().is_none(), "{:?}", PROBE_ERROR.get());
        return;
    }
    if occlusion::passive_requested() {
        occlusion::run_passive();
        return;
    }
    if std::env::var_os("DAYWARD_MOTION_CAPTURE").is_some() {
        motion::seed();
        run().unwrap();
        return;
    }
    run().unwrap();
    if std::env::var_os("DAYWARD_RUN_FIRST_PAGE").is_some() {
        assert!(PROBE_ERROR.get().is_none(), "{:?}", PROBE_ERROR.get());
        assert_eq!(store::load().unwrap().members.len(), 1);
        return;
    }
    assert!(path.is_file());
    assert!(store::load().unwrap().desktop_enabled);
    let mut saved = store::load().unwrap();
    saved
        .members
        .iter_mut()
        .find(|m| m.name == "桌面卡 A")
        .unwrap()
        .reminded_days = vec![7];
    store::save(&saved).unwrap();
    run_with_launch(login::Launch::Login).unwrap();
    // These probes run during the first restart, not the initial setup.
    if let Some(error) = PROBE_ERROR.get() {
        panic!("Desktop verification failed: {error}");
    }
    if std::env::var_os("DAYWARD_RUN_OCCLUSION_TEST").is_some() {
        occlusion::assert_complete();
    }
    assert!(!store::load().unwrap().desktop_enabled);
    run().unwrap();
    assert!(!store::load().unwrap().reminders.enabled);
    assert_eq!(store::load().unwrap().reminders.quiet, 1);
    for (desktop, reminders) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut saved = store::load().unwrap();
        saved.desktop_enabled = desktop;
        saved.reminders.enabled = reminders;
        store::save(&saved).unwrap();
        run_with_launch(login::Launch::Quiet).unwrap();
        assert!(PROBE_ERROR.get().is_none(), "{:?}", PROBE_ERROR.get());
    }
    test_dir.close().unwrap();
}
