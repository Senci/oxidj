use std::process::Command;
const ANLZ_A: &str = "/PIONEER/USBANLZ/P001/0000002A/ANLZ0000.DAT";
const ANLZ_B: &str = "/PIONEER/USBANLZ/P001/00000007/ANLZ0000.DAT";
include!("support/library_pdb_fixture.rs");
#[test]
fn cli_update_reviews_without_writes_and_apply_uses_destination_safety() {
    let root = std::env::temp_dir().join(format!("oxidj-cli-update-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let pdb = root.join("export.pdb");
    let db = root.join("library.sqlite");
    std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
    drop(oxidj_library::Catalog::open(&db).unwrap());
    let before = std::fs::read(&db).unwrap();
    let run = |apply: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_oxidj-cli"));
        c.args(["catalog", "update-library", "--pdb"])
            .arg(&pdb)
            .arg("--catalog")
            .arg(&db);
        if apply {
            c.arg("--apply");
        }
        c.output().unwrap()
    };
    let preview = run(false);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let report = String::from_utf8(preview.stdout).unwrap();
    assert!(report.contains("NewSongs: 3"), "{report}");
    assert!(report.contains("Applied: false"));
    assert!(report.contains("RemovedRekordboxCues: 0"), "{report}");
    assert!(report.contains("SongsLosingRekordboxCues: 0"), "{report}");
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert!(!root.join("library.before-rekordbox-update.sqlite").exists());
    let applied = run(true);
    if applied.status.success() {
        assert_eq!(
            oxidj_library::Catalog::open_read_only(&db)
                .unwrap()
                .library_snapshot()
                .unwrap()
                .tracks
                .len(),
            3
        );
        let again = run(true);
        assert!(again.status.success());
        assert!(
            String::from_utf8(again.stdout)
                .unwrap()
                .contains("Nothing to update")
        );
    } else {
        assert!(String::from_utf8_lossy(&applied.stderr).contains("destination"));
        assert_eq!(std::fs::read(&db).unwrap(), before);
    }
    std::fs::remove_dir_all(root).unwrap();
}
