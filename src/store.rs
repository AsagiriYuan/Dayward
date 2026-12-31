pub use crate::domain::{Period, Unit};
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

pub const DESKTOP_LIMIT: usize = 3;
pub const PAYMENT_VERSION: u32 = 3;
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct Member {
    pub id: u64,
    // The local numeric id can change on import. This identity travels with the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<uuid::Uuid>,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<crate::icons::Platform>,
    pub end: NaiveDate,
    pub start: Option<NaiveDate>,
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reminded_days: Vec<u8>,
    #[serde(default, skip_serializing_if = "crate::spending::Payments::is_empty")]
    pub payments: crate::spending::Payments,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardStyle {
    pub size: i32,
    pub compact: bool,
    pub transparency: Option<i32>,
}

impl Default for CardStyle {
    fn default() -> Self {
        Self {
            size: 1,
            compact: false,
            transparency: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Store {
    // Each clone is a draft based on a specific disk revision. Never serialize it.
    #[serde(skip)]
    revision: Cell<Option<[u8; 32]>>,
    pub version: u32,
    pub members: Vec<Member>,
    #[serde(default = "default_appearance")]
    pub appearance: i32,
    #[serde(default)]
    pub desktop_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_position: Option<crate::placement::Position>,
    #[serde(default)]
    pub desktop_locked: bool,
    #[serde(default)]
    pub card_style: CardStyle,
    #[serde(default)]
    pub reminders: crate::reminders::Settings,
    #[serde(default)]
    pub dynamic_colors: bool,
    #[serde(default)]
    pub prefer_acrylic_desktop: bool,
    #[serde(default)]
    pub prefer_acrylic_board: bool,
}
fn fingerprint(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl Store {
    fn validate_ids(&self) -> io::Result<()> {
        let mut local_ids = std::collections::HashSet::new();
        if self.members.iter().any(|m| !local_ids.insert(m.id)) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "会员编号重复"));
        }
        let mut seen = std::collections::HashSet::new();
        if self
            .members
            .iter()
            .filter_map(|m| m.uid)
            .any(|id| id.is_nil() || !seen.insert(id))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "会员标识无效或重复",
            ));
        }
        Ok(())
    }
    pub(crate) fn checked_original(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let original = read_optional(path)?;
        if self.revision.get() != original.as_deref().map(fingerprint) {
            return Err(io::Error::other(
                "主存档已更改或移走，未覆盖文件。请先记下修改，再重新打开循日。",
            ));
        }
        Ok(original)
    }

    // Older clients ignore unknown member fields. Prevent them from dropping payments on save.
    pub fn protect_payments(&mut self) {
        for member in &mut self.members {
            if !member.payments.is_empty() {
                member.uid.get_or_insert_with(uuid::Uuid::new_v4);
                self.version = PAYMENT_VERSION;
            }
        }
    }

    pub fn member_index(&self, id: u64) -> Result<usize, &'static str> {
        let mut matches = self.members.iter().enumerate().filter(|(_, m)| m.id == id);
        let (index, _) = matches.next().ok_or("会员已不存在，请重新打开看板")?;
        if matches.next().is_some() {
            return Err("存档中有重复的会员编号，已取消本次操作以保留原记录");
        }
        Ok(index)
    }

    pub fn next_id(&self) -> Result<u64, &'static str> {
        self.members
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("会员编号已用尽，无法新增会员")
    }

    pub fn check_pin(&self, index: Option<usize>, pinned: bool) -> Result<(), &'static str> {
        if pinned
            && !index.is_some_and(|i| self.members[i].pinned)
            && self.members.iter().filter(|m| m.pinned).count() >= DESKTOP_LIMIT
        {
            return Err("桌面卡已选满，请先取消一项。");
        }
        Ok(())
    }

    pub fn clear_desktop_if_unselected(&mut self) {
        if !self.members.iter().any(|member| member.pinned) {
            self.desktop_enabled = false;
        }
    }
}
fn default_appearance() -> i32 {
    2
}
pub fn today() -> NaiveDate {
    crate::clock::now().date_naive()
}
#[cfg(test)]
pub static TEST_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(test)]
pub fn path() -> io::Result<PathBuf> {
    TEST_PATH
        .get()
        .cloned()
        .ok_or_else(|| io::Error::other("测试存档尚未初始化"))
}

#[cfg(not(test))]
pub fn path() -> io::Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("缺少 LOCALAPPDATA"))?,
    )
    .join("Dayward")
    .join("members.json"))
}
pub enum Startup {
    Ready(Store),
    Recover(Recovery),
}

pub struct Recovery {
    path: PathBuf,
    damaged: Option<Vec<u8>>,
    backup: Vec<u8>,
    store: Store,
}

impl Recovery {
    pub fn restore(self) -> io::Result<(Store, Option<PathBuf>)> {
        // Flush both copies before publishing either file. A disk-full failure
        // must not leave a truncated members.corrupt-* archive.
        let primary = stage(&self.path, |file| file.write_all(&self.backup))?;
        let archive = self
            .damaged
            .as_ref()
            .map(|bytes| stage(&self.path, |file| file.write_all(bytes)))
            .transpose()?;
        self.commit(primary, archive)
    }

    fn commit(
        self,
        primary: tempfile::TempPath,
        archive: Option<tempfile::TempPath>,
    ) -> io::Result<(Store, Option<PathBuf>)> {
        // Confirmation and staging may both take time. Check the primary last.
        if read_bounded(&self.path.with_extension("bak"))? != self.backup
            || read_optional(&self.path)? != self.damaged
        {
            return Err(io::Error::other(
                "主存档或备份在恢复期间发生变化，请重新打开循日。",
            ));
        }
        let archived = if let Some(copy) = archive {
            let timestamp = Local::now().format("%Y%m%d-%H%M%S-%3f");
            let archived = self
                .path
                .with_file_name(format!("members.corrupt-{timestamp}.json"));
            copy.persist_noclobber(&archived).map_err(|e| e.error)?;
            replace(&primary, &self.path)?;
            Some(archived)
        } else {
            primary.persist_noclobber(&self.path).map_err(|e| e.error)?;
            None
        };
        Ok((self.store, archived))
    }
}

pub(crate) fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let too_large = || io::Error::other("存档或备份超过 64 MiB，请检查文件。原文件已保留。");
    if file.metadata()?.len() > MAX_BYTES {
        return Err(too_large());
    }
    // Bound the actual read as well: another writer can extend the file.
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

pub(crate) fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match read_bounded(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn decode(bytes: &[u8]) -> io::Result<Store> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
    let header: Version = serde_json::from_slice(bytes).map_err(invalid)?;
    if !(1..=PAYMENT_VERSION).contains(&header.version) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "存档版本 {} 不受支持。请使用兼容版本打开，原文件已保留。",
                header.version
            ),
        ));
    }
    let mut state: Store = serde_json::from_slice(bytes).map_err(invalid)?;
    state.validate_ids()?;
    // Do not mint a different member ID on every read of an unsaved v2 file.
    if state.members.iter().any(|m| !m.payments.is_empty()) {
        state.version = PAYMENT_VERSION;
    }
    state.revision.set(Some(fingerprint(bytes)));
    Ok(state)
}

pub fn startup() -> io::Result<Startup> {
    startup_at(path()?)
}

fn startup_at(path: PathBuf) -> io::Result<Startup> {
    let damaged = read_optional(&path)?;
    if let Some(bytes) = &damaged {
        match decode(bytes) {
            Ok(store) => return Ok(Startup::Ready(store)),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
            Err(error) => return Err(error),
        }
    }

    let backup = read_optional(&path.with_extension("bak"))?;
    if damaged.is_none() && backup.is_none() {
        return Ok(Startup::Ready(Store {
            revision: Cell::new(None),
            version: 1,
            members: vec![],
            appearance: default_appearance(),
            desktop_enabled: false,
            desktop_position: None,
            desktop_locked: false,
            card_style: CardStyle::default(),
            reminders: Default::default(),
            dynamic_colors: false,
            prefer_acrylic_desktop: false,
            prefer_acrylic_board: false,
        }));
    }
    let backup = backup.ok_or_else(|| {
        io::Error::other(format!(
            "主存档无法读取，且没有备份。原文件已保留：{}",
            path.display()
        ))
    })?;
    let store = decode(&backup).map_err(|error| {
        io::Error::other(format!(
            "没有可恢复的备份，原文件已保留。\n{}\n{error}",
            path.display()
        ))
    })?;
    Ok(Startup::Recover(Recovery {
        path,
        damaged,
        backup,
        store,
    }))
}

#[cfg(test)]
pub fn load() -> io::Result<Store> {
    match startup()? {
        Startup::Ready(store) => Ok(store),
        Startup::Recover(_) => Err(io::Error::other("需要确认恢复")),
    }
}

pub fn save(store: &Store) -> io::Result<()> {
    save_at(&path()?, store)
}

pub(crate) fn save_at(dest: &Path, store: &Store) -> io::Result<()> {
    fs::create_dir_all(dest.parent().unwrap())?;
    store.validate_ids()?;
    let next = serde_json::to_vec(store)?;
    if next.len() as u64 > MAX_BYTES {
        return Err(io::Error::other(
            "存档超过 64 MiB，请减少自定义图片或会员后再保存。",
        ));
    }
    let previous = store.checked_original(dest)?;
    if previous.as_ref() == Some(&next) {
        return Ok(());
    }
    // Flush the new primary before rotating any recovery file.
    let staged = stage(dest, |file| file.write_all(&next))?;
    if let Some(previous) = previous {
        let backup = dest.with_extension("bak");
        // Stage the previous primary and keep the last distinct backup recoverable
        // even if Windows refuses to replace the primary after rotation.
        let rotation = stage(&backup, |file| file.write_all(&previous))?;
        let rollback = match read_optional(&backup)? {
            Some(old) if old != previous => Some(stage(&backup, |file| file.write_all(&old))?),
            _ => None,
        };
        if read_optional(dest)?.as_ref() != Some(&previous) {
            return Err(io::Error::other("写入期间主存档已变化，操作已取消。"));
        }
        replace(&rotation, &backup)?;
        if let Err(error) = replace(&staged, dest) {
            if let Some(old) = rollback
                && (read_optional(&backup).ok().flatten().as_ref() != Some(&previous)
                    || replace(&old, &backup).is_err())
            {
                let path = old.keep().map_err(io::Error::other)?;
                return Err(io::Error::other(format!(
                    "保存失败，旧备份另存为 {}：{error}",
                    path.display()
                )));
            }
            return Err(error);
        }
    } else {
        // Do not overwrite a file created by another writer after first launch.
        staged.persist_noclobber(dest).map_err(|e| e.error)?;
    }
    store.revision.set(Some(fingerprint(&next)));
    Ok(())
}

fn stage(
    dest: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<tempfile::TempPath> {
    // A stale or locked .tmp must never be truncated. Keep the staging file
    // beside the destination so replacement is atomic on the same volume.
    let mut file = tempfile::Builder::new()
        .prefix(".dayward-")
        .tempfile_in(dest.parent().unwrap())?;
    write(file.as_file_mut())?;
    file.as_file().sync_all()?;
    Ok(file.into_temp_path())
}

fn replace(tmp: &Path, dest: &Path) -> io::Result<()> {
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    if unsafe {
        MoveFileExW(
            wide(tmp).as_ptr(),
            wide(dest).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub fn countdown(days: i32) -> String {
    match days {
        0 => "今天到期".into(),
        d if d < 0 => format!("已到期 {} 天", -d),
        d => format!("还剩 {d} 天"),
    }
}
pub fn ratio(m: &Member, now: NaiveDate) -> Option<f32> {
    crate::domain::remaining_ratio(m.start, m.end, now)
}
#[cfg(test)]
mod tests {
    use super::*;

    const PAID: &[u8] = include_bytes!("../tests/fixtures/format-3.json");

    #[test]
    fn retired_material_falls_back_to_solid_without_rewriting_acrylic() {
        let mut legacy = serde_json::json!({
            "version": 3, "members": [], "frosted_board": true,
            "frosted_desktop": true, "live_wallpaper": true,
            "wallpaper_source": "private.png", "prefer_acrylic_board": false,
            "prefer_acrylic_desktop": false
        });
        for board in [false, true] {
            for desktop in [false, true] {
                legacy["prefer_acrylic_board"] = board.into();
                legacy["prefer_acrylic_desktop"] = desktop.into();
                let store: Store = serde_json::from_value(legacy.clone()).unwrap();
                assert_eq!(crate::board_material(&store), i32::from(board));
                assert_eq!(crate::desktop_material(&store), i32::from(desktop));
                let saved = serde_json::to_value(store).unwrap();
                for key in [
                    "frosted_board",
                    "frosted_desktop",
                    "live_wallpaper",
                    "wallpaper_source",
                ] {
                    assert!(saved.get(key).is_none());
                }
            }
        }
    }

    #[test]
    fn paid_profile_preserves_history_and_settings_across_retries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        let backup = path.with_extension("bak");
        fs::write(&path, PAID).unwrap();
        let Startup::Ready(mut state) = startup_at(path.clone()).unwrap() else {
            panic!()
        };
        assert_eq!(fs::read(&path).unwrap(), PAID);
        assert!(!backup.exists());
        assert_eq!(state.members[0].payments.amount(), "28.89");
        assert_eq!(state.members[0].payments.count(), 3);
        let mut expected = serde_json::to_value(&state).unwrap();
        assert!(expected.get("revision").is_none());
        let mut stale = state.clone();
        state.members[0].payments.update("10.01", None).unwrap();
        save_at(&path, &state).unwrap();
        expected["members"][0]["payments"]["current"][1] = 1001.into();
        let current = fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&current).unwrap(),
            expected
        );
        assert_eq!(
            decode(&current).unwrap().members[0].payments.amount(),
            "28.91"
        );
        stale.members.clear();
        assert!(save_at(&path, &stale).is_err());
        save_at(&path, &state).unwrap();
        assert_eq!(fs::read(&path).unwrap(), current);
        assert_eq!(fs::read(&backup).unwrap(), PAID);
        fs::remove_file(&path).unwrap();
        assert!(save_at(&path, &state).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(&backup).unwrap(), PAID);
    }

    #[test]
    fn duplicate_local_ids_never_become_live_or_recovery_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        fs::write(&path, PAID).unwrap();
        let mut s = decode(PAID).unwrap();
        let mut duplicate = s.members[0].clone();
        duplicate.uid = None;
        s.members.push(duplicate);
        assert!(save_at(&path, &s).is_err());
        assert_eq!(fs::read(&path).unwrap(), PAID);
        assert!(!path.with_extension("bak").exists());
        fs::write(&path, b"broken").unwrap();
        fs::write(path.with_extension("bak"), serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(startup_at(path.clone()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"broken");
    }

    #[test]
    fn locked_primary_preserves_distinct_backup_then_retry_rotates_once() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        let backup = path.with_extension("bak");
        fs::write(&path, PAID).unwrap();
        let older = include_bytes!("../tests/fixtures/format-2.json");
        fs::write(&backup, older).unwrap();
        let mut draft = decode(PAID).unwrap();
        draft.members[0].name = "重试保留草稿".into();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(save_at(&path, &draft).is_err());
        assert_eq!(fs::read(&path).unwrap(), PAID);
        assert_eq!(fs::read(&backup).unwrap(), older);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        drop(lock);
        save_at(&path, &draft).unwrap();
        save_at(&path, &draft).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), PAID);
        assert_eq!(
            decode(&fs::read(path).unwrap()).unwrap().members[0].name,
            "重试保留草稿"
        );
    }

    #[test]
    fn upgrade_preview_profiles_preserves_previous_bytes_and_receipts() {
        for (original, count) in [
            (
                include_bytes!("../tests/fixtures/preview-1.json").as_slice(),
                0,
            ),
            (
                include_bytes!("../tests/fixtures/format-2.json").as_slice(),
                3,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("members.json");
            fs::write(&path, original).unwrap();
            let Startup::Ready(mut store) = startup_at(path.clone()).unwrap() else {
                panic!()
            };
            assert_eq!(fs::read(&path).unwrap(), original);
            let member = &mut store.members[0];
            assert_eq!(member.payments.count(), count);
            if count == 0 {
                member.payments.update("19.90", None).unwrap();
            } else {
                assert_eq!(member.payments.current(), "9.90");
            }
            store.protect_payments();
            save_at(&path, &store).unwrap();
            let Startup::Ready(saved) = startup_at(path.clone()).unwrap() else {
                panic!()
            };
            assert_eq!(saved.version, PAYMENT_VERSION);
            assert!(saved.members[0].uid.is_some());
            assert_eq!(saved.members[0].payments, store.members[0].payments);
            let mut value = serde_json::to_value(&saved).unwrap();
            if count == 0 {
                assert_eq!(saved.members[0].payments.current(), "19.90");
                value["version"] = 1.into();
                let first = value["members"][0].as_object_mut().unwrap();
                first.remove("payments");
                first.remove("uid");
                let mut expected: serde_json::Value = serde_json::from_slice(original).unwrap();
                // Only the retired material settings may disappear during an upgrade.
                for key in [
                    "frosted_board",
                    "frosted_desktop",
                    "live_wallpaper",
                    "wallpaper_source",
                ] {
                    assert!(expected.as_object_mut().unwrap().remove(key).is_some());
                }
                assert_eq!(value, expected);
            } else {
                let prior = &value["members"][0]["payments"]["prior"];
                assert_eq!(prior[0][1], 990);
                assert_eq!(prior[1][1], 1290);
            }
            save_at(&path, &saved).unwrap();
            assert_eq!(fs::read(path.with_extension("bak")).unwrap(), original);
        }
    }

    #[test]
    fn oversized_store_or_backup_is_not_read_or_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("members.json");
        let backup = main.with_extension("bak");
        let Startup::Ready(store) = startup_at(main.clone()).unwrap() else {
            panic!()
        };
        fs::File::create(&main)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(startup_at(main.clone()).is_err());
        assert!(save_at(&main, &store).is_err());
        assert_eq!(fs::metadata(&main).unwrap().len(), MAX_BYTES + 1);
        assert!(!backup.exists());
        fs::rename(&main, &backup).unwrap();
        assert!(startup_at(main.clone()).is_err());
        assert!(!main.exists());
    }

    #[test]
    fn disk_full_after_partial_write_preserves_original_and_cleans_staging() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("members.json");
        fs::write(&dest, b"original").unwrap();
        let error = stage(&dest, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::from_raw_os_error(
                windows_sys::Win32::Foundation::ERROR_DISK_FULL as i32,
            ))
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read(&dest).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let retry = stage(&dest, |file| file.write_all(b"retry")).unwrap();
        replace(&retry, &dest).unwrap();
        assert_eq!(fs::read(dest).unwrap(), b"retry");
    }
    #[test]
    fn interrupted_staging_file_cannot_replace_a_valid_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        let Startup::Ready(mut store) = startup_at(path.clone()).unwrap() else {
            panic!()
        };
        store.appearance = 0;
        save_at(&path, &store).unwrap();
        let original = fs::read(&path).unwrap();
        let partial = dir.path().join("members.json.tmp");
        fs::write(&partial, b"{").unwrap();
        let Startup::Ready(reopened) = startup_at(path.clone()).unwrap() else {
            panic!()
        };
        assert_eq!(reopened.appearance, 0);
        store.appearance = 1;
        save_at(&path, &store).unwrap();
        assert_eq!(fs::read(&partial).unwrap(), b"{");
        assert_eq!(fs::read(path.with_extension("bak")).unwrap(), original);
        assert_eq!(decode(&fs::read(path).unwrap()).unwrap().appearance, 1);
    }

    #[test]
    fn blocked_replacement_keeps_the_original_and_cleans_staging_files() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        let Startup::Ready(mut store) = startup_at(path.clone()).unwrap() else {
            panic!()
        };
        store.appearance = 0;
        save_at(&path, &store).unwrap();
        let original = fs::read(&path).unwrap();
        // Allow reads while denying delete/rename on the destination.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        store.appearance = 1;
        assert!(save_at(&path, &store).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read(path.with_extension("bak")).unwrap(), original);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        drop(lock);
        save_at(&path, &store).unwrap();
        assert_eq!(decode(&fs::read(path).unwrap()).unwrap().appearance, 1);
    }

    #[test]
    fn read_only_backup_blocks_the_save_before_primary_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("members.json");
        let backup = path.with_extension("bak");
        let Startup::Ready(mut store) = startup_at(path.clone()).unwrap() else {
            panic!()
        };
        for scheme in [0, 1] {
            store.appearance = scheme;
            save_at(&path, &store).unwrap();
        }
        let current = fs::read(&path).unwrap();
        let previous = fs::read(&backup).unwrap();
        let permissions = fs::metadata(&backup).unwrap().permissions();
        let mut locked = permissions.clone();
        locked.set_readonly(true);
        fs::set_permissions(&backup, locked).unwrap();
        store.appearance = 2;
        let result = save_at(&path, &store);
        fs::set_permissions(&backup, permissions).unwrap();
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), current);
        assert_eq!(fs::read(&backup).unwrap(), previous);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        save_at(&path, &store).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), current);
    }

    #[test]
    fn recovery_rechecks_files_after_staging_and_discards_temporary_copies() {
        for (missing, change_backup) in [(true, false), (false, false), (false, true)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("members.json");
            let backup = path.with_extension("bak");
            let valid = include_bytes!("../tests/fixtures/preview-1.json");
            fs::write(&backup, valid).unwrap();
            if !missing {
                fs::write(&path, b"damaged").unwrap();
            }
            let Startup::Recover(candidate) = startup_at(path.clone()).unwrap() else {
                panic!("expected recovery")
            };
            let primary = stage(&path, |f| f.write_all(valid)).unwrap();
            let archive = (!missing).then(|| stage(&path, |f| f.write_all(b"damaged")).unwrap());
            fs::write(
                if change_backup { &backup } else { &path },
                b"external edit",
            )
            .unwrap();
            let before = (fs::read(&path).unwrap(), fs::read(&backup).unwrap());
            assert!(candidate.commit(primary, archive).is_err());
            assert_eq!(
                (fs::read(&path).unwrap(), fs::read(&backup).unwrap()),
                before
            );
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        }
    }

    #[test]
    fn recovers_only_a_verified_backup_and_preserves_original_bytes() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("members.json");
        let backup = path.with_extension("bak");
        let Startup::Ready(mut store) = startup_at(path.clone()).unwrap() else {
            panic!("expected empty store")
        };
        store.appearance = 1;
        save_at(&path, &store).unwrap();
        let previous = fs::read(&path).unwrap();
        store.appearance = 0;
        save_at(&path, &store).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), previous);
        save_at(&path, &store).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), previous);
        let damaged = b"{\"version\":1,\"members\":[corrupted";
        fs::write(&path, damaged).unwrap();
        assert!(save_at(&path, &store).is_err());
        assert_eq!(fs::read(&backup).unwrap(), previous);

        let Startup::Recover(candidate) = startup_at(path.clone()).unwrap() else {
            panic!("expected backup")
        };
        assert_eq!(fs::read(&path).unwrap(), damaged);
        fs::write(&path, b"changed while confirming").unwrap();
        assert!(candidate.restore().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"changed while confirming");

        fs::write(&path, damaged).unwrap();
        let Startup::Recover(candidate) = startup_at(path.clone()).unwrap() else {
            panic!("expected backup")
        };
        fs::write(&backup, b"changed backup").unwrap();
        assert!(candidate.restore().is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
        assert_eq!(fs::read(&backup).unwrap(), b"changed backup");
        fs::write(&backup, &previous).unwrap();
        let Startup::Recover(candidate) = startup_at(path.clone()).unwrap() else {
            panic!("expected original backup")
        };
        let (recovered, preserved) = candidate.restore().unwrap();
        assert_eq!(recovered.appearance, 1);
        assert_eq!(fs::read(preserved.unwrap()).unwrap(), damaged);
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(fs::read(&backup).unwrap(), previous);

        fs::remove_file(&path).unwrap();
        let Startup::Recover(candidate) = startup_at(path.clone()).unwrap() else {
            panic!("expected backup")
        };
        assert!(candidate.restore().unwrap().1.is_none());

        let future = br#"{"version":4,"new_shape":true}"#;
        fs::write(&path, future).unwrap();
        assert!(
            matches!(startup_at(path.clone()),Err(error) if error.kind()==io::ErrorKind::Unsupported)
        );
        assert_eq!(fs::read(&path).unwrap(), future);

        fs::write(&path, damaged).unwrap();
        fs::write(&backup, b"invalid backup").unwrap();
        assert!(startup_at(path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
        scratch.close().unwrap();
    }

    #[test]
    fn edits_require_unambiguous_ids_and_available_slots() {
        let mut store = decode(br#"{"version":1,"members":[]}"#).unwrap();
        for id in 1..=DESKTOP_LIMIT as u64 {
            store.members.push(Member {
                uid: None,
                id,
                name: id.to_string(),
                icon: String::new(),
                platform: None,
                start: None,
                end: today(),
                pinned: true,
                reminded_days: vec![],
                payments: Default::default(),
                period: None,
            });
        }
        assert!(store.check_pin(None, true).is_err());
        assert!(store.check_pin(Some(0), true).is_ok());
        assert!(store.check_pin(Some(0), false).is_ok());
        assert_eq!(store.member_index(1), Ok(0));
        assert!(store.member_index(0).is_err());
        store.members[1].id = 1;
        assert!(store.member_index(1).is_err());
        store.members[1].id = u64::MAX;
        assert!(store.next_id().is_err());
    }

    #[test]
    fn boundaries() {
        let d = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        let m = Member {
            uid: None,
            id: 1,
            name: "测试".into(),
            icon: String::new(),
            platform: None,
            start: d.pred_opt(),
            end: d.succ_opt().unwrap(),
            pinned: true,
            reminded_days: vec![],
            payments: Default::default(),
            period: None,
        };
        let start = NaiveDate::from_ymd_opt(2028, 1, 31).unwrap();
        let month = Period {
            amount: 1,
            unit: Unit::Month,
        };
        assert_eq!(month.end(start), Some(d));
        assert_eq!(
            month.end(NaiveDate::from_ymd_opt(9999, 12, 1).unwrap()),
            None
        );
        assert_eq!(
            Period {
                amount: 2,
                unit: Unit::Month
            }
            .end(start),
            NaiveDate::from_ymd_opt(2028, 3, 31)
        );
        assert_eq!(
            Period {
                amount: 1,
                unit: Unit::Year
            }
            .end(d),
            NaiveDate::from_ymd_opt(2029, 2, 28)
        );
        let old: Member = serde_json::from_str(
            r#"{"id":1,"name":"旧会员","start":null,"end":"2028-02-29","pinned":false}"#,
        )
        .unwrap();
        assert!(old.period.is_none());
        assert!(old.icon.is_empty());
        assert!(old.reminded_days.is_empty());
        let old_store: Store = serde_json::from_str(r#"{"version":1,"members":[]}"#).unwrap();
        assert!(!old_store.desktop_enabled);
        assert!(!old_store.reminders.enabled);
        assert!(!old_store.desktop_locked);
        assert_eq!(old_store.card_style, CardStyle::default());
        assert!(old_store.desktop_position.is_none());
        assert_eq!(ratio(&m, d), Some(0.5));
        assert_eq!(ratio(&m, d - chrono::Days::new(2)), None);
        assert_eq!(ratio(&m, m.start.unwrap()), Some(1.0));
        assert_eq!(ratio(&m, m.end), Some(0.0));
        assert_eq!(countdown(0), "今天到期");
        assert_eq!(countdown(-1), "已到期 1 天");
    }
}
