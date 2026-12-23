//! v28 UI coherence: whole-app layout, expected library functions and
//! feedback, driven through the production `LibraryApp::ui`. Synthetic only.

use super::*;
use oxidj_library::{LibraryBeat, LibraryCue, LibraryNode, LibrarySnapshot, LibraryTrack};

/// Bot Screen input for the v28 captures. Run with the generated audio folder
/// at `$OXIDJ_V28_CAPTURE_DIR/music` (see the milestone README).
#[test]
#[ignore = "writes a synthetic capture catalog"]
fn seed_v28_capture_catalog() {
    let dir = PathBuf::from(std::env::var("OXIDJ_V28_CAPTURE_DIR").unwrap());
    let mut catalog = Catalog::open(dir.join("library.sqlite")).unwrap();
    let rows = [
        ("Paper Lanterns", "Mira Vale", "Night Shift", 124, "8A"),
        ("Glass Harbour", "Mira Vale", "Night Shift", 126, "9A"),
        ("Low Tide Signal", "Otto Kern", "Coastal Drift", 122, "5A"),
        ("Copper Sky", "Otto Kern", "Coastal Drift", 128, "6A"),
        ("Velvet Circuit", "June Arcade", "Soft Machines", 125, "7A"),
        ("Northbound", "June Arcade", "Soft Machines", 127, "4A"),
        ("Second Sunrise", "Halden & Roe", "Daybreak", 120, "10A"),
        ("Slow Orbit", "Halden & Roe", "Daybreak", 118, "2A"),
        ("Concrete Garden", "Tessellate", "Grid City", 130, "1A"),
        ("Midnight Tram", "Tessellate", "Grid City", 132, "12A"),
    ];
    let mut files: Vec<_> = std::fs::read_dir(dir.join("music"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let tracks = rows
        .iter()
        .zip(&files)
        .enumerate()
        .map(|(i, ((title, artist, album, bpm, key), path))| {
            let seconds = 150 + (i as u32 * 37) % 90;
            let beat = 60_000.0 / f64::from(*bpm);
            let bar = |n: f64| (n * 4.0 * beat) as u32;
            let cue =
                |n: Option<u32>, bars: f64, end: Option<f64>, name: &str, colour| LibraryCue {
                    hot_cue: n,
                    start_ms: bar(bars),
                    end_ms: end.map(bar),
                    name: name.into(),
                    colour,
                };
            LibraryTrack {
                title: (*title).into(),
                artist: Some((*artist).into()),
                album: Some((*album).into()),
                genre: Some("House".into()),
                key: Some((*key).into()),
                tempo_hundredths_bpm: bpm * 100,
                duration_seconds: seconds,
                location: oxidj_application::location_uri(path.to_str().unwrap()).0,
                beat_grid: (0..(f64::from(seconds) * 1000.0 / beat) as u32)
                    .map(|n| LibraryBeat {
                        time_ms: (f64::from(n) * beat).round() as u32,
                        tempo_hundredths_bpm: bpm * 100,
                        beat_in_bar: (n % 4 + 1) as u8,
                    })
                    .collect(),
                cues: vec![
                    cue(None, 0.0, None, "", None),
                    cue(Some(1), 8.0, None, "Beat in", Some([0x2e, 0xcc, 0x71])),
                    cue(Some(2), 32.0, None, "Break", Some([0x34, 0x98, 0xdb])),
                    cue(Some(3), 48.0, Some(52.0), "Loop", Some([0xe6, 0x7e, 0x22])),
                ],
                ..Default::default()
            }
        })
        .collect();
    let list = |name: &str, members: &[usize]| LibraryNode::Playlist {
        name: name.into(),
        members: members.to_vec(),
    };
    catalog
        .import_library(&LibrarySnapshot {
            tracks,
            roots: vec![
                LibraryNode::Folder {
                    name: "Club nights".into(),
                    children: vec![
                        list("Warm-up", &[7, 6, 2, 0]),
                        list("Peak time", &[4, 1, 5, 3, 8, 9]),
                    ],
                },
                list("Favourites", &[0, 4, 9]),
            ],
        })
        .unwrap();
    let report = catalog.import_audio_directory(dir.join("music")).unwrap();
    assert!(report.complete);
    for track in catalog.list_tracks().unwrap() {
        oxidj_application::analyze_track_waveform(&mut catalog, track.id, false).unwrap();
    }
}
