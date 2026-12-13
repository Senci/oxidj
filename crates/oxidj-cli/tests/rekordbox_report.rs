#[cfg(target_os = "linux")]
use std::{
    fs,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "linux")]
#[test]
fn guarded_xml_reports_survive_stdout_failures() {
    let dir = std::env::temp_dir().join(format!(
        "oxidj-report-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/tests/fixtures/rekordbox-a1/F-02/source.bin"
    ))
    .unwrap()
    .replacen(
        "TrackID=\"100\" Name=\"A\"",
        "TrackID=\"100\" Name=\"A\" Comments=\"old\"",
        1,
    );
    let input = dir.join("input.xml");
    fs::write(&input, &source).unwrap();
    for action in ["edit-track-comments", "rename-playlist"] {
        for mode in ["normal", "pipe", "full", "existing"] {
            let dest = dir.join(format!("{action}-{mode}.xml"));
            if mode == "existing" {
                fs::write(&dest, b"sentinel").unwrap();
            }
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidj-cli"));
            cmd.args(["rekordbox", action, "--xml"])
                .arg(&input)
                .arg("--output")
                .arg(&dest);
            if action == "edit-track-comments" {
                cmd.args([
                    "--track-id",
                    "100",
                    "--expected-comments",
                    "old",
                    "--comments",
                    "new",
                ]);
            } else {
                cmd.args([
                    "--playlist-index",
                    "0",
                    "--expected-name",
                    "House",
                    "--name",
                    "New House",
                ]);
            }
            if mode == "pipe" {
                let (read, write) = std::io::pipe().unwrap();
                drop(read);
                cmd.stdout(Stdio::from(write));
            }
            if mode == "full" {
                cmd.stdout(Stdio::from(
                    fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/full")
                        .unwrap(),
                ));
            }
            let result = cmd.stderr(Stdio::piped()).output().unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            match mode {
                "normal" => {
                    assert_eq!(result.status.code(), Some(0), "{stderr}");
                    let expected = if action == "edit-track-comments" {
                        "Changed Comments for track[100]: \"old\" to \"new\"\n"
                    } else {
                        "Renamed playlist[0]: \"House\" to \"New House\"\n"
                    };
                    assert_eq!(String::from_utf8_lossy(&result.stdout), expected);
                }
                "pipe" => {
                    assert_eq!(result.status.code(), Some(0), "{stderr}");
                    assert!(stderr.is_empty());
                }
                "full" => {
                    assert_eq!(result.status.code(), Some(1), "{stderr}");
                    assert!(
                        stderr.contains(&format!("{action} succeeded but report failed")),
                        "{stderr}"
                    );
                }
                _ => {
                    assert_eq!(result.status.code(), Some(1), "{stderr}");
                    assert!(
                        stderr.contains("refusing to overwrite existing output"),
                        "{stderr}"
                    );
                    assert_eq!(fs::read(&dest).unwrap(), b"sentinel");
                }
            }
            assert_eq!(fs::read(&input).unwrap(), source.as_bytes());
            if mode != "existing" {
                let script = "import sys,xml.etree.ElementTree as E\na=E.parse(sys.argv[1]).getroot(); b=E.parse(sys.argv[2]).getroot()\nif sys.argv[3]=='edit-track-comments':\n t=next(t for t in a.find('COLLECTION') if t.get('TrackID')=='100'); assert t.get('Comments')=='old'; t.set('Comments','new')\nelse:\n n=a.find('./PLAYLISTS/NODE/NODE/NODE'); assert n.get('Name')=='House'; n.set('Name','New House')\ndef tree(x): return (x.tag,sorted(x.attrib.items()),[tree(c) for c in x])\nassert tree(a)==tree(b)";
                assert!(
                    Command::new("python3")
                        .args(["-c", script])
                        .arg(&input)
                        .arg(&dest)
                        .arg(action)
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn planned_xml_edits_commit_before_reporting() {
    let dir = std::env::temp_dir().join(format!(
        "oxidj-planned-report-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/tests/fixtures/f07-position-mark-delete/source.xml"
    ))
    .unwrap();
    let input = dir.join("input.xml");
    fs::write(&input, &source).unwrap();
    for (action, args, planned, old, new) in [
        (
            "edit-position",
            ["--mark-index", "0", "--expected-start", "5", "--start", "4"],
            "Planned: TrackID=700 POSITION_MARK[0].Start 5 to 4",
            "Type=\"4\" Start=\"5\" Num=\"0\"",
            "Type=\"4\" Start=\"4\" Num=\"0\"",
        ),
        (
            "edit-tempo",
            [
                "--tempo-index",
                "1",
                "--expected-bpm",
                "132",
                "--bpm",
                "133",
            ],
            "Planned: TrackID=700 TEMPO[1].Bpm 132 to 133",
            "Inizio=\"16\" Bpm=\"132\"",
            "Inizio=\"16\" Bpm=\"133\"",
        ),
        (
            "edit-tempo-start",
            [
                "--tempo-index",
                "1",
                "--expected-start",
                "16",
                "--start",
                "17",
            ],
            "Planned: TrackID=700 TEMPO[1].Inizio 16 to 17",
            "Inizio=\"16\" Bpm=\"132\"",
            "Inizio=\"17\" Bpm=\"132\"",
        ),
    ] {
        assert_eq!(source.matches(old).count(), 1);
        let expected = source.replacen(old, new, 1);
        for mode in ["normal", "pipe", "full"] {
            let dest = dir.join(format!("{action}-{mode}.xml"));
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidj-cli"));
            cmd.args(["rekordbox", action, "--xml"])
                .arg(&input)
                .arg("--output")
                .arg(&dest)
                .args(["--track-id", "700"])
                .args(args);
            if mode == "pipe" {
                let (read, write) = std::io::pipe().unwrap();
                drop(read);
                cmd.stdout(Stdio::from(write));
            } else if mode == "full" {
                cmd.stdout(Stdio::from(
                    fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/full")
                        .unwrap(),
                ));
            }
            let result = cmd.stderr(Stdio::piped()).output().unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            match mode {
                "normal" => {
                    assert_eq!(result.status.code(), Some(0), "{action}: {stderr}");
                    assert!(stderr.is_empty(), "{action}: {stderr}");
                    assert_eq!(
                        result.stdout,
                        format!("{planned}\nWrote new XML: {}\n", dest.display()).as_bytes()
                    );
                }
                "pipe" => {
                    assert_eq!(result.status.code(), Some(0), "{action}: {stderr}");
                    assert!(stderr.is_empty(), "{action}: {stderr}");
                }
                "full" => {
                    assert_eq!(result.status.code(), Some(1), "{action}: {stderr}");
                    assert!(
                        stderr.contains(&format!("{action} succeeded but report failed")),
                        "{stderr}"
                    );
                }
                _ => unreachable!(),
            }
            assert_eq!(
                fs::read(&input).unwrap(),
                source.as_bytes(),
                "{action} {mode}"
            );
            assert_eq!(
                fs::read(&dest).unwrap(),
                expected.as_bytes(),
                "{action} {mode}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
