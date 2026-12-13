use super::*;

fn example() -> Store {
    serde_json::from_str(r#"{"version":1,"appearance":0,"wallpaper_source":"private.png","members":[
      {"id":1,"name":"Plus","icon":"star","start":"2028-01-31","period":{"amount":1,"unit":"month"},"end":"2028-02-29","pinned":true,"reminded_days":[7]}
    ]}"#).unwrap()
}

#[test]
fn portable_custom_platform_needs_no_external_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("平台.json");
    let mut state = example();
    state.members[0].icon.clear();
    state.members[0].platform = Some(
        serde_json::from_value(serde_json::json!({"name":"云端书房","png":"not an image"}))
            .unwrap(),
    );
    assert!(export(&state, &file).is_err());
    assert!(!file.exists());
    state.members[0].platform = Some(crate::icons::test_platform());
    export(&state, &file).unwrap();
    let main = folder.path().join("members.json");
    let mut dest = example();
    dest.members.clear();
    let copy = Preview::load(file, &dest, &main)
        .unwrap()
        .restore(&dest, &main, false, false)
        .unwrap();
    let badge = icons::for_member(&copy.members[0]);
    assert_eq!(badge.title, "云端书房");
    assert_eq!(badge.art.size().width, 96);
}

#[test]
fn portable_roundtrip_and_no_clobber() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("导出 会员.json");
    let state = example();
    export(&state, &file).unwrap();
    let bytes = fs::read_to_string(&file).unwrap();
    assert!(!bytes.contains("private.png") && !bytes.contains("desktop_position"));
    assert!(export(&state, &file).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), bytes);
    let copy: Backup = serde_json::from_str(&bytes).unwrap();
    copy.validate().unwrap();
    assert_eq!(
        serde_json::to_value(&copy.members).unwrap(),
        serde_json::to_value(&state.members).unwrap()
    );
}

#[test]
fn merge_matches_each_account_once_and_limits_cards() {
    let folder = tempfile::tempdir().unwrap();
    let main = folder.path().join("members.json");
    let file = main.with_extension("bak");
    let mut state = example();
    let mut other = state.members[0].clone();
    other.id = 9;
    other.name = "阅读".into();
    state.members.push(other);
    store::save_at(&main, &state).unwrap();
    fs::write(
        &file,
        r#"{"version":1,"members":[
      {"id":1,"name":" PLUS ","end":"2028-02-29","pinned":true},
      {"id":2,"name":"Plus","end":"2028-02-29","pinned":true},
      {"id":9,"name":"Plus","end":"2028-03-01","pinned":true}
    ]}"#,
    )
    .unwrap();
    let preview = Preview::load(file.clone(), &state, &main).unwrap();
    assert_eq!(preview.additions, [None, Some(true), Some(false)]);
    let result = preview.restore(&state, &main, false, false).unwrap();
    assert_eq!(result.members.len(), 4);
    assert_eq!(result.members.iter().filter(|m| m.pinned).count(), 3);
    assert_eq!(result.members[result.member_index(1).unwrap()].icon, "star");
    assert!(result.member_index(10).is_ok() && result.member_index(11).is_ok());
    let preserved = fs::read_dir(main.with_file_name("backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().unwrap() == "bak")
        .unwrap();
    assert_eq!(fs::read(&preserved).unwrap(), preview.bytes);
    let again = Preview::load(preserved, &result, &main).unwrap();
    assert_eq!(again.additions, [None; 3]);
    assert!(again.restore(&result, &main, false, false).is_err());
}

#[test]
fn replace_keeps_local_paths_and_can_restore_safety_copy() {
    for preferences in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let main = folder.path().join("members.json");
        let file = folder.path().join("new.json");
        let mut state = example();
        state.desktop_enabled = true;
        store::save_at(&main, &state).unwrap();
        let mut incoming = example();
        incoming.appearance = 1;
        incoming.reminders.enabled = true;
        incoming.card_style.compact = true;
        incoming.wallpaper_source = "different.png".into();
        incoming.members.clear();
        fs::write(&file, serde_json::to_vec(&incoming).unwrap()).unwrap();
        let preview = Preview::load(file, &state, &main).unwrap();
        let next = preview.restore(&state, &main, true, preferences).unwrap();
        assert!(next.members.is_empty() && !next.desktop_enabled);
        assert_eq!(next.wallpaper_source, state.wallpaper_source);
        assert_eq!(next.appearance, i32::from(preferences));
        assert_eq!(next.reminders.enabled, preferences);
        assert_eq!(next.card_style.compact, preferences);
        let copy = fs::read_dir(main.with_file_name("backups"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let old = Preview::load(copy, &next, &main).unwrap();
        let restored = old.restore(&next, &main, true, true).unwrap();
        assert_eq!(restored.members[0].name, "Plus");
        assert_eq!(restored.appearance, state.appearance);
        assert_eq!(restored.reminders, state.reminders);
    }
}

#[test]
fn stale_inputs_and_blocked_snapshot_never_replace_local_data() {
    let folder = tempfile::tempdir().unwrap();
    let main = folder.path().join("members.json");
    let file = folder.path().join("test.json");
    let state = example();
    store::save_at(&main, &state).unwrap();
    let original = fs::read(&main).unwrap();
    let data = r#"{"version":1,"members":[]}"#;
    fs::write(&file, data).unwrap();
    let preview = Preview::load(file.clone(), &state, &main).unwrap();
    fs::write(&file, "changed").unwrap();
    assert!(preview.restore(&state, &main, true, false).is_err());
    assert_eq!(fs::read(&main).unwrap(), original);
    fs::write(&file, data).unwrap();
    fs::write(&main, data).unwrap();
    assert!(preview.restore(&state, &main, true, false).is_err());
    assert_eq!(fs::read_to_string(&main).unwrap(), data);
    fs::write(&main, &original).unwrap();
    fs::write(main.with_file_name("backups"), "occupied").unwrap();
    assert!(preview.restore(&state, &main, true, false).is_err());
    assert_eq!(fs::read(&main).unwrap(), original);
}

#[test]
fn reject_broken_unknown_and_inconsistent_files() {
    let folder = tempfile::tempdir().unwrap();
    let main = folder.path().join("members.json");
    let file = folder.path().join("input.json");
    let state = example();
    for data in [
        r#"{"#,
        r#"{"version":2,"members":[]}"#,
        r#"{"version":1,"format":"other","members":[]}"#,
        r#"{"version":1,"members":[{"id":1,"name":"a","end":"2027-02-29","pinned":false}]}"#,
    ] {
        fs::write(&file, data).unwrap();
        assert!(Preview::load(file.clone(), &state, &main).is_err());
    }
    let mut backup = Backup::from_store(&state);
    backup.members.push(backup.members[0].clone());
    assert!(backup.validate().is_err());
    backup.members.pop();
    backup.members[0].period.as_mut().unwrap().amount = 2;
    assert!(backup.validate().is_err());
    assert!(!main.exists());
}
