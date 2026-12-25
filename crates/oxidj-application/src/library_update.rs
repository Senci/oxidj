//! Update the open catalog from the same read-only PDB/ANLZ adapter as import.
use super::*;
use oxidj_library::LibraryUpdateReview;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct RekordboxUpdateReview {
    pub library: LibraryUpdateReview,
    source: PathBuf,
    catalog: PathBuf,
    witness: SourceWitness,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceWitness {
    pdb: [u8; 32],
    analysis: Vec<(Vec<String>, Option<[u8; 32]>)>,
}
fn read_update_source(
    pdb: &Path,
) -> Result<(LibrarySnapshot, SourceWitness), LibraryWorkflowError> {
    let before = read_source(pdb)?;
    let mut preview = oxidj_rekordbox::parse_pdb(&before)
        .map_err(|_| fail("PDB source was rejected by the read-only preview"))?;
    let root = device_root(pdb);
    let mut analysis = Vec::new();
    oxidj_rekordbox::attach_analysis_with(&mut preview, |parts| {
        use oxidj_rekordbox::AnalysisRead;
        let result = if let Some(root) = &root {
            let path = parts.iter().fold(root.clone(), |p, c| p.join(c));
            match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => AnalysisRead::NotFound,
                Ok(m) if m.is_file() && m.len() <= oxidj_rekordbox::ANLZ_MAX_BYTES as u64 => {
                    std::fs::read(path)
                        .map(AnalysisRead::Found)
                        .unwrap_or(AnalysisRead::Failed)
                }
                _ => AnalysisRead::Failed,
            }
        } else {
            AnalysisRead::Failed
        };
        let digest = match &result {
            AnalysisRead::Found(bytes) => Some(Sha256::digest(bytes).into()),
            _ => None,
        };
        analysis.push((parts.iter().map(|s| (*s).into()).collect(), digest));
        result
    });
    if read_source(pdb)? != before {
        return Err(fail("source changed; review again"));
    }
    let (snapshot, _) = library_from_pdb_preview(&preview)?;
    Ok((
        snapshot,
        SourceWitness {
            pdb: Sha256::digest(&before).into(),
            analysis,
        },
    ))
}
pub fn review_library_from_pdb(
    pdb: impl AsRef<Path>,
    catalog: impl AsRef<Path>,
) -> Result<RekordboxUpdateReview, LibraryWorkflowError> {
    let source = pdb
        .as_ref()
        .canonicalize()
        .map_err(|_| fail("source could not be read"))?;
    let catalog = catalog
        .as_ref()
        .canonicalize()
        .map_err(|_| fail("open library does not exist"))?;
    let (snapshot, witness) = read_update_source(&source)?;
    let db = Catalog::open_read_only(&catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let library = db
        .review_library_update(&snapshot)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    Ok(RekordboxUpdateReview {
        library,
        source,
        catalog,
        witness,
    })
}

pub fn apply_library_from_pdb(
    review: &RekordboxUpdateReview,
    chosen: &[Vec<String>],
) -> Result<bool, LibraryWorkflowError> {
    apply_update_checked(review, chosen, crate::import_destination::verify)
}
fn catalog_error(e: oxidj_library::CatalogError) -> LibraryWorkflowError {
    LibraryWorkflowError(e.to_string())
}
fn storage_error(e: LibraryWorkflowError) -> oxidj_library::CatalogError {
    oxidj_library::CatalogError::Cleanup(std::io::Error::other(e.0))
}
fn verify_source(review: &RekordboxUpdateReview) -> Result<(), LibraryWorkflowError> {
    if read_update_source(&review.source)?.1 != review.witness {
        return Err(fail("source changed; review again"));
    }
    Ok(())
}
fn apply_update_checked(
    review: &RekordboxUpdateReview,
    chosen: &[Vec<String>],
    local: impl Fn(&Path) -> bool,
) -> Result<bool, LibraryWorkflowError> {
    apply_update_with(
        review,
        chosen,
        local,
        || safety_copy(review),
        || verify_source(review),
    )
}
fn apply_update_with(
    review: &RekordboxUpdateReview,
    chosen: &[Vec<String>],
    local: impl Fn(&Path) -> bool,
    backup: impl FnOnce() -> Result<(), LibraryWorkflowError>,
    final_check: impl FnOnce() -> Result<(), LibraryWorkflowError>,
) -> Result<bool, LibraryWorkflowError> {
    verify_source(review)?;
    if !review.library.has_changes(chosen) {
        Catalog::open_read_only(&review.catalog)
            .map_err(catalog_error)?
            .verify_library_update_review(&review.library)
            .map_err(catalog_error)?;
        return Ok(false);
    }
    let parent = review
        .catalog
        .parent()
        .ok_or_else(|| fail("library directory is missing"))?;
    if device_root(&review.source).is_some_and(|root| parent.starts_with(root)) {
        return Err(fail("destination must be outside the source device"));
    }
    if !local(parent) {
        return Err(fail(crate::import_destination::REFUSAL));
    }
    // Preflight the existing current-schema library read-only before opening a
    // write-capable connection (never migrate an unrelated database).
    let mut db = Catalog::open_for_library_update(&review.catalog).map_err(catalog_error)?;
    db.apply_library_update_checked(
        &review.library,
        chosen,
        || {
            verify_source(review).map_err(storage_error)?;
            backup().map_err(storage_error)
        },
        || final_check().map_err(storage_error),
    )
    .map_err(catalog_error)
}
fn backup_path(catalog: &Path) -> Result<PathBuf, LibraryWorkflowError> {
    let mut name = catalog
        .file_stem()
        .ok_or_else(|| fail("library name is missing"))?
        .to_os_string();
    name.push(".before-rekordbox-update.sqlite");
    Ok(catalog.with_file_name(name))
}
fn receipt(catalog: &Path, copy: &Path) -> Result<Vec<u8>, LibraryWorkflowError> {
    let (digest, _) =
        oxidj_library::file_sha256(copy).map_err(|_| fail("safety copy could not be verified"))?;
    let mut out = b"OxiDJ Rekordbox update safety copy v1\n".to_vec();
    let path = catalog.as_os_str().as_encoded_bytes();
    out.extend_from_slice(&(path.len() as u64).to_le_bytes());
    out.extend_from_slice(path);
    out.extend_from_slice(&digest);
    Ok(out)
}
fn free_space(parent: &Path) -> Result<u64, LibraryWorkflowError> {
    let out = std::process::Command::new("df")
        .args(["-B1", "--output=avail", "--"])
        .arg(parent)
        .output()
        .map_err(|_| fail("free space could not be checked"))?;
    if !out.status.success() {
        return Err(fail("free space could not be checked"));
    }
    std::str::from_utf8(&out.stdout)
        .ok()
        .and_then(|s| s.split_whitespace().last()?.parse().ok())
        .ok_or_else(|| fail("free space could not be checked"))
}
fn safety_copy(review: &RekordboxUpdateReview) -> Result<(), LibraryWorkflowError> {
    let catalog = &review.catalog;
    let parent = catalog.parent().unwrap();
    let copy = backup_path(catalog)?;
    let mut marker = copy.as_os_str().to_os_string();
    marker.push(".oxidj-owner");
    let marker = PathBuf::from(marker);
    let old = std::fs::symlink_metadata(&copy).ok();
    if let Some(meta) = old {
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || catalog_files(&copy)[1..].iter().any(|p| p.exists())
        {
            return Err(fail(
                "existing safety-copy path is not our closed predecessor",
            ));
        }
        let meta = std::fs::symlink_metadata(&marker)
            .map_err(|_| fail("existing safety copy has no ownership receipt"))?;
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || read_source(&marker)? != receipt(catalog, &copy)?
        {
            return Err(fail("existing safety copy is not our predecessor"));
        }
    } else if marker.symlink_metadata().is_ok() {
        return Err(fail(
            "orphan safety-copy receipt; preserve it and move it aside",
        ));
    }
    let size = catalog_files(catalog)
        .iter()
        .filter_map(|p| p.metadata().ok())
        .map(|m| m.len())
        .sum::<u64>();
    if free_space(parent)? < size.saturating_mul(3).saturating_add(1024 * 1024) {
        return Err(fail("not enough free space for the safety copy and update"));
    }
    let stage = ImportStage::new(parent)?;
    let staged = stage.0.join("catalog.sqlite");
    Catalog::backup_from(catalog, &staged).map_err(catalog_error)?;
    Catalog::open_read_only(&staged)
        .map_err(catalog_error)?
        .verify_library_update_review(&review.library)
        .map_err(catalog_error)?;
    let ownership = receipt(catalog, &staged)?;
    let staged_marker = stage.0.join("owner");
    std::fs::write(&staged_marker, ownership)
        .map_err(|_| fail("safety-copy receipt could not be written"))?;
    std::fs::File::open(&staged)
        .and_then(|f| f.sync_all())
        .map_err(|_| fail("safety copy could not be flushed"))?;
    std::fs::File::open(&staged_marker)
        .and_then(|f| f.sync_all())
        .map_err(|_| fail("safety-copy receipt could not be flushed"))?;
    if copy.exists() {
        if read_source(&marker)? != receipt(catalog, &copy)? {
            return Err(fail("safety-copy predecessor changed"));
        }
        std::fs::rename(&staged, &copy)
            .map_err(|_| fail("safety copy could not replace its predecessor"))?;
    } else {
        std::fs::hard_link(&staged, &copy)
            .map_err(|_| fail("safety copy could not be published without overwriting"))?;
    }
    std::fs::rename(&staged_marker, &marker)
        .map_err(|_| fail("safety-copy receipt could not be published"))?;
    std::fs::File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(|_| fail("safety-copy directory could not be flushed"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const ANLZ_A: &str = "/PIONEER/USBANLZ/P001/0000002A/ANLZ0000.DAT";
    const ANLZ_B: &str = "/PIONEER/USBANLZ/P001/00000007/ANLZ0000.DAT";
    include!("../../oxidj-cli/tests/support/library_pdb_fixture.rs");
    #[test]
    fn update_does_not_create_or_migrate_a_replaced_or_missing_catalog() {
        for missing in [false, true] {
            let (root, pdb, catalog) = fixture(if missing { "missing" } else { "replaced" });
            let review = review_library_from_pdb(&pdb, &catalog).unwrap();
            std::fs::remove_file(&catalog).unwrap();
            if !missing {
                std::fs::write(&catalog, []).unwrap();
            }
            assert!(apply_update_checked(&review, &[], |_| true).is_err());
            if missing {
                assert!(!catalog.exists());
            } else {
                assert!(std::fs::read(&catalog).unwrap().is_empty());
            }
            assert!(!backup_path(&catalog).unwrap().exists());
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    fn fixture(label: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("oxidj-update-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pdb = root.join("export.pdb");
        let catalog = root.join("library.sqlite");
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        drop(Catalog::open(&catalog).unwrap());
        (root, pdb, catalog)
    }
    #[test]
    fn update_refuses_stale_source_destination_and_unowned_copy_without_changes() {
        for mode in ["source", "destination", "unowned", "space", "before-commit"] {
            let (root, pdb, catalog) = fixture(mode);
            let review = review_library_from_pdb(&pdb, &catalog).unwrap();
            let before = std::fs::read(&catalog).unwrap();
            if mode == "source" {
                std::fs::write(&pdb, b"changed").unwrap();
            }
            if mode == "unowned" {
                std::fs::write(backup_path(&catalog).unwrap(), b"precious").unwrap();
            }
            let result = apply_update_with(
                &review,
                &[],
                |_| mode != "destination",
                || {
                    if mode == "space" {
                        Err(fail("not enough free space"))
                    } else {
                        safety_copy(&review)
                    }
                },
                || {
                    if mode == "before-commit" {
                        Err(fail("injected before commit"))
                    } else {
                        verify_source(&review)
                    }
                },
            );
            assert!(result.is_err(), "{mode}");
            assert_eq!(std::fs::read(&catalog).unwrap(), before, "{mode}");
            assert!(
                Catalog::open_read_only(&catalog)
                    .unwrap()
                    .library_snapshot()
                    .unwrap()
                    .tracks
                    .is_empty()
            );
            if mode == "unowned" {
                assert_eq!(
                    std::fs::read(backup_path(&catalog).unwrap()).unwrap(),
                    b"precious"
                );
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn update_replaces_only_its_verified_predecessor_and_keeps_source_bytes() {
        let (root, pdb, catalog) = fixture("owned-predecessor");
        let source_bytes = std::fs::read(&pdb).unwrap();
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        apply_update_checked(&review, &[], |_| true).unwrap();
        let copy = backup_path(&catalog).unwrap();
        let original = std::fs::read(&copy).unwrap();
        let mut snapshot = Catalog::open_read_only(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap();
        snapshot.tracks[0].title = "OxiDJ imported-row edit".into();
        let mut writer = Catalog::open(&catalog).unwrap();
        let local = writer.review_library_update(&snapshot).unwrap();
        writer.apply_library_update(&local, &[], || Ok(())).unwrap();
        drop(writer);
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        apply_update_checked(&review, &[], |_| true).unwrap();
        assert_ne!(std::fs::read(&copy).unwrap(), original);
        assert_eq!(
            Catalog::open_read_only(&copy)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            snapshot
        );
        assert_eq!(std::fs::read(&pdb).unwrap(), source_bytes);
        std::fs::write(&copy, b"externally modified backup").unwrap();
        let mut snapshot = Catalog::open_read_only(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap();
        snapshot.tracks[0].title = "edit again".into();
        let mut writer = Catalog::open(&catalog).unwrap();
        let local = writer.review_library_update(&snapshot).unwrap();
        writer.apply_library_update(&local, &[], || Ok(())).unwrap();
        drop(writer);
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        assert!(apply_update_checked(&review, &[], |_| true).is_err());
        assert_eq!(std::fs::read(&copy).unwrap(), b"externally modified backup");
        assert_eq!(
            Catalog::open_read_only(&catalog)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            snapshot
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn update_detects_changed_analysis_bytes() {
        let (root, _, catalog) = fixture("anlz-stale");
        let pdb = root.join("device/PIONEER/rekordbox/export.pdb");
        std::fs::create_dir_all(pdb.parent().unwrap()).unwrap();
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        let analysis = root.join("device").join(ANLZ_A.trim_start_matches('/'));
        std::fs::create_dir_all(analysis.parent().unwrap()).unwrap();
        std::fs::write(&analysis, b"unresolved original").unwrap();
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        std::fs::write(&analysis, b"changed").unwrap();
        assert!(apply_update_checked(&review, &[], |_| true).is_err());
        assert!(!backup_path(&catalog).unwrap().exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn update_pdb_apply_creates_verified_copy_and_second_apply_makes_no_copy() {
        let root = std::env::temp_dir().join(format!(
            "oxidj-v35-apply-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let pdb = root.join("export.pdb");
        let catalog = root.join("library.sqlite");
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        drop(Catalog::open(&catalog).unwrap());
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        assert!(apply_update_checked(&review, &[], |_| true).unwrap());
        let backup = root.join("library.before-rekordbox-update.sqlite");
        Catalog::open_read_only(&backup)
            .unwrap()
            .verify_library_update_review(&review.library)
            .unwrap();
        let bytes = std::fs::read(&backup).unwrap();
        let second = review_library_from_pdb(&pdb, &catalog).unwrap();
        assert!(
            !apply_update_checked(&second, &[], |_| panic!("no-op needs no destination check"))
                .unwrap()
        );
        assert_eq!(std::fs::read(&backup).unwrap(), bytes);
        assert_eq!(
            Catalog::open_read_only(&catalog)
                .unwrap()
                .library_snapshot()
                .unwrap()
                .tracks
                .len(),
            3
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_pdb_review_reads_source_without_writing_catalog_or_backup() {
        let root = std::env::temp_dir().join(format!(
            "oxidj-v35-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let pdb = root.join("export.pdb");
        let catalog = root.join("library.sqlite");
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        drop(Catalog::open(&catalog).unwrap());
        let before = std::fs::read(&catalog).unwrap();
        let review = review_library_from_pdb(&pdb, &catalog).unwrap();
        assert_eq!(review.library.counts.new_tracks, 3);
        assert_eq!(std::fs::read(&catalog).unwrap(), before);
        assert!(!root.join("library.before-rekordbox-update.sqlite").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
