use cleantrace_core::{Category::*, Inventory, Location, Method, scan};
use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::AtomicBool;

#[test]
fn classification_uses_positive_evidence_and_respects_protection() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let candidates = [
        (".config/Code", Installed),
        (".cache/com.spotify.Client", Installed),
        (".local/share/LostNotes", Orphan),
        (".local/state/something-new", Unknown),
        (".var/app/io.example.Space", Possible),
        ("snap/old-reader", Unknown),
        (".local/bin/tool", Protected),
        (".ssh", Protected),
        (".my-hidden-app", Unknown),
        (".config/TrashSweeper", Protected),
        (".local/share/Trash", Protected),
        (".config/Signal", Protected),
        (".config/CodeUnrelated", Unknown),
    ];
    for (p, _) in candidates {
        fs::create_dir_all(home.join(p)).unwrap();
    }
    let before = fs::read_dir(home).unwrap().count();
    let mut inv = Inventory::default();
    inv.register("visual-studio-code-bin", Method::Foreign);
    inv.register("spotify-client", Method::Apt);
    inv.uninstall("lost-notes", Method::Apt);
    inv.uninstall("code", Method::Apt);
    inv.uninstall("signal-desktop", Method::Apt);
    inv.finish(Method::Apt);
    inv.finish(Method::Flatpak);
    let cancel = AtomicBool::new(false);
    let report = scan(home, &inv, &BTreeSet::new(), &cancel, |_| {}).unwrap();
    assert_eq!(report.findings.len(), candidates.len());
    for (p, category) in candidates {
        let f = report
            .findings
            .iter()
            .find(|f| f.path == home.join(p))
            .unwrap();
        assert_eq!(f.verdict.category, category, "{p}");
        assert_eq!(
            f.can_move(),
            matches!(category, Orphan | Possible) || f.location == Location::Cache
        );
    }
    assert_eq!(fs::read_dir(home).unwrap().count(), before);
}

#[test]
fn never_follows_links_or_walks_into_a_different_root() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let other = tmp.path().join("other");
    fs::create_dir_all(home.join(".cache/tree/a")).unwrap();
    fs::create_dir_all(other.join("other-app")).unwrap();
    fs::write(home.join(".cache/tree/a/page"), vec![1; 9000]).unwrap();
    fs::write(other.join("private"), b"private").unwrap();
    symlink(&other, home.join(".cache/tree/link")).unwrap();
    symlink(&other, home.join(".cache/link")).unwrap();
    symlink(&other, home.join(".config")).unwrap();
    let report = scan(
        &home,
        &Inventory::default(),
        &BTreeSet::new(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(report.findings.len(), 1);
    let f = &report.findings[0];
    assert_eq!(f.snapshot.files, 1);
    assert_eq!(f.snapshot.preview, ["a/"]);
    assert_eq!(f.path, home.join(".cache/tree"));
    assert!(report.skipped > 0);
    assert!(Location::resolve(&home, &home.join(".config/../.cache/tree")).is_none());
    assert!(Location::resolve(&home, &home.join(".cache")).is_none());
    assert!(Location::resolve(&home, &other.join("other-app")).is_none());
    assert!(Location::resolve(&home, &home.join(".cache/tree/a")).is_none());
}

#[test]
fn cancellation_and_exclusion_do_not_leave_partial_results() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(".cache/skip/me");
    fs::create_dir_all(&path).unwrap();
    let exclusions = BTreeSet::from([path]);
    let run = |cancel| {
        scan(
            tmp.path(),
            &Inventory::default(),
            &exclusions,
            &AtomicBool::new(cancel),
            |_| {},
        )
    };
    assert!(run(false).unwrap().findings.is_empty());
    assert!(run(true).is_err());
}

#[test]
fn preview_reads_only_unchanged_unprotected_text() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".config");
    fs::create_dir(&config).unwrap();
    fs::write(config.join("example.log"), "hello").unwrap();
    fs::write(config.join("credentials.json"), "private").unwrap();
    let report = scan(
        dir.path(),
        &Inventory::default(),
        &BTreeSet::new(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let public = report
        .findings
        .iter()
        .find(|f| f.name == "example.log")
        .unwrap();
    let secret = report
        .findings
        .iter()
        .find(|f| f.name == "credentials.json")
        .unwrap();
    assert_eq!(public.preview_text(dir.path()).as_deref(), Some("hello"));
    assert_eq!(secret.verdict.category, Protected);
    assert_eq!(secret.preview_text(dir.path()), None);
    fs::write(config.join("example.log"), "changed contents").unwrap();
    assert_eq!(public.preview_text(dir.path()), None);
}

#[test]
fn sandbox_evidence_must_match_the_actual_package_manager() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join(".var/app/org.videolan.VLC")).unwrap();
    let mut inv = Inventory::default();
    inv.uninstall("vlc", Method::Apt);
    inv.finish(Method::Apt);
    let status = |i: &Inventory| {
        scan(
            tmp.path(),
            i,
            &BTreeSet::new(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
        .findings[0]
            .verdict
            .category
    };
    assert_eq!(status(&inv), Unknown);
    inv.finish(Method::Flatpak);
    assert_eq!(status(&inv), Possible);
    inv.uninstall("org.videolan.VLC", Method::Flatpak);
    assert_eq!(status(&inv), Orphan);
    inv.register("vlc", Method::Manual);
    assert_eq!(status(&inv), Installed);
}
