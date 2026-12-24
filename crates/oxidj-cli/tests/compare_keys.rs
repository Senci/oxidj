use oxidj_core::key::Key;
use oxidj_library::{Catalog, LibrarySnapshot, LibraryTrack};
use quick_xml as _;
use std::process::Command;

#[test]
fn comparison_is_aggregate_only_read_only_and_export_bytes_ignore_suggestions() {
    let root = std::env::temp_dir().join(format!(
        "oxidj-key-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let db = root.join("catalog.sqlite");
    let mut c = Catalog::open(&db).unwrap();
    let mut tracks = Vec::new();
    let mut ids = Vec::new();
    for i in 0..9 {
        let path = root.join(format!("private-{i}.wav"));
        // Valid one-second silent WAV; no generated musical material.
        let mut wav = b"RIFF".to_vec();
        wav.extend(16036_u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(16000_u32.to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(16000_u32.to_le_bytes());
        wav.resize(16044, 0);
        std::fs::write(&path, wav).unwrap();
        let (sha, len) = oxidj_library::file_sha256(&path).unwrap();
        let id = if i < 5 {
            Some(
                c.insert_track(&format!("op-{i}"), path.to_str().unwrap(), sha, len)
                    .unwrap()
                    .id,
            )
        } else {
            None
        };
        ids.push((id, sha));
        tracks.push(LibraryTrack {
            title: format!("PRIVATE TITLE {i}"),
            key: Some(if i == 8 { "unknown label" } else { "8B" }.into()),
            location: format!("file://localhost{}", path.display()),
            duration_seconds: 1,
            ..Default::default()
        });
    }
    c.import_library(&LibrarySnapshot {
        tracks,
        roots: vec![],
    })
    .unwrap();
    drop(c);
    let plain = root.join("plain.xml");
    oxidj_application::export_library_xml(&db, &plain, None, false).unwrap();
    let mut c = Catalog::open(&db).unwrap();
    for ((id, sha), key) in ids.iter().zip([
        Some(Key::Major(0)),
        Some(Key::Minor(9)),
        Some(Key::Major(7)),
        Some(Key::Major(1)),
        None,
    ]) {
        c.store_track_key(id.unwrap(), *sha, oxidj_application::KEY_ALGORITHM, key)
            .unwrap();
    }
    drop(c);
    std::fs::remove_file(root.join("private-6.wav")).unwrap();
    std::fs::write(root.join("private-7.wav"), b"not audio").unwrap();
    let db_before = std::fs::read(&db).unwrap();
    let listing_before = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
        .args(["catalog", "compare-keys", "--db"])
        .arg(&db)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text,
        "Compared: 6\nEqual: 1\nRelative: 1\nFifth: 1\nOther: 1\nAbsent: 2\nUnavailable: 2\nUnrecognizedImported: 1\n"
    );
    assert!(out.stderr.is_empty());
    assert_eq!(std::fs::read(&db).unwrap(), db_before);
    assert_eq!(
        std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>(),
        listing_before
    );
    let with_keys = root.join("keys.xml");
    let report = oxidj_application::export_library_xml(&db, &with_keys, None, false).unwrap();
    assert_eq!(
        std::fs::read(&plain).unwrap(),
        std::fs::read(&with_keys).unwrap()
    );
    assert_eq!(report.key_suggestions_not_exported, 4);
    std::fs::remove_dir_all(root).unwrap();
}
