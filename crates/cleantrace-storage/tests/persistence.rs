use cleantrace_storage::*;
use std::os::unix::fs::symlink;

#[test]
fn loading_is_read_only_and_settings_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut settings = store.settings().unwrap();
    assert!(store.history().unwrap().is_empty());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    settings.exclusions.insert(dir.path().join(".cache/a"));
    settings.dark = true;
    store.save(&settings).unwrap();
    assert_eq!(Store::new(dir.path()).settings().unwrap(), settings);
}

#[test]
fn unsafe_ancestors_are_never_followed_for_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let trap = tempfile::tempdir().unwrap();
    symlink(trap.path(), tmp.path().join(".config")).unwrap();
    symlink(trap.path(), tmp.path().join(".local")).unwrap();
    let store = Store::new(tmp.path());
    assert!(store.save(&Settings::default()).is_err());
    assert!(
        store
            .record(&Event::new(Action::Trash, "unused".into()))
            .is_err()
    );
    assert_eq!(trap.path().read_dir().unwrap().count(), 0);
}

#[test]
fn concurrent_events_are_complete_json_records() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                store
                    .record(&Event::new(Action::Restore, "history".into()))
                    .unwrap()
            });
        }
    });
    assert_eq!(store.history().unwrap().len(), 8);
}
