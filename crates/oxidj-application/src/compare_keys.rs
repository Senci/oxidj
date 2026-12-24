//! Read-only aggregate comparison, never a vendor-ground-truth accuracy claim.
use crate::tempo::{KEY_ALGORITHM, analyze_key_file};
use oxidj_core::key::Key;
use oxidj_library::Catalog;
use std::path::Path;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct KeyComparison {
    pub equal: usize,
    pub relative: usize,
    pub fifth: usize,
    pub other: usize,
    pub absent: usize,
    pub unavailable: usize,
    pub unrecognized_imported: usize,
}
impl KeyComparison {
    pub fn compared(&self) -> usize {
        self.equal + self.relative + self.fifth + self.other + self.absent
    }
}

/// Imported Camelot labels and common major/minor note spellings. Only for
/// comparison: never normalizes, edits or exports an imported value.
fn imported_key(text: &str) -> Option<Key> {
    let normalized = text
        .trim()
        .replace('♯', "#")
        .replace('♭', "b")
        .to_lowercase();
    let names = [
        "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b",
    ];
    let flats = [
        "c", "db", "d", "eb", "e", "f", "gb", "g", "ab", "a", "bb", "b",
    ];
    for t in 0..12 {
        for (key, mode) in [(Key::Major(t), "major"), (Key::Minor(t), "minor")] {
            if key.camelot()?.to_lowercase() == normalized {
                return Some(key);
            }
            for name in [names[t as usize], flats[t as usize]] {
                if normalized == format!("{name} {mode}")
                    || normalized == format!("{name}{}", if mode == "minor" { "m" } else { "" })
                {
                    return Some(key);
                }
            }
        }
    }
    None
}

fn classify(report: &mut KeyComparison, imported: Option<Key>, suggested: Option<Key>) {
    let Some(suggested) = suggested else {
        report.absent += 1;
        return;
    };
    let Some(imported) = imported else {
        report.unrecognized_imported += 1;
        return;
    };
    if imported == suggested {
        report.equal += 1;
        return;
    }
    let parts = |k| match k {
        Key::Major(t) => (t, false),
        Key::Minor(t) => (t, true),
    };
    let (a, am) = parts(imported);
    let (b, bm) = parts(suggested);
    if am != bm && ((am && (a + 3) % 12 == b) || (!am && (a + 9) % 12 == b)) {
        report.relative += 1;
    } else if am == bm && matches!((b + 12 - a) % 12, 5 | 7) {
        report.fifth += 1;
    } else {
        report.other += 1;
    }
}

/// Reuse verified saved results; otherwise run the unchanged estimator only in
/// memory. No reference creation, migration, key/grid storage or media writes.
/// Read/decode/source-change failures are counted, without titles or paths.
pub fn compare_catalog_keys(db: impl AsRef<Path>) -> Result<KeyComparison, String> {
    let catalog = Catalog::open_read_only_snapshot(db).map_err(|_| {
        "could not open no-write snapshot; use a closed, checkpointed current-schema catalog"
            .to_owned()
    })?;
    let own = catalog
        .own_track_ids()
        .map_err(|_| "could not read catalog".to_owned())?;
    let tracks = catalog
        .library_snapshot()
        .map_err(|_| "could not read catalog".to_owned())?
        .tracks;
    let mut report = KeyComparison::default();
    for (p, track) in tracks.iter().enumerate() {
        if own.contains_key(&p) {
            continue;
        }
        let Some(label) = track.key.as_deref().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let Some(imported) = imported_key(label) else {
            report.unrecognized_imported += 1;
            continue;
        };
        let Some((path, id)) = catalog
            .library_audio_path(&track.location)
            .map_err(|_| "could not resolve catalog audio".to_owned())?
        else {
            report.unavailable += 1;
            continue;
        };
        let Ok((before, _)) = oxidj_library::file_sha256(&path) else {
            report.unavailable += 1;
            continue;
        };
        let saved = id
            .map(|id| catalog.track_key(id))
            .transpose()
            .map_err(|_| "could not read stored keys".to_owned())?
            .flatten()
            .filter(|s| s.algorithm == KEY_ALGORITHM && s.source_sha256 == before);
        let result = if let Some(saved) = saved {
            Ok(saved.key)
        } else {
            analyze_key_file(&path)
        };
        let Ok(suggestion) = result else {
            report.unavailable += 1;
            continue;
        };
        if !oxidj_library::file_sha256(&path).is_ok_and(|(after, _)| after == before) {
            report.unavailable += 1;
            continue;
        }
        classify(&mut report, Some(imported), suggestion);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_names_and_relations_cover_the_whole_wheel() {
        for t in 0..12 {
            for k in [Key::Major(t), Key::Minor(t)] {
                assert_eq!(imported_key(k.camelot().unwrap()), Some(k));
                assert_eq!(imported_key(&k.to_string()), Some(k));
                let mut r = KeyComparison::default();
                let (relative, fifth) = match k {
                    Key::Major(t) => (Key::Minor((t + 9) % 12), Key::Major((t + 7) % 12)),
                    Key::Minor(t) => (Key::Major((t + 3) % 12), Key::Minor((t + 7) % 12)),
                };
                classify(&mut r, Some(k), Some(k));
                classify(&mut r, Some(k), Some(relative));
                classify(&mut r, Some(k), Some(fifth));
                classify(&mut r, Some(k), None);
                assert_eq!((r.equal, r.relative, r.fifth, r.absent), (1, 1, 1, 1));
            }
        }
        assert_eq!(imported_key("Db minor"), Some(Key::Minor(1)));
        assert_eq!(imported_key("nonsense"), None);
    }
}
