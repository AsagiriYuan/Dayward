use super::*;

fn example() -> Store {
    serde_json::from_str(r#"{"version":1,"appearance":0,"wallpaper_source":"private.png","members":[
      {"id":1,"name":"Plus","icon":"star","start":"2028-01-31","period":{"amount":1,"unit":"month"},"end":"2028-02-29","pinned":true,"reminded_days":[7]}
    ]}"#).unwrap()
}

#[test]
fn old_snapshot_after_renewal_does_not_duplicate_the_member_or_charge() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("members.json");
    let file = dir.path().join("earlier.json");
    let mut local = example();
    local.members[0].payments.update("19.90", None).unwrap();
    local.protect_payments();
    export(&local, &file).unwrap();
    let member = &mut local.members[0];
    member.name = "Plus 两年".into();
    member.period = None;
    member.end += chrono::TimeDelta::days(31);
    member.payments.update("19.90", Some("9.99")).unwrap();
    let preview = Preview::load(file, &local, &main).unwrap();
    assert_eq!(preview.additions, [None]);
    assert!(preview.changes[0].is_none());
    assert!(preview.restore(&local, &main, false, false).is_err());
    assert_eq!(local.members[0].payments.amount(), "29.89");
}

#[test]
fn conflicts_use_local_by_default_and_opt_in_only_revises_the_matching_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("members.json");
    let file = dir.path().join("corrected.json");
    let mut local = example();
    local.members[0].payments.update("20", None).unwrap();
    local.protect_payments();
    let mut corrected = local.clone();
    corrected.members[0].payments.update("19.90", None).unwrap();
    export(&corrected, &file).unwrap();
    let member = &mut local.members[0];
    member.period = None;
    member.end += chrono::TimeDelta::days(31);
    member.payments.update("20", Some("20")).unwrap();
    let mut preview = Preview::load(file.clone(), &local, &main).unwrap();
    let change = preview.changes[0].as_ref().unwrap();
    assert!(change.conflict && !change.selected);
    assert!(preview.restore(&local, &main, false, false).is_err());
    preview.changes[0].as_mut().unwrap().selected = true;
    let after = preview.restore(&local, &main, false, false).unwrap();
    assert_eq!(after.members[0].payments.amount(), "39.90");
    assert_eq!(after.members[0].payments.current(), "20.00");
    assert_eq!(after.members[0].payments.count(), 2);
    assert!(Preview::load(file, &after, &main).unwrap().changes[0].is_none());
}

#[test]
fn legacy_amounts_are_matched_once_and_equal_renewals_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("members.json");
    let file = dir.path().join("version2.json");
    fs::write(&file,r#"{"version":2,"members":[{"id":1,"name":"Plus","end":"2028-02-29","pinned":false,"payments":{"current_fen":1990,"prior_fen":[1990]}}]}"#).unwrap();
    let local = example();
    let preview = Preview::load(file.clone(), &local, &main).unwrap();
    assert!(preview.changes[0].as_ref().unwrap().selected);
    let mut after = preview.restore(&local, &main, false, false).unwrap();
    assert_eq!(after.members.len(), 1);
    assert_eq!(after.members[0].payments.amount(), "39.80");
    after.members[0]
        .payments
        .update("19.9", Some("19.9"))
        .unwrap();
    after.members[0].end += chrono::TimeDelta::days(30);
    let again = Preview::load(file, &after, &main).unwrap();
    assert_eq!(again.additions, [None]);
    assert!(again.changes[0].is_none());
    assert_eq!(after.members[0].payments.count(), 3);
}

#[test]
fn identical_names_and_dates_with_distinct_ids_are_separate() {
    let mut first = example();
    first.members[0].uid = Some(uuid::Uuid::new_v4());
    let mut second = first.members[0].clone();
    second.uid = Some(uuid::Uuid::new_v4());
    assert!(merge::matches(&first.members, &[second])[0].is_none());
    let mut bad = first.members[0].clone();
    bad.id = 2;
    first.members.push(bad);
    assert!(encode(&first).is_err());
}

#[test]
fn files_above_the_previous_limit_can_be_exported_replaced_and_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("members.json");
    let file = dir.path().join("large.json");
    let mut large = example();
    // Reproduce the original review case with format-2 amounts.
    let legacy = format!(r#"{{"prior_fen":[{}1234]}}"#, "1234,".repeat(1_199_999));
    large.members[0].payments = serde_json::from_str(&legacy).unwrap();
    large.protect_payments();
    store::save_at(&main, &large).unwrap();
    export(&large, &file).unwrap();
    assert!(fs::metadata(&file).unwrap().len() > 16 * 1024 * 1024);
    let small = dir.path().join("small.json");
    export(&example(), &small).unwrap();
    let after = Preview::load(small, &large, &main)
        .unwrap()
        .restore(&large, &main, true, false)
        .unwrap();
    let restored = Preview::load(file, &after, &main)
        .unwrap()
        .restore(&after, &main, true, false)
        .unwrap();
    assert_eq!(restored.members[0].payments.count(), 1_200_000);
    assert_eq!(restored.members[0].payments.amount(), "14808000.00");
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
fn payments_upgrade_and_restore_without_counting_the_same_backup_twice() {
    let folder = tempfile::tempdir().unwrap();
    let main = folder.path().join("members.json");
    let file = folder.path().join("payments.json");
    let mut state = example();
    assert!(state.members[0].payments.is_empty());
    state.members[0]
        .payments
        .update("19.9", Some("0.1"))
        .unwrap();
    state.protect_payments();
    export(&state, &file).unwrap();
    let mut empty = example();
    empty.members.clear();
    let restored = Preview::load(file.clone(), &empty, &main)
        .unwrap()
        .restore(&empty, &main, false, false)
        .unwrap();
    assert_eq!(restored.version, store::PAYMENT_VERSION);
    assert_eq!(restored.members[0].payments.amount(), "20.00");
    let duplicate = Preview::load(file, &restored, &main).unwrap();
    assert!(duplicate.restore(&restored, &main, false, false).is_err());
    let replaced = duplicate.restore(&restored, &main, true, false).unwrap();
    assert_eq!(replaced.members[0].payments.count(), 2);
    assert_eq!(replaced.members[0].payments.amount(), "20.00");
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
        r#"{"version":4,"members":[]}"#,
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

#[test]
fn reject_replacement_before_preview_even_if_it_is_valid_json() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("members.json");
    let file = dir.path().join("source.json");
    let original = example();
    store::save_at(&main, &original).unwrap();
    export(&original, &file).unwrap();
    let external = include_bytes!("../../tests/fixtures/format-3.json");
    fs::write(&main, external).unwrap();
    assert!(Preview::load(file, &original, &main).is_err());
    assert_eq!(fs::read(&main).unwrap(), external);
    assert!(!dir.path().join("backups").exists());
}
