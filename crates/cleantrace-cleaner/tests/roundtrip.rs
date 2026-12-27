use cleantrace_cleaner::Trash;
use cleantrace_core::{Finding, Inventory, scan};
use cleantrace_storage::{Settings, Stage, Store};
use std::{fs, os::unix::fs::symlink, sync::atomic::AtomicBool};
use tempfile::TempDir;

fn fixture() -> (TempDir, Store, Trash, Finding) {
    let tmp = tempfile::tempdir().unwrap();
    let directory = tmp.path().join(".cache/café #1");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("data.txt"), b"contents").unwrap();
    let store = Store::new(tmp.path());
    let item = scan(
        tmp.path(),
        &Inventory::default(),
        &Default::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
    .findings
    .remove(0);
    let trash = Trash::new(store.clone());
    (tmp, store, trash, item)
}

#[test]
fn move_restore_and_collision_are_audited() {
    let (tmp, store, trash, item) = fixture();
    trash.move_item(&item).unwrap();
    assert!(!item.path.exists());
    let active = trash.active(&store.history().unwrap());
    assert_eq!(active.len(), 1);
    let key = &active[0].key;
    let marker = tmp
        .path()
        .join(format!(".local/share/Trash/info/{key}.trashinfo"));
    let text = fs::read_to_string(&marker).unwrap();
    assert!(text.contains("caf%C3%A9%20%231\nDeletionDate="));
    fs::write(&item.path, b"new").unwrap();
    assert!(trash.restore(key).is_err());
    assert_eq!(fs::read(&item.path).unwrap(), b"new");
    fs::rename(&item.path, tmp.path().join("saved")).unwrap();
    trash.restore(key).unwrap();
    assert_eq!(fs::read(item.path.join("data.txt")).unwrap(), b"contents");
    assert!(!marker.exists());
    let history = store.history().unwrap();
    assert!(trash.active(&history).is_empty());
    assert_eq!(history.len(), 6);
    assert_eq!(history[3].stage, Stage::Failed);
    assert_eq!(history[5].stage, Stage::Success);
}

#[test]
fn refuses_a_changed_tree_or_new_exclusion() {
    let (_tmp, store, trash, item) = fixture();
    let mut settings = Settings::default();
    settings.exclusions.insert(item.path.clone());
    store.save(&settings).unwrap();
    assert!(trash.move_item(&item).is_err());
    store.save(&Settings::default()).unwrap();
    fs::write(item.path.join("data.txt"), b"modified since the scan").unwrap();
    assert!(trash.move_item(&item).is_err());
    assert!(item.path.is_dir());
}

#[test]
fn refuses_replaced_source_and_ancestor_symlinks() {
    let (temp, _store, trash, item) = fixture();
    let original = temp.path().join("other");
    fs::rename(&item.path, &original).unwrap();
    symlink(&original, &item.path).unwrap();
    assert!(trash.move_item(&item).is_err());
    assert!(original.join("data.txt").is_file());
    let (temp, _store, trash, item) = fixture();
    let cache = temp.path().join(".cache");
    let renamed = temp.path().join("renamed");
    fs::rename(&cache, &renamed).unwrap();
    symlink(&renamed, &cache).unwrap();
    assert!(trash.move_item(&item).is_err());
}

#[test]
fn tampered_marker_cannot_redirect_a_restore() {
    let (tmp, store, trash, item) = fixture();
    trash.move_item(&item).unwrap();
    let key = trash.active(&store.history().unwrap())[0].key.clone();
    let marker = tmp
        .path()
        .join(format!(".local/share/Trash/info/{key}.trashinfo"));
    fs::write(marker, "[Trash Info]\nPath=../../outside\n").unwrap();
    assert!(trash.restore(&key).is_err());
    assert!(!item.path.exists());
}

#[test]
fn a_linked_trash_or_failed_journal_never_moves_payloads() {
    for subdir in [".local/share/Trash", ".local/state/trashsweeper"] {
        let (tmp, _store, trash, item) = fixture();
        let other = tempfile::tempdir().unwrap();
        let path = tmp.path().join(subdir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(other.path(), path).unwrap();
        assert!(trash.move_item(&item).is_err());
        assert!(item.path.is_dir());
        assert_eq!(other.path().read_dir().unwrap().count(), 0);
    }
}
