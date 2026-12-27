#![windows_subsystem = "windows"]
mod acrylic;
mod appearance;
mod backup;
mod card_style;
mod clock;
mod deck;
mod desktop;
mod domain;
mod icons;
mod journal;
mod live_wallpaper;
mod login;
mod members;
#[cfg(test)]
mod native_tests;
mod placement;
mod presentation;
mod reminders;
mod spending;
mod store;
mod tray;
use chrono::{Datelike, NaiveDate};
use members::{apply_editor, open_editor, refresh};
use presentation::filter_rows;
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use store::{Period, Store, Unit, today};
slint::slint! {
    #[edition = "1.19"]
    import { Board, Card, Deck, WallpaperView, ImportRow } from "src/board.slint";
    import { DateParts } from "src/dates.slint";
    import { Row, Theme, AccentColors, MemberIcon } from "src/controls.slint";
    import { SpendRow, ReceiptLine } from "src/spending.slint";
    import { CalendarCell } from "src/journal.slint";
    export { Board, Card, Row, DateParts, Theme, Deck, AccentColors, WallpaperView, MemberIcon, ImportRow, SpendRow, ReceiptLine, CalendarCell }
}

fn sync_motion(ui: &Board) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 1i32;
    // The Win32 output is a four-byte BOOL. Preserve the last setting on failure.
    if unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) }
        != 0
    {
        ui.global::<Theme>().set_reduce_motion(enabled == 0);
    }
}

fn parts(date: NaiveDate) -> DateParts {
    DateParts {
        year: date.year(),
        month: date.month() as i32,
        day: date.day() as i32,
    }
}
fn date_from_parts(date: DateParts) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(date.year, date.month as u32, date.day as u32)
        .filter(|d| (1900..=9999).contains(&d.year()))
}
fn month_length(year: i32, month: i32) -> i32 {
    (28..=31)
        .rev()
        .find(|day| NaiveDate::from_ymd_opt(year, month as u32, *day as u32).is_some())
        .unwrap_or(28)
}
fn parse_period(amount: &str, unit: i32) -> Option<Period> {
    let amount = amount.trim().parse::<u32>().ok().filter(|n| *n > 0)?;
    let unit = match unit {
        0 => Unit::Day,
        2 => Unit::Year,
        _ => Unit::Month,
    };
    Some(Period { amount, unit })
}
fn board_material(store: &Store) -> i32 {
    match (store.frosted_board, store.prefer_acrylic_board) {
        (false, _) => 0,
        (true, true) => 1,
        (true, false) => 2,
    }
}

fn desktop_material(store: &Store) -> i32 {
    match (store.prefer_acrylic_desktop, store.frosted_desktop) {
        (true, _) => 1,
        (false, true) => 2,
        (false, false) => 0,
    }
}

fn load_preferences(ui: &Board, saved: &Store) {
    ui.set_appearance(saved.appearance.clamp(0, 3));
    ui.set_dynamic_colors(saved.dynamic_colors);
    ui.set_desktop_material(desktop_material(saved));
    ui.set_live_wallpaper(saved.live_wallpaper);
    ui.set_board_material(board_material(saved));
    ui.set_wallpaper_source(saved.wallpaper_source.as_str().into());
}

fn set_card_material(ui: &Board, card: &Card) -> Result<(), String> {
    let requested = ui.get_desktop_material() == 1;
    let active = if requested || card.get_acrylic_active() {
        desktop::set_card_acrylic(card.window(), requested, card.global::<Theme>().get_dark())?
    } else {
        false
    };
    ui.set_desktop_acrylic_active(active);
    card.set_acrylic_active(active);
    card.invoke_restore_position();
    card.invoke_repaint_desktop();
    Ok(())
}

fn reset_card_acrylic(ui: &Board, card: &Card) {
    if card.get_acrylic_active() {
        if let Ok(hwnd) = desktop::hwnd(card.window()) {
            acrylic::set(hwnd, false, card.global::<Theme>().get_dark());
        }
        card.set_acrylic_active(false);
        ui.set_desktop_acrylic_active(false);
    }
}

fn apply_appearance(ui: &Board, card: &Card) {
    let scheme = match ui.get_appearance() {
        0 => 0,
        1 => 1,
        3 if clock::daytime(&chrono::Local::now()) => 0,
        3 => 1,
        _ => 2,
    };
    ui.set_scheme(scheme);
    card.set_scheme(scheme);
    let enabled = ui.get_dynamic_colors();
    if enabled {
        let seed = appearance::system_accent();
        let light = appearance::material_colors(seed, false);
        let dark = appearance::material_colors(seed, true);
        for theme in [ui.global::<Theme>(), card.global::<Theme>()] {
            theme.set_light_colors(light.clone());
            theme.set_dark_colors(dark.clone());
        }
    }
    ui.global::<Theme>().set_dynamic(enabled);
    card.global::<Theme>().set_dynamic(enabled);
    acrylic::apply_to_board(ui);
    if card.get_acrylic_active() {
        desktop::recolor_card_acrylic(card.window(), card.global::<Theme>().get_dark());
    }
    card.invoke_repaint_desktop();
}
fn refresh_frost(ui: &Board, card: &Card) {
    refresh_static_frost(ui, card);
    ui.invoke_refresh_live_wallpaper();
}

fn refresh_static_frost(ui: &Board, card: &Card) {
    let request = card.get_frost_request().wrapping_add(1);
    card.set_frost_request(request);
    if !ui.get_frosted_desktop() || !ui.get_desktop_visible() {
        card.set_frost_active(false);
        card.set_frost_image(Default::default());
        card.invoke_repaint_desktop();
        return;
    }
    let Some(area) = desktop::wallpaper_area(card.window()) else {
        return;
    };
    let weak = card.as_weak();
    let path = ui.get_wallpaper_source().to_string();
    let _ = std::thread::Builder::new()
        .name("dayward-wallpaper".into())
        .spawn(move || {
            let bitmap = appearance::frost_bitmap(area, &path);
            let _ = weak.upgrade_in_event_loop(move |card| {
                if card.get_frost_request() != request {
                    return;
                }
                card.set_frost_active(bitmap.is_some());
                card.set_frost_image(
                    bitmap
                        .as_ref()
                        .map(appearance::slint_bitmap)
                        .unwrap_or_default(),
                );
                card.invoke_repaint_desktop();
            });
        });
}

fn refresh_board_frost(ui: &Board) {
    let source = ui.get_wallpaper_source().to_string();
    let label = std::path::Path::new(&source)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("系统壁纸");
    ui.set_wallpaper_label(label.into());
    let request = ui.get_board_frost_request().wrapping_add(1);
    ui.set_board_frost_request(request);
    if !ui.get_frosted_board() || ui.get_board_acrylic_active() {
        ui.set_board_frost_image(Default::default());
        return;
    }
    let weak = ui.as_weak();
    let _ = std::thread::Builder::new()
        .name("dayward-board-frost".into())
        .spawn(move || {
            let bitmap = appearance::board_bitmap(&source);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if ui.get_board_frost_request() == request {
                    ui.set_board_frost_image(appearance::slint_bitmap(&bitmap));
                }
            });
        });
}
fn set_desktop_display(ui: &Board, card: &Card, visible: bool) -> Result<(), String> {
    if visible {
        desktop::preserve_desktop_focus(card.window(), || {
            // Mapping a top-level Slint window can activate it before its styles
            // are applied. Parent the hidden HWND first, then reassert the frame
            // after winit applies its visibility flags.
            if !card.window().is_visible() {
                desktop::attach(card.window())?;
            }
            card.show().map_err(|error| error.to_string())?;
            if let Err(error) =
                desktop::attach(card.window()).and_then(|()| set_card_material(ui, card))
            {
                let _ = card.hide();
                return Err(error);
            }
            Ok(())
        })?;
    } else {
        reset_card_acrylic(ui, card);
        card.hide().map_err(|error| error.to_string())?;
    }
    ui.set_desktop_visible(visible);
    if !ui.invoke_sync_tray() && visible {
        ui.set_message("托盘不可用。点击桌面卡仍可打开看板。".into());
    }
    card.invoke_repaint_desktop();
    refresh_frost(ui, card);
    Ok(())
}
fn sort(s: &mut Store) {
    let now = today();
    s.members.sort_by_key(|m| (m.end < now, m.end, m.id));
}

// A failed write must leave the shared state untouched for the next edit.
fn persist(data: &RefCell<Store>, next: Store) -> std::io::Result<()> {
    store::save(&next)?;
    *data.borrow_mut() = next;
    Ok(())
}

fn message(s: &str) {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            desktop::wide(s).as_ptr(),
            desktop::wide("循日 Dayward").as_ptr(),
            0,
        );
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    run_with_launch(login::Launch::current())
}

fn run_with_launch(launch: login::Launch) -> Result<(), Box<dyn std::error::Error>> {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };
    #[cfg(not(test))]
    let mutex_name = "Local\\Dayward.MemberStore".to_owned();
    #[cfg(test)]
    let mutex_name = format!("Local\\Dayward.MemberStore.Test.{}", std::process::id());
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, desktop::wide(&mutex_name).as_ptr()) };
    if mutex.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    let _instance = unsafe { OwnedHandle::from_raw_handle(mutex) };
    if already_running {
        if launch == login::Launch::Manual && !tray::request_open() {
            message("循日已在运行，请点击托盘图标或桌面卡返回看板。");
        }
        return Ok(());
    }
    let ui = Board::new()?;
    ui.set_build_version(env!("CARGO_PKG_VERSION").into());
    journal::bind(&ui);
    sync_motion(&ui);
    icons::bind(&ui);
    login::bind(&ui);
    ui.set_desktop_limit(store::DESKTOP_LIMIT as i32);
    ui.on_month_length(month_length);
    ui.on_local_date(|| parts(today()));
    let editor = ui.as_weak();
    ui.on_validity_hint(move |_| members::validity_hint(&editor.unwrap()).into());
    ui.on_period_preview(|start, amount, unit| {
        date_from_parts(start)
            .zip(parse_period(&amount, unit))
            .and_then(|(start, period)| period.end(start))
            .map_or_else(
                || "—".into(),
                |end| end.format("%Y-%m-%d").to_string().into(),
            )
    });
    ui.on_readable_tint(appearance::readable_tint);
    let mut s = match store::startup()? {
        store::Startup::Ready(store) => store,
        // Recovery needs an explicit choice. Leave both files untouched until manual launch.
        store::Startup::Recover(_) if launch == login::Launch::Quiet => return Ok(()),
        store::Startup::Recover(recovery) => {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
            };
            let detail = desktop::wide(
                "主存档缺失或无法读取，发现一份可用备份。\n\n是否使用备份恢复？若有损坏的原件，循日会先保留一份。备份之后的改动可能不在备份中。",
            );
            let title = desktop::wide("循日｜恢复会员存档");
            let answer = unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    detail.as_ptr(),
                    title.as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                )
            };
            if answer != IDYES {
                return Ok(());
            }
            let (store, archived) = recovery.restore()?;
            ui.set_message(archived.map_or_else(
                || "已从备份恢复。".into(),
                |file| {
                    format!(
                        "已从备份恢复。损坏原件已保留为 {}。",
                        file.file_name().unwrap().to_string_lossy()
                    )
                    .into()
                },
            ));
            store
        }
    };
    load_preferences(&ui, &s);
    sort(&mut s);
    let data = Rc::new(RefCell::new(s));
    let cards = deck::Cards::new(&ui, &data)?;
    live_wallpaper::bind(&ui, &cards);
    refresh(&ui, &cards.current(), &data.borrow());
    backup::bind(&ui, &cards, &data);
    let settings = ui.as_weak();
    ui.on_open_data_folder(move || {
        let result = (|| -> std::io::Result<()> {
            let path = store::path()?;
            let folder = path.parent().unwrap();
            std::fs::create_dir_all(folder)?;
            std::process::Command::new("explorer.exe")
                .arg(folder)
                .spawn()?;
            Ok(())
        })();
        if let Err(error) = result {
            settings
                .unwrap()
                .set_message(format!("无法打开存档目录：{error}").into());
        }
    });
    let picker = ui.as_weak();
    ui.on_choose_wallpaper(move || {
        let ui = picker.unwrap();
        match desktop::choose_wallpaper(ui.window()) {
            Ok(Some(path)) if appearance::can_load_wallpaper(&path) => {
                ui.set_wallpaper_source(path.into());
                ui.invoke_appearance_changed();
            }
            Ok(Some(_)) => {
                ui.set_message("无法读取这张图片，请选择 PNG、JPEG、BMP 或 WebP。".into())
            }
            Ok(None) => {}
            Err(error) => ui.set_message(error.to_string().into()),
        }
    });
    let picker = ui.as_weak();
    ui.on_reset_wallpaper(move || {
        let ui = picker.unwrap();
        ui.set_wallpaper_source("".into());
        ui.invoke_appearance_changed();
    });
    let w = ui.as_weak();
    let c = cards.clone();
    let d = data.clone();
    ui.on_appearance_changed(move || {
        let u = w.unwrap();
        let mut next = d.borrow().clone();
        next.appearance = u.get_appearance();
        next.dynamic_colors = u.get_dynamic_colors();
        let source_changed = next.wallpaper_source != u.get_wallpaper_source().as_str();
        let board_changed = board_material(&next) != u.get_board_material();
        next.prefer_acrylic_board = u.get_prefer_acrylic_board();
        let desktop_changed = desktop_material(&next) != u.get_desktop_material();
        let live_changed = next.live_wallpaper != u.get_live_wallpaper();
        next.prefer_acrylic_desktop = u.get_desktop_material() == 1;
        next.live_wallpaper = u.get_live_wallpaper();
        next.frosted_board = u.get_frosted_board();
        next.wallpaper_source = u.get_wallpaper_source().to_string();
        next.frosted_desktop = u.get_frosted_desktop();
        if let Err(error) = persist(&d, next) {
            load_preferences(&u, &d.borrow());
            u.set_message(format!("保存外观失败：{error}").into());
            return;
        }
        let card = c.current();
        if desktop_changed {
            card_style::apply(&u, &card, d.borrow().card_style);
        }
        apply_appearance(&u, &card);
        if desktop_changed
            && u.get_desktop_visible()
            && let Err(error) = set_card_material(&u, &card)
        {
            u.set_message(error.into());
        }
        if desktop_changed || source_changed {
            refresh_frost(&u, &card);
        } else if board_changed || live_changed {
            u.invoke_refresh_live_wallpaper();
        }
        if board_changed || source_changed {
            refresh_board_frost(&u);
        }
        if source_changed && u.get_settings_view() {
            u.set_message("".into());
        }
    });
    presentation::bind(&ui);
    let weak = ui.as_weak();
    let stored = data.clone();
    ui.on_open_receipts(move |key| {
        use slint::Model;
        let ui = weak.unwrap();
        let data = stored.borrow();
        if let Some(source) = key.parse().ok().and_then(|id| data.member_index(id).ok())
            && let Some(item) = ui.get_spending_rows().iter().find(|r| r.member_key == key)
        {
            let member = &data.members[source];
            ui.set_bill_item(item);
            ui.set_bill_entries(member.payments.lines());
            ui.set_bill_source(source as i32);
        }
    });
    let weak = ui.as_weak();
    let stored = data.clone();
    ui.on_bill_action(move |key, action| {
        let ui = weak.unwrap();
        let Some(index) = key
            .parse()
            .ok()
            .and_then(|id| stored.borrow().member_index(id).ok())
        else {
            return;
        };
        if action == 0 {
            ui.set_query(Default::default());
            ui.set_picked_date(Default::default());
            ui.set_filter(0);
            ui.invoke_filter_changed();
            ui.set_spending_open(false);
            ui.invoke_pick_member(key);
        } else {
            ui.invoke_edit(index as i32);
            if action == 2 && ui.get_editing() {
                ui.invoke_begin_renewal();
            }
        }
    });
    let selected = Rc::new(Cell::new(None::<u64>));
    let weak = ui.as_weak();
    let sel = selected.clone();
    ui.on_create(move || open_editor(&weak.unwrap(), &sel, None));
    let weak = ui.as_weak();
    ui.on_begin_renewal(move || members::begin_renewal(&weak.unwrap()));
    let weak = ui.as_weak();
    let sel = selected.clone();
    let d = data.clone();
    ui.on_edit(move |i| {
        if let Some(member) = d.borrow().members.get(i as usize) {
            let ui = weak.unwrap();
            open_editor(&ui, &sel, Some(member));
            ui.set_focus_source(i);
        }
    });
    for deleting in [false, true] {
        let weak = ui.as_weak();
        let cw = cards.clone();
        let d = data.clone();
        let sel = selected.clone();
        let action = move || {
            let u = weak.unwrap();
            if !u.get_editing() {
                return;
            }
            let mut next = d.borrow().clone();
            let filter = match apply_editor(&u, &mut next, sel.get(), deleting) {
                Ok(filter) => filter,
                Err(error) => {
                    if u.get_payment_error().is_empty() {
                        u.set_message(error.into());
                    }
                    return;
                }
            };
            // Resolve the edited member by persistent ID across the date sort.
            let before = sel.get().and_then(|id| d.borrow().member_index(id).ok());
            // Capture the displayed number before sorting; the same row index
            // can belong to a different membership after a renewal.
            let previous_days = before
                .and_then(|index| slint::Model::row_data(&u.get_all_rows(), index))
                .map_or(-1, |row| row.days);
            let previous =
                before.and_then(|index| store::ratio(&d.borrow().members[index], today()));
            let saved_id = sel.get().or_else(|| next.members.last().map(|m| m.id));
            next.clear_desktop_if_unselected();
            sort(&mut next);
            let after = saved_id.and_then(|id| next.member_index(id).ok());
            if let Err(e) = persist(&d, next) {
                u.set_message(format!("保存失败：{e}").into());
                return;
            }
            if let Some(filter) = filter {
                u.set_filter(filter);
            }
            u.set_bill_source(-1);
            u.set_query(Default::default());
            u.set_picked_date(Default::default());
            refresh(&u, &cw.current(), &d.borrow());
            if let Some(id) = saved_id.filter(|_| after.is_some()) {
                u.invoke_pick_member(id.to_string().into());
                if u.get_spending_open() {
                    u.invoke_open_receipts(id.to_string().into());
                }
            }
            u.set_departure(before.map_or(-1, |i| i as i32));
            u.set_arrival(after.map_or(-1, |i| i as i32));
            u.set_previous_ratio(previous.unwrap_or(0.));
            u.set_previous_days(previous_days);
            u.set_focus_source(after.map_or_else(
                || {
                    use slint::Model;
                    u.get_rows()
                        .iter()
                        .min_by_key(|row| row.source.abs_diff(u.get_departure()))
                        .map_or(-1, |row| row.source)
                },
                |index| index as i32,
            ));
            u.set_saved(true);
            u.set_editing(false);
            if u.get_renewing() {
                u.set_receipt(format!("已续费至 {}", u.get_renew_preview()).into());
                u.set_renewing(false);
            } else {
                u.set_receipt(if deleting { "已删除" } else { "已保存" }.into());
            }
            u.set_message("".into());
            u.invoke_check_reminders();
        };
        if deleting {
            ui.on_erase(action)
        } else {
            ui.on_commit(action)
        }
    }
    let weak = ui.as_weak();
    let cw = cards.clone();
    let d = data.clone();
    ui.on_desktop_select(move |index, pinned| {
        let u = weak.unwrap();
        let c = cw.current();
        let mut next = d.borrow().clone();
        let Some(member) = next.members.get(index as usize) else {
            return;
        };
        if member.pinned == pinned {
            return;
        }
        if let Err(error) = next.check_pin(Some(index as usize), pinned) {
            refresh(&u, &c, &next);
            u.set_message(error.into());
            return;
        }
        next.members[index as usize].pinned = pinned;
        next.clear_desktop_if_unselected();
        if let Err(error) = persist(&d, next) {
            refresh(&u, &c, &d.borrow());
            u.set_message(format!("保存失败：{error}").into());
            return;
        }
        refresh(&u, &c, &d.borrow());
        u.set_message("".into());
    });
    let weak = ui.as_weak();
    let cw = cards.clone();
    let preferences = data.clone();
    ui.on_desktop(move || {
        let u = weak.unwrap();
        let visible = !u.get_desktop_visible();
        if visible && u.get_desktop_count() == 0 {
            return;
        }
        let result = if visible {
            cw.show(&u)
        } else {
            set_desktop_display(&u, &cw.current(), false)
        };
        if let Err(error) = result {
            u.set_message(error.into());
            return;
        }
        let mut next = preferences.borrow().clone();
        next.desktop_enabled = visible;
        if let Err(error) = persist(&preferences, next) {
            u.set_message(format!("仅本次生效，保存桌面卡设置失败：{error}").into());
            return;
        }
        u.set_message(
            if visible {
                "关闭主窗口后仍可在桌面查看。"
            } else {
                ""
            }
            .into(),
        );
    });
    let weak = ui.as_weak();
    let cw = cards.clone();
    let clock = {
        let weak = ui.as_weak();
        let cw = cards.clone();
        let state = data.clone();
        let last_day = Cell::new(today());
        clock::Clock::start(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let card = cw.current();
            if ui.get_appearance() == 3 || ui.get_dynamic_colors() {
                apply_appearance(&ui, &card);
            }
            let now = today();
            if last_day.replace(now) != now {
                let mut state = state.borrow_mut();
                sort(&mut state);
                refresh(&ui, &card, &state);
            }
            // Reminder checks sync their own tray. Also repair desktop-only
            // and quiet sessions after resume, even without a shell broadcast.
            if !ui.get_reminders_enabled()
                && (ui.get_desktop_visible() || !ui.window().is_visible())
            {
                ui.invoke_sync_tray();
            }
            ui.invoke_check_reminders();
        })
    };
    let clock_events = clock.clone();
    let tray_failed = Rc::new(Cell::new(false));
    let needs_retry = tray_failed.clone();
    let layout_timer = slint::Timer::default();
    let tray = tray::Tray::new(move |action| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let card = cw.current();
        match action {
            tray::Action::Resume => {
                // Explorer may have lost our child HWND without TaskbarCreated.
                if ui.get_desktop_visible() && !desktop::window_alive(card.window()) {
                    cw.shell_changed(&ui);
                }
                sync_motion(&ui);
                clock_events.changed();
                if needs_retry.get() {
                    cw.retry_tray(&ui);
                }
            }
            tray::Action::ClockChanged => {
                sync_motion(&ui);
                clock_events.changed();
            }
            tray::Action::WorkAreaChanged if ui.get_desktop_visible() => {
                // Coalesce hot-plug, DPI and taskbar broadcasts as Windows settles.
                let board = ui.as_weak();
                let decks = cw.clone();
                layout_timer.start(
                    slint::TimerMode::SingleShot,
                    std::time::Duration::from_millis(120),
                    move || {
                        let Some(ui) = board.upgrade() else {
                            return;
                        };
                        let card = decks.current();
                        if ui.get_desktop_visible() && desktop::window_alive(card.window()) {
                            card.invoke_restore_position();
                            refresh_frost(&ui, &card);
                        }
                    },
                );
            }
            tray::Action::WorkAreaChanged => {}
            tray::Action::WallpaperChanged if ui.get_wallpaper_source().is_empty() => {
                refresh_board_frost(&ui);
                refresh_frost(&ui, &card);
            }
            tray::Action::WallpaperChanged => {}
            tray::Action::Open => card.invoke_manage(),
            tray::Action::Restore => cw.shell_changed(&ui),
            tray::Action::Reminder => {
                if !ui.get_editing() {
                    ui.set_desktop_view(false);
                    ui.set_settings_view(false);
                    ui.set_spending_open(false);
                    ui.set_picked_date(Default::default());
                    ui.set_query(Default::default());
                    ui.set_filter(1);
                    filter_rows(&ui);
                }
                card.invoke_manage();
            }
            tray::Action::Hide if ui.get_desktop_visible() => {
                ui.invoke_desktop();
                if !ui.window().is_visible()
                    && !ui.get_desktop_visible()
                    && !ui.get_reminders_enabled()
                {
                    let _ = slint::quit_event_loop();
                }
            }
            tray::Action::Hide => {}
            tray::Action::Exit => {
                let _ = slint::quit_event_loop();
            }
        }
    })
    .ok()
    .map(Rc::new);
    let tray_sync = tray.clone();
    let weak = ui.as_weak();
    const TRAY_UNAVAILABLE: &str = "系统托盘不可用，请稍后重试，或关闭到期提醒后退出。";
    ui.on_sync_tray(move || {
        let ui = weak.unwrap();
        let synced = tray_sync.as_ref().is_some_and(|tray| {
            tray.sync(
                ui.get_desktop_visible(),
                ui.get_reminders_enabled() || !ui.window().is_visible(),
            )
        });
        tray_failed.set(!synced);
        if synced && ui.get_message() == TRAY_UNAVAILABLE {
            ui.set_message("".into());
        }
        synced
    });
    reminders::bind(&ui, &data, tray.clone());
    #[cfg(test)]
    native_tests::schedule(
        &ui,
        &cards,
        tray.clone().expect("tray available"),
        &data.borrow(),
        launch,
    );
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            if !ui.get_desktop_visible() && !ui.get_reminders_enabled() {
                let _ = slint::quit_event_loop();
            } else if !ui.invoke_sync_tray() && !ui.get_desktop_visible() {
                // Do not silently exit and stop reminders, or leave a process
                // with no visible way back to the board.
                ui.set_message(TRAY_UNAVAILABLE.into());
                return slint::CloseRequestResponse::KeepWindowShown;
            }
        }
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_refresh_live_wallpaper();
            }
        });
        slint::CloseRequestResponse::HideWindow
    });
    if launch == login::Launch::Quiet {
        ensure_tray(&ui, 5);
    } else {
        ui.show()?;
    }
    let startup = ui.as_weak();
    let desktop_startup = cards.clone();
    let preferences = data.clone();
    slint::Timer::single_shot(std::time::Duration::from_millis(70), move || {
        if let Some(ui) = startup.upgrade() {
            if ui.window().is_visible() {
                acrylic::apply_to_board(&ui);
                refresh_board_frost(&ui);
            }
            ui.invoke_refresh_live_wallpaper();
            #[cfg(test)]
            if std::env::var_os("DAYWARD_RUN_ACRYLIC_TEST").is_some()
                && store::path().is_ok_and(|path| !path.exists())
            {
                acrylic::verify_composited_board(&ui);
            }
            ui.set_started(true);
            restore_cards(
                &ui,
                &desktop_startup,
                &preferences,
                if launch == login::Launch::Manual {
                    0
                } else {
                    5
                },
            );
            ui.invoke_check_reminders();
        }
    });
    let result = slint::run_event_loop_until_quit();
    if let Some(tray) = tray {
        tray.retire();
    }
    result?;
    Ok(())
}
// The shell may still be creating the notification area and desktop during logon.
fn ensure_tray(ui: &Board, remaining: u8) {
    if ui.window().is_visible() || ui.invoke_sync_tray() {
        return;
    }
    if remaining == 0 {
        if !ui.get_desktop_visible() && ui.show().is_err() {
            let _ = slint::quit_event_loop();
        }
        ui.set_message("托盘暂不可用，请稍后重新打开循日。".into());
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade() {
            ensure_tray(&ui, remaining - 1);
        }
    });
}

fn restore_cards(ui: &Board, cards: &Rc<deck::Cards>, data: &Rc<RefCell<Store>>, remaining: u8) {
    if !data.borrow().desktop_enabled || ui.get_desktop_count() == 0 || ui.get_desktop_visible() {
        return;
    }
    let Err(error) = cards.show(ui) else {
        return;
    };
    if remaining == 0 {
        ui.set_message(format!("未能恢复桌面卡：{error}").into());
        return;
    }
    let (ui, cards, data) = (ui.as_weak(), cards.clone(), data.clone());
    slint::Timer::single_shot(std::time::Duration::from_secs(2), move || {
        if let Some(ui) = ui.upgrade() {
            restore_cards(&ui, &cards, &data, remaining - 1);
        }
    });
}

fn main() {
    if let Err(e) = run()
        && login::Launch::current() != login::Launch::Quiet
    {
        message(&format!("启动失败：{e}"));
    }
}
