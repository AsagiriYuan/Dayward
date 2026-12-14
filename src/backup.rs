//! Portable JSON omits machine-specific settings. No writes while previewing.
use crate::{
    Board, ImportRow, apply_appearance, card_style,
    deck::Cards,
    desktop, icons, refresh,
    reminders::Settings,
    sort,
    store::{self, CardStyle, DESKTOP_LIMIT, Member, Store},
};
use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

use store::MAX_BYTES;
mod merge;
use merge::Revision;
const FORMAT: &str = "Dayward";
#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize)]
struct Backup {
    #[serde(default)]
    format: Option<String>,
    version: u32,
    #[serde(default)]
    exported_at: Option<String>,
    members: Vec<Member>,
    #[serde(default)]
    appearance: Option<i32>,
    #[serde(default)]
    dynamic_colors: Option<bool>,
    #[serde(default)]
    card_style: Option<CardStyle>,
    #[serde(default)]
    reminders: Option<Settings>,
}

impl Backup {
    fn from_store(state: &Store) -> Self {
        Self {
            format: Some(FORMAT.into()),
            version: state.version,
            exported_at: Some(Local::now().to_rfc3339()),
            members: state.members.clone(),
            appearance: Some(state.appearance),
            dynamic_colors: Some(state.dynamic_colors),
            card_style: Some(state.card_style),
            reminders: Some(state.reminders),
        }
    }

    fn validate(&self) -> io::Result<()> {
        if !(1..=store::PAYMENT_VERSION).contains(&self.version)
            || self.format.as_deref().is_some_and(|s| s != FORMAT)
        {
            return Err(io::Error::other("不支持此备份格式或版本"));
        }
        if self.members.iter().filter(|m| m.pinned).count() > DESKTOP_LIMIT {
            return Err(io::Error::other("备份中的桌面卡超过三张"));
        }
        if self.appearance.is_some_and(|v| !(0..=3).contains(&v))
            || self.card_style.is_some_and(|s| {
                !(0..=2).contains(&s.size) || s.transparency.is_some_and(|a| !(0..=30).contains(&a))
            })
            || self
                .reminders
                .is_some_and(|s| !(0..=2).contains(&s.quiet) || !s.days.contains(&true))
        {
            return Err(io::Error::other("备份中的外观或提醒设置无效"));
        }
        let mut ids = HashSet::new();
        let mut uids = HashSet::new();
        for (i, m) in self.members.iter().enumerate() {
            let invalid = |why: &str| io::Error::other(format!("第 {} 条记录{why}", i + 1));
            if !ids.insert(m.id)
                || m.id == u64::MAX
                || m.uid.is_some_and(|id| id.is_nil() || !uids.insert(id))
            {
                return Err(invalid("编号无效或重复"));
            }
            if m.name.trim().is_empty() {
                return Err(invalid("缺少会员名称"));
            }
            if let Some(platform) = &m.platform
                && (!m.icon.is_empty() || platform.badge().is_err())
            {
                return Err(invalid("的自定义平台或图标无效"));
            }
            if !(1900..=9999).contains(&m.end.year())
                || m.start.is_some_and(|s| s.year() < 1900 || s > m.end)
                || m.period
                    .is_some_and(|p| m.start.and_then(|s| p.end(s)) != Some(m.end))
            {
                return Err(invalid("的日期或周期不一致"));
            }
        }
        Ok(())
    }
}

fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("备份文件超过 64 MiB"));
    }
    Ok(bytes)
}

fn encode(state: &Store) -> io::Result<Vec<u8>> {
    let backup = Backup::from_store(state);
    backup.validate()?;
    let bytes = serde_json::to_vec(&backup)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("备份文件超过 64 MiB"));
    }
    Ok(bytes)
}

fn export(state: &Store, path: &Path) -> io::Result<()> {
    write_new(path, &encode(state)?)
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("无效的备份位置"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if fs::read(tmp.path())? != bytes {
        return Err(io::Error::other("备份校验失败"));
    }
    tmp.persist_noclobber(path)
        .map_err(|e| match e.error.kind() {
            io::ErrorKind::AlreadyExists => io::Error::other("文件已存在，请换一个文件名"),
            _ => e.error,
        })?;
    Ok(())
}

struct Preview {
    source: PathBuf,
    bytes: Vec<u8>,
    original: Option<Vec<u8>>,
    backup: Backup,
    // Each duplicate consumes exactly one existing match. Accounts with identical
    // names and dates in a backup are preserved when migrating to an empty PC.
    additions: Vec<Option<bool>>,
    changes: Vec<Option<Revision>>,
}

impl Preview {
    fn load(source: PathBuf, state: &Store, main: &Path) -> io::Result<Self> {
        let bytes = read_file(&source)?;
        let backup: Backup =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .map_err(|_| io::Error::other("无法识别此文件，请选择循日的 JSON 或 BAK 存档"))?;
        backup.validate()?;
        let matched = merge::matches(&state.members, &backup.members);
        let changes = backup
            .members
            .iter()
            .zip(&matched)
            .map(|(row, local)| local.and_then(|m| Revision::plan(m, row)))
            .collect();
        let mut slots =
            DESKTOP_LIMIT.saturating_sub(state.members.iter().filter(|m| m.pinned).count());
        let additions = backup
            .members
            .iter()
            .zip(matched)
            .map(|(m, local)| {
                if local.is_some() {
                    return None;
                }
                let pin = m.pinned && slots > 0;
                if pin {
                    slots -= 1;
                }
                Some(pin)
            })
            .collect();
        Ok(Self {
            source,
            bytes,
            original: store::read_optional(main)?,
            backup,
            additions,
            changes,
        })
    }

    fn refresh_rows(&self, ui: &Board) {
        let rows = self
            .backup
            .members
            .iter()
            .zip(&self.additions)
            .zip(&self.changes)
            .map(|((m, add), change)| ImportRow {
                selectable: change.is_some(),
                selected: change.as_ref().is_some_and(|c| c.selected),
                comparison: change
                    .as_ref()
                    .map(|c| format!("¥ {} → ¥ {}", c.before, c.proposed.amount()).into())
                    .unwrap_or_default(),
                label: m.name.as_str().into(),
                badge: icons::for_member(m),
                date: m.end.to_string().into(),
                paid: if m.payments.is_empty() {
                    Default::default()
                } else {
                    m.payments.amount().into()
                },
                pinned: m.pinned,
                note: match add {
                    None if let Some(c) = change => {
                        if c.conflict {
                            "采用备份金额"
                        } else {
                            "补充消费"
                        }
                    }
                    None => "已存在",
                    Some(true) => "新增 · 桌面卡",
                    Some(false) if m.pinned => "新增 · 卡位已满",
                    Some(false) => "新增",
                }
                .into(),
            })
            .collect::<Vec<_>>();
        ui.set_import_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_payment_count(self.changes.iter().flatten().filter(|c| c.selected).count() as i32);
    }

    fn show(&self, ui: &Board) {
        self.refresh_rows(ui);
        ui.set_backup_name(
            self.source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
        );
        ui.set_add_count(self.additions.iter().flatten().count() as i32);
        ui.set_replace_all(false);
        ui.set_restore_settings(false);
        ui.set_has_preferences(
            self.backup.appearance.is_some()
                || self.backup.card_style.is_some()
                || self.backup.dynamic_colors.is_some()
                || self.backup.reminders.is_some(),
        );
        ui.set_importing(true);
    }

    fn restore(
        &self,
        state: &Store,
        main: &Path,
        replace: bool,
        settings: bool,
    ) -> io::Result<Store> {
        if read_file(&self.source)? != self.bytes || store::read_optional(main)? != self.original {
            return Err(io::Error::other(
                "预览后备份或本地存档已变化，请重新选择文件",
            ));
        }
        let mut next = state.clone();
        if replace {
            next.members.clone_from(&self.backup.members);
            if settings {
                next.appearance = self.backup.appearance.unwrap_or(next.appearance);
                next.dynamic_colors = self.backup.dynamic_colors.unwrap_or(next.dynamic_colors);
                next.card_style = self.backup.card_style.unwrap_or(next.card_style);
                next.reminders = self.backup.reminders.unwrap_or(next.reminders);
            }
        } else {
            let mut id = next.members.iter().map(|m| m.id).max().unwrap_or(0);
            for (member, pinned) in self.backup.members.iter().zip(&self.additions) {
                if let Some(pin) = pinned {
                    id = id
                        .checked_add(1)
                        .ok_or_else(|| io::Error::other("会员编号已用尽"))?;
                    let mut added = member.clone();
                    added.id = id;
                    added.pinned = *pin;
                    next.members.push(added);
                }
            }
            let mut changed = false;
            for change in self.changes.iter().flatten().filter(|c| c.selected) {
                let index = next
                    .member_index(change.local_id)
                    .map_err(io::Error::other)?;
                next.members[index].payments.clone_from(&change.proposed);
                if next.members[index].uid.is_none() {
                    next.members[index].uid = change.incoming_uid;
                }
                changed = true;
            }
            if state.members.len() == next.members.len() && !changed {
                return Err(io::Error::other("没有需要补充的会员或消费"));
            }
        }
        next.protect_payments();
        next.clear_desktop_if_unselected();
        // A combined data set must still fit into a future portable backup.
        encode(&next)?;
        sort(&mut next);
        let folder = main.with_file_name("backups");
        fs::create_dir_all(&folder)?;
        let stamp = Local::now().format("%Y%m%d-%H%M%S-%9f").to_string();
        let copy = folder.join(format!("Dayward-before-{stamp}.json"));
        match encode(state) {
            Ok(bytes) => write_new(&copy, &bytes),
            Err(_) if let Some(original) = &self.original => write_new(&copy, original),
            Err(error) => Err(error),
        }
        .map_err(|e| io::Error::other(format!("无法保存恢复前备份，操作已取消：{e}")))?;
        // Saving rotates the live .bak. Keep the exact input, including skipped rows.
        if let Ok(live) = main.with_extension("bak").canonicalize()
            && self.source.canonicalize()? == live
        {
            write_new(
                &folder.join(format!("Dayward-source-{stamp}.bak")),
                &self.bytes,
            )?;
        }
        store::save_at(main, &next)?;
        Ok(next)
    }
}

fn choose(ui: &Board, save: bool) -> io::Result<Option<PathBuf>> {
    #[cfg(test)]
    if let Some(path) = TEST_FILE.take() {
        return Ok(Some(path));
    }
    if save {
        let suggested = format!("Dayward-{}.json", Local::now().format("%Y%m%d-%H%M%S"));
        desktop::choose_file(
            ui.window(),
            "导出循日备份",
            "循日备份 (*.json)\0*.json\0",
            Some(&suggested),
        )
    } else {
        desktop::choose_file(
            ui.window(),
            "选择循日备份",
            "循日备份与存档 (*.json; *.bak)\0*.json;*.bak\0",
            None,
        )
    }
}

#[cfg(test)]
thread_local! { pub static TEST_FILE:std::cell::Cell<Option<PathBuf>>=const {std::cell::Cell::new(None)}; }

pub fn bind(ui: &Board, cards: &Rc<Cards>, data: &Rc<RefCell<Store>>) {
    let pending = Rc::new(RefCell::new(None::<Preview>));
    let weak = ui.as_weak();
    let staged = pending.clone();
    ui.on_toggle_payment(move |index| {
        let ui = weak.unwrap();
        if ui.get_replace_all() {
            return;
        }
        let mut pending = staged.borrow_mut();
        if let Some(preview) = pending.as_mut()
            && let Some(Some(change)) = preview.changes.get_mut(index as usize)
        {
            change.selected = !change.selected;
            let rows = ui.get_import_rows();
            if let Some(mut row) = rows.row_data(index as usize) {
                row.selected = change.selected;
                rows.set_row_data(index as usize, row);
            }
            ui.set_payment_count(ui.get_payment_count() + if change.selected { 1 } else { -1 });
        }
    });
    let weak = ui.as_weak();
    let staged = pending.clone();
    ui.on_cancel_import(move || {
        staged.borrow_mut().take();
        let ui = weak.unwrap();
        ui.set_importing(false);
        ui.set_import_rows(ModelRc::default());
        ui.set_message("".into());
    });
    let weak = ui.as_weak();
    let state = data.clone();
    let staged = pending.clone();
    ui.on_backup_file(move |save| {
        let ui = weak.unwrap();
        ui.invoke_cancel_import();
        let result = (|| -> io::Result<()> {
            let Some(path) = choose(&ui, save)? else {
                return Ok(());
            };
            if save {
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                {
                    return Err(io::Error::other("请使用 .json 扩展名"));
                }
                if path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("members.json"))
                    && path.parent().and_then(|p| p.canonicalize().ok())
                        == store::path()?.parent().and_then(|p| p.canonicalize().ok())
                {
                    return Err(io::Error::other("请选择存档文件以外的位置"));
                }
                export(&state.borrow(), &path)?;
                ui.set_message(
                    format!(
                        "已导出 {} 项会员 · {}",
                        state.borrow().members.len(),
                        path.file_name().unwrap_or_default().to_string_lossy()
                    )
                    .into(),
                );
            } else {
                let preview = Preview::load(path, &state.borrow(), &store::path()?)?;
                preview.show(&ui);
                *staged.borrow_mut() = Some(preview);
            }
            Ok(())
        })();
        if let Err(e) = result {
            ui.set_message(format!("备份操作失败：{e}").into());
        }
    });
    let weak = ui.as_weak();
    let deck = cards.clone();
    let state = data.clone();
    ui.on_apply_import(move || {
        let ui = weak.unwrap();
        if !ui.get_settings_view() || !ui.get_backup_view() || !ui.get_importing() {
            return;
        }
        let replace = ui.get_replace_all();
        let settings = replace && ui.get_restore_settings();
        let result = {
            let guard = pending.borrow();
            let Some(preview) = guard.as_ref() else {
                return;
            };
            store::path().and_then(|p| preview.restore(&state.borrow(), &p, replace, settings))
        };
        let next = match result {
            Ok(next) => next,
            Err(e) => {
                ui.set_message(format!("未导入：{e}").into());
                return;
            }
        };
        let card = deck.current();
        *state.borrow_mut() = next;
        ui.invoke_cancel_import();
        ui.set_filter(0);
        ui.set_picked_date(Default::default());
        ui.set_show_expired(false);
        {
            let saved = state.borrow();
            if settings {
                ui.set_appearance(saved.appearance);
                ui.set_dynamic_colors(saved.dynamic_colors);
                saved.reminders.apply(&ui);
                card_style::apply(&ui, &card, saved.card_style);
                apply_appearance(&ui, &card);
                if ui.get_desktop_visible() {
                    card_style::after_resize(&ui, &card);
                }
            }
            ui.set_message(
                format!(
                    "已导入，现有 {} 项。原数据已保存在存档目录的 backups 文件夹。",
                    saved.members.len()
                )
                .into(),
            );
            refresh(&ui, &card, &saved);
        }
        ui.invoke_sync_tray();
        ui.invoke_check_reminders();
    });
}
