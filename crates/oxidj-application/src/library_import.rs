//! M7 slice: import a DeviceSQL PDB preview into a new local catalog, and export a
//! catalog's imported library as a new Rekordbox XML file. This layer composes the
//! adapter previews with library handlers; the library never sees adapter types.
//! Reports carry aggregate counts and booleans only — never names, paths or IDs.

#[path = "library_update.rs"]
mod update;
pub use update::{RekordboxUpdateReview, apply_library_from_pdb, review_library_from_pdb};

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use oxidj_library::{
    Catalog, LibraryBeat, LibraryCounts, LibraryCue, LibraryNode, LibrarySnapshot, LibraryTrack,
    VendorWaveform,
};
use oxidj_rekordbox::{
    LIBRARY_XML_NOT_WRITTEN_TRACK_ATTRIBUTES, LIBRARY_XML_NOT_WRITTEN_TRACK_ELEMENTS,
    LIBRARY_XML_OPTIONAL_TRACK_ATTRIBUTES, LIBRARY_XML_OPTIONAL_TRACK_ELEMENTS, LibraryXmlMark,
    LibraryXmlNode, LibraryXmlTempo, LibraryXmlTrack, PdbNodeId, PdbPreview,
};

/// The track's ANLZ waveforms as vendor-derived catalog data (never computed peaks).
fn vendor_waveforms(track: &oxidj_rekordbox::PdbTrackPreview) -> Vec<VendorWaveform> {
    let detail = track.waveform_detail.as_ref().map(|columns| {
        VendorWaveform::RekordboxDetail(columns.iter().map(|c| [c.height, c.whiteness]).collect())
    });
    let colour = track.colour_waveform_detail.as_ref().map(|columns| {
        VendorWaveform::RekordboxColourDetail(
            columns
                .iter()
                .map(|c| [c.red, c.green, c.blue, c.height])
                .collect(),
        )
    });
    detail.into_iter().chain(colour).collect()
}

/// A fail-closed import/export refusal. Messages never contain source values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryWorkflowError(pub String);
impl std::fmt::Display for LibraryWorkflowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LibraryWorkflowError {}

fn fail(message: &str) -> LibraryWorkflowError {
    LibraryWorkflowError(message.into())
}

/// Fields a written library cannot carry, as explicit per-field track counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotCarried {
    /// (XML TRACK attribute, number of tracks written without it).
    pub track_attributes: Vec<(&'static str, usize)>,
    /// (XML TRACK child element, number of tracks written without it).
    pub track_elements: Vec<(&'static str, usize)>,
    /// (optional XML TRACK attribute the library carries, number of tracks whose
    /// value was absent — so the attribute was not written). Absent, not dropped.
    pub absent: Vec<(&'static str, usize)>,
    /// (optional XML TRACK child element the library carries, number of tracks
    /// without any — so none was written). Absent, not dropped.
    pub elements_absent: Vec<(&'static str, usize)>,
}

impl NotCarried {
    /// Number of tracks that carry the named optional attribute.
    pub fn carried(&self, attribute: &str, tracks: usize) -> usize {
        tracks
            - self
                .absent
                .iter()
                .chain(&self.elements_absent)
                .find(|(name, _)| *name == attribute)
                .map_or(0, |(_, count)| *count)
    }

    fn of(snapshot: &LibrarySnapshot) -> Self {
        let tracks = snapshot.tracks.len();
        Self {
            track_attributes: LIBRARY_XML_NOT_WRITTEN_TRACK_ATTRIBUTES
                .iter()
                .map(|name| (*name, tracks))
                .collect(),
            track_elements: LIBRARY_XML_NOT_WRITTEN_TRACK_ELEMENTS
                .iter()
                .map(|name| (*name, tracks))
                .collect(),
            absent: LIBRARY_XML_OPTIONAL_TRACK_ATTRIBUTES
                .iter()
                .map(|name| {
                    let present = |t: &LibraryTrack| match *name {
                        "Artist" => t.artist.is_some(),
                        "Album" => t.album.is_some(),
                        "Genre" => t.genre.is_some(),
                        "Size" => t.file_size.is_some(),
                        "DiscNumber" => t.disc_number.is_some(),
                        "TrackNumber" => t.track_number.is_some(),
                        "Year" => t.year.is_some(),
                        "DateAdded" => t.date_added.is_some(),
                        "BitRate" => t.bit_rate.is_some(),
                        "SampleRate" => t.sample_rate.is_some(),
                        "Comments" => t.comments.is_some(),
                        "Rating" => t.rating_stars.is_some(),
                        "Tonality" => t.key.is_some(),
                        "Label" => t.label.is_some(),
                        _ => unreachable!("every optional attribute is mapped"),
                    };
                    (
                        *name,
                        snapshot.tracks.iter().filter(|t| !present(t)).count(),
                    )
                })
                .collect(),
            elements_absent: LIBRARY_XML_OPTIONAL_TRACK_ELEMENTS
                .iter()
                .map(|name| {
                    let present = |t: &LibraryTrack| match *name {
                        "TEMPO" => !t.beat_grid.is_empty(),
                        "POSITION_MARK" => !t.cues.is_empty(),
                        _ => unreachable!("every optional element is mapped"),
                    };
                    (
                        *name,
                        snapshot.tracks.iter().filter(|t| !present(t)).count(),
                    )
                })
                .collect(),
        }
    }
}

/// Read-only OneLibrary aggregate cross-check (counts and booleans only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OneLibraryCrossCheck {
    pub tracks: usize,
    pub playlists: usize,
    pub memberships: usize,
    pub tracks_equal: bool,
    pub playlists_equal: bool,
    pub memberships_equal: bool,
    pub source_unchanged: bool,
}

/// Compare OneLibrary aggregates with the imported PDB counts.
pub fn onelibrary_cross_check(
    counts: &LibraryCounts,
    preview: &crate::OneLibraryPreview,
    source_unchanged: bool,
) -> OneLibraryCrossCheck {
    let memberships = preview.playlists.iter().map(|p| p.track_ids.len()).sum();
    OneLibraryCrossCheck {
        tracks: preview.tracks.len(),
        playlists: preview.playlists.len(),
        memberships,
        tracks_equal: preview.tracks.len() == counts.tracks,
        playlists_equal: preview.playlists.len() == counts.playlists,
        memberships_equal: memberships == counts.memberships,
        source_unchanged,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryImportReport {
    pub counts: LibraryCounts,
    pub not_carried: NotCarried,
    /// (XML TRACK attribute, number of tracks whose source value could not be
    /// interpreted — unknown/ambiguous lookup id or unrecognised encoding). Those
    /// values are not carried and never invented.
    pub unresolved: Vec<(&'static str, usize)>,
    /// Source paths that were not URIs and were percent-encoded as `file://localhost` URIs.
    pub locations_uri_encoded: usize,
    /// Source bytes identical before and after the import.
    pub source_unchanged: bool,
    /// The reopened catalog equals the mapped source library exactly.
    pub catalog_matches_source: bool,
    pub onelibrary: Option<OneLibraryCrossCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryExportReport {
    pub counts: LibraryCounts,
    pub not_carried: NotCarried,
    /// Tracks still exported with a zero duration.
    pub zero_duration_tracks: usize,
    /// The written bytes re-parsed with the XML preview and matched the catalog.
    pub preview_verified: bool,
    /// With `computed_grids`: one decision per collection track. Otherwise one
    /// per used own track (their grids are always considered), in collection order.
    pub computed_grids: Vec<ComputedGridDecision>,
    /// Collection positions (one-based) and exact exported locations of folder tracks.
    pub own_tracks: Vec<(usize, String)>,
    /// Visible titles omitted because an absolute native path cannot name the
    /// exported drive. Membership occurrences are omitted with the track.
    pub left_out_tracks: Vec<String>,
    /// A drive was requested but no single export device could be established.
    pub export_device_unknown: bool,
    /// Stored confident suggestions associated with exported tracks. Local-only:
    /// this count never changes the serialized XML and does not read media.
    pub key_suggestions_not_exported: usize,
    /// Saved cues written, tracks with written cues, imported-slot collisions and conflicting songs.
    pub saved_cues_written: usize,
    /// Saved loops are counted separately from point cues.
    pub saved_loops_written: usize,
    pub saved_loop_tracks: usize,
    pub saved_loops_held_back: usize,
    pub saved_cue_tracks: usize,
    pub saved_cues_held_back: usize,
    pub saved_cue_conflicts: usize,
}

/// Below this analyser confidence a computed grid is not exported; the same
/// threshold as the library UI's "low" confidence badge.
pub const COMPUTED_GRID_MIN_CONFIDENCE: f32 = 0.5;

/// What `--computed-grids` did for one library track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputedGridDecision {
    /// The track has a vendor (Rekordbox) grid; it is exported unchanged.
    VendorKept,
    /// A constant-tempo computed grid, potentially with re-anchors, was written.
    Written,
    /// The computed grid's confidence is below [`COMPUTED_GRID_MIN_CONFIDENCE`].
    LowConfidence,
    /// The matching local track has no computed grid.
    NotAnalyzed,
    /// No local track matches the library location.
    NoMatch,
    /// More than one local track (or library location) matches.
    Ambiguous,
}

impl ComputedGridDecision {
    /// Every decision, in report order.
    pub const ALL: [Self; 6] = [
        Self::Written,
        Self::VendorKept,
        Self::LowConfidence,
        Self::NotAnalyzed,
        Self::NoMatch,
        Self::Ambiguous,
    ];

    /// Stable report label.
    pub fn label(self) -> &'static str {
        match self {
            Self::VendorKept => "VendorGridKept",
            Self::Written => "ComputedGridWritten",
            Self::LowConfidence => "SkippedLowConfidence",
            Self::NotAnalyzed => "SkippedNotAnalyzed",
            Self::NoMatch => "SkippedNoMatch",
            Self::Ambiguous => "SkippedAmbiguous",
        }
    }
}

fn legacy_computed_bpm(grid: &oxidj_core::tempo::TempoGrid) -> f64 {
    let beats = grid.beats_ms();
    if beats.len() < 3 || beats.last().unwrap() - beats[0] < 60_000 {
        return grid.bpm();
    }
    let n = beats.len() as f64;
    let (mut si, mut st, mut sii, mut sit) = (0.0, 0.0, 0.0, 0.0);
    for (i, t) in beats.iter().enumerate() {
        let (i, t) = (i as f64, f64::from(*t));
        (si, st, sii, sit) = (si + i, st + t, sii + i * i, sit + i * t);
    }
    let period = (n * sit - si * st) / (n * sii - si * si);
    let anchor = (st - period * si) / n;
    let residual = beats
        .iter()
        .enumerate()
        .map(|(i, t)| (f64::from(*t) - (anchor + i as f64 * period)).abs())
        .fold(0.0, f64::max);
    if period.is_finite() && period > 0.0 && residual <= 10.0 {
        60_000.0 / period
    } else {
        grid.bpm()
    }
}

#[cfg(test)]
fn export_computed_bpm(grid: &oxidj_core::tempo::TempoGrid) -> f64 {
    oxidj_core::tempo::steady_grid(grid)
        .map_or_else(|| legacy_computed_bpm(grid), |fit| 60_000.0 / fit.period_ms)
}

/// Fill the empty beat grids of `snapshot` from computed grids (M7 slice 5):
/// a constant tempo starting at the first beat, with re-anchors to limit
/// BPM serialization drift. Fill a missing average BPM; vendor grids are
/// never replaced or merged.
#[cfg(test)]
fn add_computed_grids(
    catalog: &Catalog,
    snapshot: &mut LibrarySnapshot,
) -> Result<Vec<ComputedGridDecision>, LibraryWorkflowError> {
    add_selected_computed_grids(catalog, snapshot, |_| true)
}

fn add_selected_computed_grids(
    catalog: &Catalog,
    snapshot: &mut LibrarySnapshot,
    selected: impl Fn(usize) -> bool,
) -> Result<Vec<ComputedGridDecision>, LibraryWorkflowError> {
    use oxidj_library::LibraryComputedGrid as Lookup;
    snapshot
        .tracks
        .iter_mut()
        .enumerate()
        .filter(|(index, _)| selected(*index))
        .map(|(_, track)| {
            if !track.beat_grid.is_empty() {
                return Ok(ComputedGridDecision::VendorKept);
            }
            let lookup = catalog
                .computed_beat_grid_for_library_location(&track.location)
                .map_err(|e| LibraryWorkflowError(e.to_string()))?;
            Ok(match lookup {
                Lookup::NoMatch => ComputedGridDecision::NoMatch,
                Lookup::Ambiguous => ComputedGridDecision::Ambiguous,
                Lookup::NotAnalyzed => ComputedGridDecision::NotAnalyzed,
                Lookup::Found(stored)
                    if stored.grid.confidence() < COMPUTED_GRID_MIN_CONFIDENCE =>
                {
                    ComputedGridDecision::LowConfidence
                }
                Lookup::Found(stored) => {
                    let fit = oxidj_core::tempo::steady_grid(&stored.grid);
                    let true_bpm = fit.map_or_else(
                        || legacy_computed_bpm(&stored.grid),
                        |fit| 60_000.0 / fit.period_ms,
                    );
                    let bpm = (true_bpm * 100.0).round();
                    let first = stored.grid.beats_ms().first().copied();
                    let (Some(first), true) = (first, (1.0..=f64::from(u32::MAX)).contains(&bpm))
                    else {
                        return Err(fail("stored computed grid is invalid"));
                    };
                    let correction = catalog
                        .grid_correction_for_library_location(&track.location, stored.source_sha256)
                        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
                    let (anchor, number) = fit.map_or((f64::from(first), 1), |fit| {
                        fit.start_beat(f64::from(first), correction)
                    });
                    let time_ms = anchor.round().max(0.0) as u32;
                    let count = fit.map_or(stored.grid.beats_ms().len(), |fit| {
                        let last = f64::from(*stored.grid.beats_ms().last().unwrap());
                        (((last - anchor) / fit.period_ms).round() as usize).saturating_add(1)
                    });
                    let tempo_hundredths_bpm = bpm as u32;
                    track.beat_grid = vec![LibraryBeat {
                        time_ms,
                        tempo_hundredths_bpm,
                        beat_in_bar: number,
                    }];
                    let period_error = 6_000_000.0 / bpm - 60_000.0 / true_bpm;
                    let mut anchor_index = 0;
                    for i in 1..count {
                        // Leave half a millisecond for rounding the fitted anchor.
                        if (period_error * (i - anchor_index) as f64).abs() > 0.5 {
                            track.beat_grid.push(LibraryBeat {
                                time_ms: (anchor + i as f64 * 60_000.0 / true_bpm).round() as u32,
                                tempo_hundredths_bpm,
                                beat_in_bar: ((usize::from(number) - 1 + i) % 4 + 1) as u8,
                            });
                            anchor_index = i;
                        }
                    }
                    if track.tempo_hundredths_bpm == 0 {
                        track.tempo_hundredths_bpm = tempo_hundredths_bpm;
                    }
                    ComputedGridDecision::Written
                }
            })
        })
        .collect()
}

/// The `file://localhost/…` location an imported library track records for a
/// local `path` (already-URI paths pass through); `true` when it was encoded.
pub fn location_uri(path: &str) -> (String, bool) {
    if path.starts_with("file://") {
        return (path.to_owned(), false);
    }
    let mut out = String::from("file://localhost");
    if !path.starts_with('/') {
        out.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    (out, true)
}

/// A Windows drive letter (`A`–`Z`, stored upper-case) for Rekordbox XML exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveLetter(char);

impl DriveLetter {
    /// Accept exactly one ASCII letter, case-insensitive; anything else is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        let mut chars = value.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => Some(Self(c.to_ascii_uppercase())),
            _ => None,
        }
    }
}

const DEVICE_RELATIVE: &str = "file://localhost/Contents/";

/// Qualify a device-relative `file://localhost/Contents/…` location with `drive`
/// (`file://localhost/X:/Contents/…`) so Windows Rekordbox can resolve it. Every
/// other location (already drive-qualified, other paths, other hosts) is unchanged.
pub fn drive_qualified_location(location: &str, drive: Option<DriveLetter>) -> String {
    match (drive, location.strip_prefix(DEVICE_RELATIVE)) {
        (Some(DriveLetter(letter)), Some(rest)) => {
            format!("file://localhost/{letter}:/Contents/{rest}")
        }
        _ => location.to_owned(),
    }
}

/// Map a PDB preview to a vendor-neutral library snapshot. Fails closed on duplicate
/// identities, missing member tracks, and nodes unreachable from the root.
pub fn library_from_pdb_preview(
    preview: &PdbPreview,
) -> Result<(LibrarySnapshot, usize), LibraryWorkflowError> {
    let mut index = HashMap::new();
    let mut encoded = 0;
    let mut tracks = Vec::with_capacity(preview.tracks.len());
    for (position, track) in preview.tracks.iter().enumerate() {
        if index.insert(track.source_id, position).is_some() {
            return Err(fail("duplicate source track identity"));
        }
        let (location, was_encoded) = location_uri(&track.file_path);
        encoded += usize::from(was_encoded);
        tracks.push(LibraryTrack {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            tempo_hundredths_bpm: track.tempo_hundredths_bpm,
            duration_seconds: u32::from(track.duration_seconds),
            location,
            genre: track.genre.clone(),
            label: track.label.clone(),
            key: track.tonality.clone(),
            comments: track.comments.clone(),
            date_added: track.date_added.clone(),
            year: track.year.map(u32::from),
            bit_rate: track.bit_rate,
            sample_rate: track.sample_rate,
            file_size: track.file_size.map(u64::from),
            track_number: track.track_number,
            disc_number: track.disc_number.map(u32::from),
            rating_stars: track.rating_stars,
            beat_grid: track
                .beat_grid
                .iter()
                .map(|b| LibraryBeat {
                    time_ms: b.time_ms,
                    tempo_hundredths_bpm: u32::from(b.tempo_hundredths_bpm),
                    beat_in_bar: u8::try_from(b.beat_in_bar).unwrap_or(0),
                })
                .collect(),
            cues: track
                .cues
                .iter()
                .map(|c| LibraryCue {
                    hot_cue: (c.hot_cue != 0).then_some(c.hot_cue),
                    start_ms: c.start_ms,
                    end_ms: c.loop_end_ms,
                    name: c.comment.clone().unwrap_or_default(),
                    // Colour is carried for hot cues only (memory cues have none in XML).
                    colour: c.rgb.filter(|_| c.hot_cue != 0),
                })
                .collect(),
            vendor_waveforms: vendor_waveforms(track),
        });
    }
    // (sort_order, id, node) per parent.
    enum Source<'a> {
        Folder(&'a str),
        Playlist(&'a oxidj_rekordbox::PdbPlaylistPreview),
    }
    let mut ids = HashSet::new();
    let mut children: HashMap<PdbNodeId, Vec<(u32, u32, Source<'_>)>> = HashMap::new();
    for folder in &preview.folders {
        if !ids.insert(folder.source_id) || folder.source_id.0 == 0 {
            return Err(fail("duplicate or reserved playlist-tree identity"));
        }
        children.entry(folder.parent_id).or_default().push((
            folder.sort_order,
            folder.source_id.0,
            Source::Folder(&folder.name),
        ));
    }
    for playlist in &preview.playlists {
        if !ids.insert(playlist.source_id) || playlist.source_id.0 == 0 {
            return Err(fail("duplicate or reserved playlist-tree identity"));
        }
        children.entry(playlist.parent_id).or_default().push((
            playlist.sort_order,
            playlist.source_id.0,
            Source::Playlist(playlist),
        ));
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|(order, id, _)| (*order, *id));
    }
    fn build(
        parent: PdbNodeId,
        children: &HashMap<PdbNodeId, Vec<(u32, u32, Source<'_>)>>,
        index: &HashMap<oxidj_rekordbox::PdbTrackId, usize>,
        visited: &mut usize,
        depth: usize,
    ) -> Result<Vec<LibraryNode>, LibraryWorkflowError> {
        if depth > 256 {
            return Err(fail("playlist tree is too deep"));
        }
        let mut out = Vec::new();
        for (_, id, source) in children.get(&parent).map(Vec::as_slice).unwrap_or(&[]) {
            *visited += 1;
            out.push(match source {
                Source::Folder(name) => LibraryNode::Folder {
                    name: (*name).to_owned(),
                    children: build(PdbNodeId(*id), children, index, visited, depth + 1)?,
                },
                Source::Playlist(playlist) => LibraryNode::Playlist {
                    name: playlist.name.clone(),
                    members: playlist
                        .ordered_track_ids
                        .iter()
                        .map(|track| {
                            index
                                .get(track)
                                .copied()
                                .ok_or_else(|| fail("playlist member references a missing track"))
                        })
                        .collect::<Result<_, _>>()?,
                },
            });
        }
        Ok(out)
    }
    let mut visited = 0;
    let roots = build(PdbNodeId(0), &children, &index, &mut visited, 0)?;
    if visited != ids.len() {
        return Err(fail("playlist-tree node is unreachable from the root"));
    }
    Ok((LibrarySnapshot { tracks, roots }, encoded))
}

/// Per-attribute (then per-element) counts of source values the PDB preview could
/// not interpret, in the order of [`LIBRARY_XML_OPTIONAL_TRACK_ATTRIBUTES`] then
/// [`LIBRARY_XML_OPTIONAL_TRACK_ELEMENTS`] (zero counts included).
pub fn unresolved_counts(preview: &PdbPreview) -> Vec<(&'static str, usize)> {
    LIBRARY_XML_OPTIONAL_TRACK_ATTRIBUTES
        .iter()
        .chain(LIBRARY_XML_OPTIONAL_TRACK_ELEMENTS)
        .map(|name| {
            (
                *name,
                preview
                    .tracks
                    .iter()
                    .filter(|t| t.unresolved.contains(name))
                    .count(),
            )
        })
        .collect()
}

fn catalog_files(catalog: &Path) -> Vec<std::path::PathBuf> {
    ["", "-wal", "-shm", "-journal"]
        .into_iter()
        .map(|suffix| {
            let mut path = catalog.as_os_str().to_owned();
            path.push(suffix);
            path.into()
        })
        .collect()
}

/// SQLite and its sidecars live only in an exclusively owned staging directory.
/// Publication is a no-clobber hard link of the closed, checkpointed database;
/// failures never remove or open a destination created by somebody else.
struct ImportStage(std::path::PathBuf);
impl ImportStage {
    fn new(parent: &Path) -> Result<Self, LibraryWorkflowError> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        for _ in 0..100 {
            let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = parent.join(format!(".oxidj-import-{}-{serial}", std::process::id()));
            let builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            let mut builder = builder;
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(fail("could not create a private import staging directory")),
            }
        }
        Err(fail("could not reserve an import staging directory"))
    }
    fn publish(&self, catalog: &Path) -> Result<(), LibraryWorkflowError> {
        if catalog_files(catalog)
            .iter()
            .any(|f| f.symlink_metadata().is_ok())
        {
            return Err(fail("refusing to reuse an existing catalog path"));
        }
        std::fs::hard_link(self.0.join("catalog.sqlite"), catalog).map_err(|_| {
            fail("could not publish new catalog without overwriting; destination must be unused")
        })
    }
}
impl Drop for ImportStage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The device root of a `<root>/PIONEER/rekordbox/export.pdb` layout, where ANLZ
/// `analyze_path` values (`/PIONEER/USBANLZ/...`) resolve; `None` for any other layout.
fn device_root(pdb: &Path) -> Option<std::path::PathBuf> {
    let rekordbox = pdb.parent()?;
    let pioneer = rekordbox.parent()?;
    (rekordbox.file_name()? == "rekordbox" && pioneer.file_name()? == "PIONEER")
        .then(|| pioneer.parent().map(Path::to_path_buf))
        .flatten()
}

fn read_source(path: &Path) -> Result<Vec<u8>, LibraryWorkflowError> {
    std::fs::read(path).map_err(|_| fail("source could not be read"))
}

/// Import a PDB source into a NEW catalog (the path must not exist). On any failure
/// no catalog is left behind. `onelibrary` optionally supplies a read-only cross-check
/// source whose key is read from non-terminal stdin.
pub fn import_library_from_pdb(
    pdb: impl AsRef<Path>,
    catalog: impl AsRef<Path>,
    onelibrary: Option<&Path>,
) -> Result<LibraryImportReport, LibraryWorkflowError> {
    import_library_with(pdb.as_ref(), catalog.as_ref(), |counts| {
        onelibrary
            .map(|path| {
                let before = read_source(path)?;
                let preview = crate::preview_onelibrary_stdin(path)
                    .map_err(|_| fail("OneLibrary cross-check source was rejected"))?;
                let unchanged = read_source(path)? == before;
                Ok(onelibrary_cross_check(counts, &preview, unchanged))
            })
            .transpose()
    })
}

fn import_library_with(
    pdb: &Path,
    catalog: &Path,
    cross_check: impl FnOnce(
        &LibraryCounts,
    ) -> Result<Option<OneLibraryCrossCheck>, LibraryWorkflowError>,
) -> Result<LibraryImportReport, LibraryWorkflowError> {
    import_library_checked(pdb, catalog, cross_check, crate::import_destination::verify)
}

fn import_library_checked(
    pdb: &Path,
    catalog: &Path,
    cross_check: impl FnOnce(
        &LibraryCounts,
    ) -> Result<Option<OneLibraryCrossCheck>, LibraryWorkflowError>,
    local_destination: impl Fn(&Path) -> bool,
) -> Result<LibraryImportReport, LibraryWorkflowError> {
    let files = catalog_files(catalog);
    if files.iter().any(|f| f.symlink_metadata().is_ok()) {
        return Err(fail("refusing to reuse an existing catalog path"));
    }
    let source = pdb
        .canonicalize()
        .map_err(|_| fail("source could not be read"))?;
    let parent = catalog
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|_| fail("destination directory must already exist"))?;
    if device_root(&source).is_some_and(|root| parent.starts_with(root)) {
        return Err(fail("destination must be outside the source device"));
    }
    if !local_destination(&parent) {
        return Err(fail(crate::import_destination::REFUSAL));
    }
    let before = read_source(pdb)?;
    let mut preview = oxidj_rekordbox::parse_pdb(&before)
        .map_err(|_| fail("PDB source was rejected by the read-only preview"))?;
    oxidj_rekordbox::attach_analysis(&mut preview, device_root(&source).as_deref());
    let (snapshot, locations_uri_encoded) = library_from_pdb_preview(&preview)?;
    let unresolved = unresolved_counts(&preview);
    let counts = snapshot.counts();
    let onelibrary = cross_check(&counts)?;
    let stage = ImportStage::new(&parent)?;
    let staged_catalog = stage.0.join("catalog.sqlite");
    let result = (|| {
        let mut created =
            Catalog::open(&staged_catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
        created
            .import_library(&snapshot)
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        drop(created);
        let reopened = Catalog::open_read_only(&staged_catalog)
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        let catalog_matches_source = reopened
            .library_snapshot()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?
            == snapshot;
        let source_unchanged = read_source(pdb)? == before;
        if !catalog_matches_source || !source_unchanged {
            return Err(fail("import verification failed"));
        }
        Ok(LibraryImportReport {
            counts,
            not_carried: NotCarried::of(&snapshot),
            unresolved,
            locations_uri_encoded,
            source_unchanged,
            catalog_matches_source,
            onelibrary,
        })
    })();
    let report = result?;
    stage.publish(catalog)?;
    Ok(report)
}

#[cfg(test)]
mod import_publication_tests {
    use super::*;
    const ANLZ_A: &str = "/PIONEER/USBANLZ/P001/0000002A/ANLZ0000.DAT";
    const ANLZ_B: &str = "/PIONEER/USBANLZ/P001/00000007/ANLZ0000.DAT";
    include!("../../oxidj-cli/tests/support/library_pdb_fixture.rs");

    fn scratch() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "oxidj-import-publication-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(path.join("device/PIONEER/rekordbox")).unwrap();
        path
    }

    #[test]
    fn unclassifiable_destination_is_refused_before_any_write() {
        let root = scratch();
        let pdb = root.join("backup.pdb");
        let bytes = synthetic_pdb(None);
        std::fs::write(&pdb, &bytes).unwrap();
        let destination = Path::new("/proc/oxidj-must-not-create.sqlite");
        let error = import_library_from_pdb(&pdb, destination, None).unwrap_err();
        assert!(
            error.0.contains("verified local non-removable storage"),
            "{error}"
        );
        assert!(!destination.exists());
        assert_eq!(std::fs::read(&pdb).unwrap(), bytes);
        assert_eq!(root.read_dir().unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn removable_destinations_and_canonical_aliases_refuse_before_staging() {
        use serde_json::json;
        let root = scratch();
        let source_dir = root.join("nonstandard-device");
        let other = root.join("different-device");
        let local = root.join("local");
        for dir in [&source_dir, &other, &local] {
            std::fs::create_dir(dir).unwrap();
        }
        let pdb = source_dir.join("backup.pdb");
        let bytes = synthetic_pdb(None);
        std::fs::write(&pdb, &bytes).unwrap();
        std::os::unix::fs::symlink(&other, root.join("alias")).unwrap();
        let classify = |parent: &Path| {
            crate::import_destination::verify_with(parent, |program, args| {
                if program == "findmnt" {
                    assert_eq!(args[2], parent.as_os_str());
                    assert!(
                        !parent.ends_with("alias"),
                        "classify canonical mount, not alias"
                    );
                    let source = if parent == local {
                        "/dev/local"
                    } else {
                        "/dev/usb"
                    };
                    Some(json!({"filesystems":[{"fstype":"exfat","sources":[source]}]}))
                } else {
                    assert_eq!(program, "lsblk");
                    let usb = args.last().unwrap() == "/dev/usb";
                    Some(
                        json!({"blockdevices":[{"type":"disk","tran":if usb { "usb" } else { "nvme" },"rm":false,"hotplug":false}]}),
                    )
                }
            })
        };
        for dir in [&source_dir, &other, &root.join("alias")] {
            let before = std::fs::read_dir(dir).unwrap().count();
            let destination = dir.join("no.sqlite");
            let result = import_library_checked(
                &pdb,
                &destination,
                |_| panic!("must refuse before parsing/cross-check/staging"),
                classify,
            );
            assert_eq!(result.unwrap_err().0, crate::import_destination::REFUSAL);
            assert_eq!(
                std::fs::read_dir(dir).unwrap().count(),
                before,
                "no stage, catalog or sidecars"
            );
            assert_eq!(std::fs::read(&pdb).unwrap(), bytes);
        }
        let destination = local.join("yes.sqlite");
        let report = import_library_checked(&pdb, &destination, |_| Ok(None), classify).unwrap();
        assert_eq!(report.counts.tracks, 3);
        assert_eq!(std::fs::read_dir(&local).unwrap().count(), 1);
        assert_eq!(
            Catalog::open_read_only(&destination)
                .unwrap()
                .library_snapshot()
                .unwrap()
                .tracks
                .len(),
            3
        );
        assert_eq!(std::fs::read(&pdb).unwrap(), bytes);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn competing_creator_and_its_sidecars_are_never_opened_or_cleaned_up() {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let root = scratch();
            let pdb = root.join("device/PIONEER/rekordbox/export.pdb");
            let source = synthetic_pdb(None);
            std::fs::write(&pdb, &source).unwrap();
            let destination = root.join("new.sqlite");
            let competing = root.join(format!("new.sqlite{suffix}"));
            // Runs after preflight but before publication. A foreign creator wins.
            let result = import_library_checked(
                &pdb,
                &destination,
                |_| {
                    std::fs::write(&competing, b"foreign sentinel").unwrap();
                    Ok(None)
                },
                |parent| parent == root.canonicalize().unwrap(),
            );
            assert_eq!(
                result.unwrap_err().0,
                "refusing to reuse an existing catalog path"
            );
            assert_eq!(std::fs::read(&competing).unwrap(), b"foreign sentinel");
            assert_eq!(std::fs::read(&pdb).unwrap(), source);
            if !suffix.is_empty() {
                assert!(!destination.exists());
            }
            assert!(!root.read_dir().unwrap().any(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".oxidj-import-")
            }));
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn failed_verification_cleans_only_its_private_stage() {
        let root = scratch();
        let pdb = root.join("device/PIONEER/rekordbox/export.pdb");
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        let destination = root.join("new.sqlite");
        let result = import_library_checked(
            &pdb,
            &destination,
            |_| {
                std::fs::write(&pdb, b"external source change").unwrap();
                std::fs::write(&destination, b"foreign destination").unwrap();
                std::fs::write(root.join("new.sqlite-wal"), b"foreign WAL").unwrap();
                Ok(None)
            },
            |parent| parent == root.canonicalize().unwrap(),
        );
        assert_eq!(result.unwrap_err().0, "import verification failed");
        assert_eq!(std::fs::read(&destination).unwrap(), b"foreign destination");
        assert_eq!(
            std::fs::read(root.join("new.sqlite-wal")).unwrap(),
            b"foreign WAL"
        );
        assert_eq!(root.read_dir().unwrap().count(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn publication_is_exclusive_even_when_a_database_already_exists() {
        let root = scratch();
        let stage = ImportStage::new(&root).unwrap();
        std::fs::write(stage.0.join("catalog.sqlite"), b"new catalog").unwrap();
        let destination = root.join("new.sqlite");
        stage.publish(&destination).unwrap();
        assert!(stage.publish(&destination).is_err());
        drop(stage);
        assert_eq!(std::fs::read(&destination).unwrap(), b"new catalog");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn destination_alias_into_source_device_is_refused_without_writes() {
        let root = scratch();
        let pdb = root.join("device/PIONEER/rekordbox/export.pdb");
        std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
        std::os::unix::fs::symlink(root.join("device"), root.join("alias")).unwrap();
        let result = import_library_from_pdb(&pdb, root.join("alias/no.sqlite"), None);
        assert_eq!(
            result.unwrap_err().0,
            "destination must be outside the source device"
        );
        assert!(!root.join("device/no.sqlite").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn xml_library(
    snapshot: &LibrarySnapshot,
    drive: Option<DriveLetter>,
) -> Result<(Vec<LibraryXmlTrack>, Vec<LibraryXmlNode>), LibraryWorkflowError> {
    let key = |index: usize| {
        u32::try_from(index + 1).map_err(|_| fail("library track index exceeds XML range"))
    };
    let tracks = snapshot
        .tracks
        .iter()
        .enumerate()
        .map(|(index, t)| {
            Ok(LibraryXmlTrack {
                track_id: key(index)?,
                name: t.title.clone(),
                artist: t.artist.clone(),
                album: t.album.clone(),
                average_bpm_hundredths: t.tempo_hundredths_bpm,
                total_time_seconds: t.duration_seconds,
                location: drive_qualified_location(&t.location, drive),
                genre: t.genre.clone(),
                label: t.label.clone(),
                tonality: t.key.clone(),
                comments: t.comments.clone(),
                date_added: t.date_added.clone(),
                year: t.year,
                size: t.file_size,
                disc_number: t.disc_number,
                track_number: t.track_number,
                bit_rate: t.bit_rate,
                sample_rate: t.sample_rate,
                rating_stars: t.rating_stars,
                tempos: t
                    .beat_grid
                    .iter()
                    .map(|b| LibraryXmlTempo {
                        start_ms: b.time_ms,
                        bpm_hundredths: b.tempo_hundredths_bpm,
                        beat_in_bar: b.beat_in_bar,
                    })
                    .collect(),
                marks: t
                    .cues
                    .iter()
                    .map(|c| LibraryXmlMark {
                        name: c.name.clone(),
                        start_ms: c.start_ms,
                        end_ms: c.end_ms,
                        hot_cue: c.hot_cue,
                        colour: c.colour,
                    })
                    .collect(),
            })
        })
        .collect::<Result<_, LibraryWorkflowError>>()?;
    fn nodes(
        input: &[LibraryNode],
        key: &impl Fn(usize) -> Result<u32, LibraryWorkflowError>,
    ) -> Result<Vec<LibraryXmlNode>, LibraryWorkflowError> {
        input
            .iter()
            .map(|node| match node {
                LibraryNode::Folder { name, children } => Ok(LibraryXmlNode::Folder {
                    name: name.clone(),
                    children: nodes(children, key)?,
                }),
                LibraryNode::Playlist { name, members } => Ok(LibraryXmlNode::Playlist {
                    name: name.clone(),
                    track_ids: members.iter().map(|&m| key(m)).collect::<Result<_, _>>()?,
                }),
            })
            .collect()
    }
    Ok((tracks, nodes(&snapshot.roots, &key)?))
}

fn seconds(ms: u32) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

fn tempos_match(actual: &[oxidj_rekordbox::Tempo], expected: &[LibraryBeat]) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(x, b)| {
            x.start_seconds == seconds(b.time_ms)
                && x.bpm
                    == format!(
                        "{}.{:02}",
                        b.tempo_hundredths_bpm / 100,
                        b.tempo_hundredths_bpm % 100
                    )
                && x.meter == "4/4"
                && x.beat == b.beat_in_bar.to_string()
        })
}

fn marks_match(actual: &[oxidj_rekordbox::PositionMark], expected: &[LibraryCue]) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(x, c)| {
            let colour = |i: usize| c.colour.map(|rgb| rgb[i].to_string());
            x.name == c.name
                && x.kind == if c.end_ms.is_some() { "4" } else { "0" }
                && x.start_seconds == seconds(c.start_ms)
                && x.end_seconds == c.end_ms.map(seconds)
                && x.number == c.hot_cue.map_or(-1, |n| i64::from(n) - 1).to_string()
                && x.red == colour(0)
                && x.green == colour(1)
                && x.blue == colour(2)
        })
}

/// Check re-parsed XML against the catalog snapshot: tracks, folder and playlist
/// paths in document order, and ordered member keys.
fn verify_export(
    snapshot: &LibrarySnapshot,
    preview: &crate::Preview,
    drive: Option<DriveLetter>,
) -> bool {
    let tracks_match = preview.tracks.len() == snapshot.tracks.len()
        && preview
            .tracks
            .iter()
            .zip(&snapshot.tracks)
            .enumerate()
            .all(|(i, (x, t))| {
                let num = |v: Option<u64>| v.map(|v| v.to_string());
                x.id == (i + 1).to_string()
                    && x.name == t.title
                    && x.artist == t.artist
                    && x.album == t.album
                    && x.location == drive_qualified_location(&t.location, drive)
                    && x.total_time == Some(t.duration_seconds.to_string())
                    && x.average_bpm
                        == Some(format!(
                            "{}.{:02}",
                            t.tempo_hundredths_bpm / 100,
                            t.tempo_hundredths_bpm % 100
                        ))
                    && x.genre == t.genre
                    && x.label == t.label
                    && x.tonality == t.key
                    && x.comments == t.comments
                    && x.date_added == t.date_added
                    && x.year == num(t.year.map(u64::from))
                    && x.size == num(t.file_size)
                    && x.disc_number == num(t.disc_number.map(u64::from))
                    && x.track_number == num(t.track_number.map(u64::from))
                    && x.bit_rate == num(t.bit_rate.map(u64::from))
                    && x.sample_rate == num(t.sample_rate.map(u64::from))
                    && x.rating == num(t.rating_stars.map(|s| u64::from(s) * 51))
                    && [
                        &x.composer,
                        &x.grouping,
                        &x.remixer,
                        &x.mix,
                        &x.kind,
                        &x.date_modified,
                        &x.last_played,
                        &x.play_count,
                        &x.colour,
                    ]
                    .iter()
                    .all(|v| v.is_none())
                    && tempos_match(&x.tempos, &t.beat_grid)
                    && marks_match(&x.marks, &t.cues)
            });
    let mut folders = vec![vec!["ROOT".to_string()]];
    let mut playlists = Vec::new();
    fn walk(
        nodes: &[LibraryNode],
        path: &mut Vec<String>,
        folders: &mut Vec<Vec<String>>,
        playlists: &mut Vec<(Vec<String>, Vec<String>)>,
    ) {
        for node in nodes {
            match node {
                LibraryNode::Folder { name, children } => {
                    path.push(name.clone());
                    folders.push(
                        std::iter::once("ROOT".to_string())
                            .chain(path.iter().cloned())
                            .collect(),
                    );
                    walk(children, path, folders, playlists);
                    path.pop();
                }
                LibraryNode::Playlist { name, members } => playlists.push((
                    path.iter()
                        .cloned()
                        .chain(std::iter::once(name.clone()))
                        .collect(),
                    members.iter().map(|m| (m + 1).to_string()).collect(),
                )),
            }
        }
    }
    walk(
        &snapshot.roots,
        &mut Vec::new(),
        &mut folders,
        &mut playlists,
    );
    let actual_folders: Vec<_> = preview.folders.iter().map(|f| f.path.clone()).collect();
    let actual_playlists: Vec<_> = preview
        .playlists
        .iter()
        .map(|p| (p.path.clone(), p.tracks.clone()))
        .collect();
    tracks_match
        && preview.unsupported.is_empty()
        && actual_folders == folders
        && actual_playlists == playlists
}

/// Append a root playlist to an existing imported catalog. `track_ids` is a
/// comma-separated list of this catalog's exported XML TrackIDs (position + 1),
/// not audio TrackIds or vendor IDs. Returns committed membership count only.
pub fn create_library_playlist(
    catalog: impl AsRef<Path>,
    name: &str,
    track_ids: &str,
) -> Result<usize, LibraryWorkflowError> {
    oxidj_library::validate_library_playlist_name(name)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    if track_ids.is_empty() {
        return Err(fail("playlist membership must not be empty"));
    }
    let members: Vec<usize> = track_ids
        .split(',')
        .map(|id| {
            if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) {
                return Err(fail("track IDs must be comma-separated positive integers"));
            }
            id.parse::<usize>()
                .ok()
                .and_then(|id| id.checked_sub(1))
                .ok_or_else(|| fail("track IDs must be positive integers within range"))
        })
        .collect::<Result<_, _>>()?;
    if !catalog.as_ref().is_file() {
        return Err(fail("catalog does not exist"));
    }
    let mut opened = Catalog::open(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let members = resolve_export_members(&opened, &members)?;
    opened
        .create_library_playlist(name, &members)
        .map_err(|e| LibraryWorkflowError(e.to_string()))
}

/// Append one or more exported XML TrackIDs to an exact root playlist.
pub fn append_library_playlist_members(
    catalog: impl AsRef<Path>,
    name: &str,
    track_ids: &str,
) -> Result<usize, LibraryWorkflowError> {
    oxidj_library::validate_library_playlist_name(name)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    if track_ids.is_empty() {
        return Err(fail("playlist membership must not be empty"));
    }
    let members: Vec<usize> = track_ids
        .split(',')
        .map(|id| {
            if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) {
                return Err(fail("track IDs must be comma-separated positive integers"));
            }
            id.parse::<usize>()
                .ok()
                .and_then(|id| id.checked_sub(1))
                .ok_or_else(|| fail("track IDs must be positive integers within range"))
        })
        .collect::<Result<_, _>>()?;
    if !catalog.as_ref().is_file() {
        return Err(fail("catalog does not exist"));
    }
    // Refuse unrelated/non-imported inputs before the write opener can create
    // or migrate schema. Target/member checks still run in the write transaction.
    {
        let read_only = Catalog::open_read_only(catalog.as_ref())
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        let snapshot = read_only
            .library_snapshot()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        if snapshot.tracks.is_empty() {
            return Err(fail("catalog holds no imported tracks"));
        }
    }
    let mut opened = Catalog::open(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let members = resolve_export_members(&opened, &members)?;
    opened
        .append_library_playlist_members(name, &members)
        .map_err(|e| LibraryWorkflowError(e.to_string()))
}

/// Rename a uniquely named imported root playlist after a read-only preflight.
pub fn rename_library_playlist(
    catalog: impl AsRef<Path>,
    old: &str,
    new: &str,
) -> Result<(), LibraryWorkflowError> {
    oxidj_library::validate_library_playlist_name(old)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    oxidj_library::validate_library_playlist_name(new)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    if !catalog.as_ref().is_file() {
        return Err(fail("catalog does not exist"));
    }
    {
        let read_only = Catalog::open_read_only(catalog.as_ref())
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        if read_only
            .library_snapshot()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?
            .tracks
            .is_empty()
        {
            return Err(fail("catalog holds no imported tracks"));
        }
    }
    Catalog::open(catalog)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?
        .rename_library_playlist(old, new)
        .map_err(|e| LibraryWorkflowError(e.to_string()))
}

/// Remove a guarded occurrence using exported TrackIDs and a zero-based index.
pub fn remove_library_playlist_member(
    catalog: impl AsRef<Path>,
    name: &str,
    ids: &str,
    index: usize,
    id: &str,
) -> Result<(), LibraryWorkflowError> {
    oxidj_library::validate_library_playlist_name(name)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let parse_id = |id: &str| -> Result<usize, LibraryWorkflowError> {
        if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) {
            return Err(fail("track IDs must be positive integers"));
        }
        id.parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .ok_or_else(|| fail("track IDs must be positive integers within range"))
    };
    let expected = ids
        .split(',')
        .map(parse_id)
        .collect::<Result<Vec<_>, _>>()?;
    let member = parse_id(id)?;
    if !catalog.as_ref().is_file() {
        return Err(fail("catalog does not exist"));
    }
    {
        let read_only = Catalog::open_read_only(catalog.as_ref())
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        if read_only
            .library_snapshot()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?
            .tracks
            .is_empty()
        {
            return Err(fail("catalog holds no imported tracks"));
        }
    }
    let mut opened = Catalog::open(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let expected = resolve_export_members(&opened, &expected)?;
    let member = resolve_export_members(&opened, &[member])?[0];
    opened
        .remove_library_playlist_member(name, &expected, index, member)
        .map_err(|e| LibraryWorkflowError(e.to_string()))
}

/// Reorder a root playlist using the complete desired sequence of XML TrackIDs.
pub fn reorder_library_playlist_members(
    catalog: impl AsRef<Path>,
    name: &str,
    track_ids: &str,
) -> Result<usize, LibraryWorkflowError> {
    oxidj_library::validate_library_playlist_name(name)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    if track_ids.is_empty() {
        return Err(fail("playlist membership must not be empty"));
    }
    let members = track_ids
        .split(',')
        .map(|id| {
            if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) {
                return Err(fail("track IDs must be comma-separated positive integers"));
            }
            id.parse::<usize>()
                .ok()
                .and_then(|id| id.checked_sub(1))
                .ok_or_else(|| fail("track IDs must be positive integers within range"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !catalog.as_ref().is_file() {
        return Err(fail("catalog does not exist"));
    }
    {
        let read_only = Catalog::open_read_only(catalog.as_ref())
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        if read_only
            .library_snapshot()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?
            .tracks
            .is_empty()
        {
            return Err(fail("catalog holds no imported tracks"));
        }
    }
    let mut opened = Catalog::open(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let members = resolve_export_members(&opened, &members)?;
    opened
        .reorder_library_playlist_members(name, &members)
        .map_err(|e| LibraryWorkflowError(e.to_string()))
}

/// List imported tracks with XML TrackIDs accepted by `create_library_playlist`.
pub fn list_library_tracks(
    catalog: impl AsRef<Path>,
) -> Result<Vec<(usize, String, Option<String>)>, LibraryWorkflowError> {
    let catalog = catalog.as_ref();
    if !catalog.is_file() {
        return Err(fail("catalog does not exist"));
    }
    let opened =
        Catalog::open_read_only(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let (snapshot, _, _) = export_snapshot(&opened)?;
    Ok(snapshot
        .tracks
        .into_iter()
        .enumerate()
        .map(|(position, track)| (position + 1, track.title, track.artist))
        .collect())
}

fn resolve_export_members(
    catalog: &Catalog,
    members: &[usize],
) -> Result<Vec<usize>, LibraryWorkflowError> {
    if catalog
        .own_track_ids()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?
        .is_empty()
    {
        // Preserve the established validation and diagnostics for imported libraries.
        return Ok(members.to_vec());
    }
    let (_, _, order) = export_snapshot(catalog)?;
    members
        .iter()
        .map(|p| {
            order
                .get(*p)
                .copied()
                .ok_or_else(|| fail("export track ID is out of range"))
        })
        .collect()
}

/// Collection for export: imported rows first, then only playlist-used own
/// rows. Remap every occurrence (including duplicates and nested playlists).
fn export_snapshot(
    catalog: &Catalog,
) -> Result<(LibrarySnapshot, HashSet<usize>, Vec<usize>), LibraryWorkflowError> {
    let mut snapshot = catalog
        .library_snapshot()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let own = catalog
        .own_track_ids()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    fn used(nodes: &[LibraryNode], positions: &mut HashSet<usize>) {
        for node in nodes {
            match node {
                LibraryNode::Folder { children, .. } => used(children, positions),
                LibraryNode::Playlist { members, .. } => positions.extend(members),
            }
        }
    }
    let mut positions = HashSet::new();
    used(&snapshot.roots, &mut positions);
    let order: Vec<_> = (0..snapshot.tracks.len())
        .filter(|p| !own.contains_key(p))
        .chain((0..snapshot.tracks.len()).filter(|p| own.contains_key(p) && positions.contains(p)))
        .collect();
    let remap: HashMap<_, _> = order
        .iter()
        .enumerate()
        .map(|(new, old)| (*old, new))
        .collect();
    fn remap_nodes(nodes: &mut [LibraryNode], map: &HashMap<usize, usize>) {
        for node in nodes {
            match node {
                LibraryNode::Folder { children, .. } => remap_nodes(children, map),
                LibraryNode::Playlist { members, .. } => {
                    for p in members {
                        *p = map[p];
                    }
                }
            }
        }
    }
    remap_nodes(&mut snapshot.roots, &remap);
    let own_positions = order
        .iter()
        .enumerate()
        .filter(|(_, old)| own.contains_key(old))
        .map(|(new, _)| new)
        .collect();
    snapshot.tracks = order.iter().map(|&p| snapshot.tracks[p].clone()).collect();
    Ok((snapshot, own_positions, order))
}

fn mount_root(path: &str) -> Option<&str> {
    let prefix = if path.starts_with("/run/media/") {
        "/run/media/"
    } else if path.starts_with("/media/") {
        "/media/"
    } else {
        return None;
    };
    let rest = &path[prefix.len()..];
    let (user, rest) = rest.split_once('/')?;
    let (label, _) = rest.split_once('/')?;
    if user.is_empty() || label.is_empty() {
        return None;
    }
    Some(&path[..prefix.len() + user.len() + 1 + label.len()])
}

/// Pure path-text mapping: never stat a removable drive during export.
fn own_export_location(
    path: &str,
    export_root: Option<&str>,
    drive: Option<DriveLetter>,
) -> Option<String> {
    let below = |root: &str| path.strip_prefix(root).filter(|p| p.starts_with('/'));
    if let Some(root) = export_root.filter(|root| below(root).is_some()) {
        let uri = location_uri(below(root)?).0;
        return Some(match drive {
            Some(DriveLetter(d)) => format!(
                "file://localhost/{d}:{}",
                uri.strip_prefix("file://localhost").unwrap()
            ),
            None => uri,
        });
    }
    if drive.is_some() || !Path::new(path).is_absolute() {
        return None;
    }
    Some(location_uri(path).0)
}

fn export_device_root(
    catalog: &Catalog,
    snapshot: &LibrarySnapshot,
    own_positions: &HashSet<usize>,
    order: &[usize],
) -> Result<Option<String>, LibraryWorkflowError> {
    let device_imports: HashSet<_> = snapshot
        .tracks
        .iter()
        .enumerate()
        .filter(|(p, t)| !own_positions.contains(p) && t.location.starts_with(DEVICE_RELATIVE))
        .map(|(p, _)| order[p])
        .collect();
    if device_imports.is_empty() {
        let roots: HashSet<_> = own_positions
            .iter()
            .filter_map(|&p| mount_root(&snapshot.tracks[p].location))
            .collect();
        return Ok(if roots.len() == 1 {
            roots.into_iter().next().map(str::to_string)
        } else {
            None
        });
    }
    let positions = catalog
        .library_positions()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let mut roots = HashSet::new();
    for track in catalog
        .list_tracks()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?
    {
        if positions
            .get(&track.id)
            .is_some_and(|p| device_imports.contains(p))
            && let Some((root, _)) = track.path.split_once("/Contents/")
        {
            roots.insert(root.to_string());
        }
    }
    Ok(if roots.len() == 1 {
        roots.into_iter().next()
    } else {
        None
    })
}

fn omit_export_tracks(snapshot: &mut LibrarySnapshot, omitted: &HashSet<usize>) {
    let map: HashMap<_, _> = (0..snapshot.tracks.len())
        .filter(|p| !omitted.contains(p))
        .enumerate()
        .map(|(new, old)| (old, new))
        .collect();
    fn walk(nodes: &mut [LibraryNode], map: &HashMap<usize, usize>) {
        for node in nodes {
            match node {
                LibraryNode::Folder { children, .. } => walk(children, map),
                LibraryNode::Playlist { members, .. } => {
                    *members = members.iter().filter_map(|p| map.get(p).copied()).collect();
                }
            }
        }
    }
    walk(&mut snapshot.roots, &map);
    snapshot.tracks = snapshot
        .tracks
        .iter()
        .enumerate()
        .filter(|(p, _)| !omitted.contains(p))
        .map(|(_, t)| t.clone())
        .collect();
}

/// Export the catalog library as NEW Rekordbox XML, including current saved hot cues.
/// Imported marks win occupied slots; all imported metadata remains unchanged.
/// The bytes are re-parsed and verified before publication; nothing is written on
/// failure and an existing output is never replaced. `drive` qualifies device-relative
/// locations for Windows Rekordbox (see [`drive_qualified_location`]).
/// `computed_grids` (opt-in) writes OxiDJ's computed grid for tracks without a
/// vendor grid (see [`ComputedGridDecision`]); saved hot cues are always included.
pub fn export_library_xml(
    catalog: impl AsRef<Path>,
    output: impl AsRef<Path>,
    drive: Option<DriveLetter>,
    computed_grids: bool,
) -> Result<LibraryExportReport, LibraryWorkflowError> {
    let catalog = catalog.as_ref();
    if !catalog.is_file() {
        return Err(fail("catalog does not exist"));
    }
    if output.as_ref().symlink_metadata().is_ok() {
        return Err(fail("refusing to overwrite existing output"));
    }
    let opened =
        Catalog::open_read_only(catalog).map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let (mut snapshot, own_positions, order) = export_snapshot(&opened)?;
    let links = opened
        .library_positions()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let mut suggestions = HashSet::new();
    for (&id, &position) in &links {
        if let Some(saved) = opened
            .track_key(id)
            .map_err(|e| LibraryWorkflowError(e.to_string()))?
            && saved.algorithm == crate::tempo::KEY_ALGORITHM
            && saved.key.is_some()
        {
            suggestions.insert(position);
        }
    }
    let root = if own_positions.is_empty() {
        None
    } else {
        export_device_root(&opened, &snapshot, &own_positions, &order)?
    };
    let locations: HashMap<_, _> = own_positions
        .iter()
        .map(|&p| {
            (
                p,
                own_export_location(&snapshot.tracks[p].location, root.as_deref(), drive),
            )
        })
        .collect();
    let omitted: HashSet<_> = locations
        .iter()
        .filter(|(_, l)| l.is_none())
        .map(|(&p, _)| p)
        .collect();
    let left_out_tracks = snapshot
        .tracks
        .iter()
        .enumerate()
        .filter(|(p, _)| omitted.contains(p))
        .map(|(_, t)| t.title.clone())
        .collect();
    if snapshot.tracks.is_empty() && snapshot.roots.is_empty() {
        return Err(fail("catalog holds no imported library"));
    }
    for track in &mut snapshot.tracks {
        if track.duration_seconds == 0
            && let Some(duration) = opened
                .audio_duration_for_library_location(&track.location)
                .map_err(|e| LibraryWorkflowError(e.to_string()))?
            && duration.is_finite()
            && duration >= 0.0
        {
            track.duration_seconds = duration.round().clamp(1.0, f64::from(u32::MAX)) as u32;
        }
    }
    let (
        mut saved_cues_written,
        mut saved_cue_tracks,
        mut saved_cues_held_back,
        mut saved_cue_conflicts,
    ) = (0, 0, 0, 0);
    let (mut saved_loops_written, mut saved_loop_tracks, mut saved_loops_held_back) = (0, 0, 0);
    let saved = opened
        .effective_hot_cues()
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    if !saved.is_empty() {
        let own = opened
            .own_track_ids()
            .map_err(|e| LibraryWorkflowError(e.to_string()))?;
        let mut linked: HashMap<usize, Vec<_>> = HashMap::new();
        for (id, position) in &links {
            linked.entry(*position).or_default().push(*id);
        }
        let mut conflicting_groups = HashSet::new();
        for (position, track) in snapshot.tracks.iter_mut().enumerate() {
            if omitted.contains(&position) {
                continue;
            }
            let mut ids = if let Some(id) = own.get(&order[position]) {
                vec![*id]
            } else {
                linked.get(&order[position]).cloned().unwrap_or_default()
            };
            ids.sort_by_key(|id| id.as_u64());
            for id in &ids {
                if let Some(set) = saved.get(id)
                    && set.differing_copies
                {
                    conflicting_groups.insert(set.song);
                }
            }
            let selected = ids
                .iter()
                .filter_map(|id| saved.get(id).map(|set| (*id, set)))
                .min_by_key(|(id, set)| (set.holder != *id, set.holder.as_u64()))
                .map(|(_, set)| set.cues.clone());
            if let Some(cues) = selected {
                let mut written = false;
                let mut loop_written = false;
                for (slot, cue) in cues.into_iter().enumerate() {
                    if let Some(cue) = cue {
                        let is_loop = cue.end_ms.is_some();
                        if track
                            .cues
                            .iter()
                            .any(|cue| cue.hot_cue == Some(slot as u32 + 1))
                        {
                            if is_loop {
                                saved_loops_held_back += 1;
                            } else {
                                saved_cues_held_back += 1;
                            }
                        } else {
                            track.cues.push(oxidj_library::LibraryCue {
                                hot_cue: Some(slot as u32 + 1),
                                start_ms: cue.start_ms,
                                end_ms: cue.end_ms,
                                name: cue.name.unwrap_or_default(),
                                colour: cue.colour,
                            });
                            if is_loop {
                                saved_loops_written += 1;
                                loop_written = true;
                            } else {
                                saved_cues_written += 1;
                                written = true;
                            }
                        }
                    }
                }
                saved_cue_tracks += usize::from(written);
                saved_loop_tracks += usize::from(loop_written);
            }
        }
        saved_cue_conflicts = conflicting_groups.len();
    }
    let decisions = add_selected_computed_grids(&opened, &mut snapshot, |p| {
        !omitted.contains(&p) && (computed_grids || own_positions.contains(&p))
    })?;
    let mut own_tracks = Vec::new();
    for (p, track) in snapshot.tracks.iter_mut().enumerate() {
        if let Some(Some(location)) = locations.get(&p) {
            track.location = location.clone();
            let new_position = p - omitted.iter().filter(|&&old| old < p).count();
            own_tracks.push((new_position + 1, location.clone()));
        }
    }
    let key_suggestions_not_exported = order
        .iter()
        .enumerate()
        .filter(|(new, old)| !omitted.contains(new) && suggestions.contains(old))
        .count();
    omit_export_tracks(&mut snapshot, &omitted);
    let zero_duration_tracks = snapshot
        .tracks
        .iter()
        .filter(|t| t.duration_seconds == 0)
        .count();
    drop(opened);
    let (tracks, roots) = xml_library(&snapshot, drive)?;
    let bytes = oxidj_rekordbox::write_library_xml(&tracks, &roots)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    let preview = oxidj_rekordbox::parse(&bytes)
        .map_err(|_| fail("written XML was rejected by the XML preview"))?;
    if !verify_export(&snapshot, &preview, drive) {
        return Err(fail("written XML did not match the catalog"));
    }
    crate::publish_new_file(output.as_ref(), &bytes)
        .map_err(|e| LibraryWorkflowError(e.to_string()))?;
    Ok(LibraryExportReport {
        counts: snapshot.counts(),
        not_carried: NotCarried::of(&snapshot),
        zero_duration_tracks,
        preview_verified: true,
        computed_grids: decisions,
        own_tracks,
        left_out_tracks,
        export_device_unknown: drive.is_some() && !own_positions.is_empty() && root.is_none(),
        key_suggestions_not_exported,
        saved_cues_written,
        saved_loops_written,
        saved_loop_tracks,
        saved_loops_held_back,
        saved_cue_tracks,
        saved_cues_held_back,
        saved_cue_conflicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxidj_rekordbox::{PdbFolderPreview, PdbPlaylistPreview, PdbTrackId, PdbTrackPreview};

    fn track(id: u32, artist: Option<&str>) -> PdbTrackPreview {
        PdbTrackPreview {
            source_id: PdbTrackId(id),
            title: format!("T{id}"),
            artist: artist.map(Into::into),
            album: None,
            tempo_hundredths_bpm: 12_000,
            duration_seconds: 60,
            file_path: format!("/Contents/t {id}.mp3"),
            ..PdbTrackPreview::default()
        }
    }

    fn playlist(id: u32, parent: u32, order: u32, members: &[u32]) -> PdbPlaylistPreview {
        PdbPlaylistPreview {
            source_id: PdbNodeId(id),
            parent_id: PdbNodeId(parent),
            name: format!("P{id}"),
            hierarchy: vec![],
            ordered_track_ids: members.iter().map(|&m| PdbTrackId(m)).collect(),
            sort_order: order,
        }
    }

    fn preview() -> PdbPreview {
        PdbPreview {
            tracks: vec![track(7, Some("A")), track(3, None)],
            // Sibling order follows sort_order, not source id or listing order.
            playlists: vec![playlist(20, 10, 1, &[3, 7, 3]), playlist(21, 0, 0, &[7])],
            folders: vec![PdbFolderPreview {
                source_id: PdbNodeId(10),
                parent_id: PdbNodeId(0),
                name: "F".into(),
                sort_order: 1,
            }],
        }
    }

    #[test]
    fn saved_cue_export_preserves_imported_marks_and_catalog_and_no_cue_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "oxidj-export-marks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let snapshot = LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "A".into(),
                duration_seconds: 30,
                location: "file://localhost/Contents/a.wav".into(),
                cues: vec![
                    oxidj_library::LibraryCue {
                        hot_cue: Some(3),
                        start_ms: 3456,
                        end_ms: Some(4567),
                        name: "Loop & colour".into(),
                        colour: Some([1, 2, 3]),
                    },
                    oxidj_library::LibraryCue {
                        hot_cue: None,
                        start_ms: 100,
                        end_ms: None,
                        name: "Memory".into(),
                        colour: None,
                    },
                    oxidj_library::LibraryCue {
                        hot_cue: Some(1),
                        start_ms: 123,
                        end_ms: None,
                        name: "Imported".into(),
                        colour: None,
                    },
                ],
                ..Default::default()
            }],
            roots: vec![LibraryNode::Playlist {
                name: "P".into(),
                members: vec![0, 0],
            }],
        };
        catalog.import_library(&snapshot).unwrap();
        let id = catalog
            .insert_track("fixture", "/missing/Contents/a.wav", [1; 32], 10)
            .unwrap()
            .id;
        drop(catalog);
        let before = std::fs::read(&path).unwrap();
        let plain = dir.join("plain.xml");
        let report = export_library_xml(&path, &plain, None, false).unwrap();
        let (tracks, roots) = xml_library(&snapshot, None).unwrap();
        assert_eq!(
            std::fs::read(&plain).unwrap(),
            oxidj_rekordbox::write_library_xml(&tracks, &roots).unwrap()
        );
        assert_eq!(
            (
                report.saved_cues_written,
                report.saved_cue_tracks,
                report.saved_cues_held_back,
                report.saved_cue_conflicts
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let mut catalog = Catalog::open(&path).unwrap();
        for (slot, ms) in [(1, 1000), (2, 1234), (3, 3000), (8, 8765)] {
            catalog.set_hot_cue(id, [1; 32], slot, ms).unwrap();
        }
        drop(catalog);
        let before = std::fs::read(&path).unwrap();
        let output = dir.join("cues.xml");
        let report = export_library_xml(&path, &output, None, false).unwrap();
        assert_eq!(
            (
                report.saved_cues_written,
                report.saved_cue_tracks,
                report.saved_cues_held_back,
                report.saved_cue_conflicts
            ),
            (2, 1, 2, 0)
        );
        let xml = std::fs::read_to_string(&output).unwrap();
        // Every pre-existing mark is byte-identical and in its original order.
        let plain = std::fs::read_to_string(&plain).unwrap();
        let marks = |s: &str| {
            s.lines()
                .filter(|l| l.contains("<POSITION_MARK "))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let actual = marks(&xml);
        assert_eq!(&actual[..3], marks(&plain));
        assert!(actual[3].contains("Name=\"\" Type=\"0\" Start=\"1.234\" Num=\"1\"/>"));
        assert!(actual[4].contains("Name=\"\" Type=\"0\" Start=\"8.765\" Num=\"7\"/>"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(
            Catalog::open_read_only(&path)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            snapshot
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn own_track_exports_peer_cues_and_drive_omission_counts_nothing() {
        use oxidj_library::{FileTags, PlaylistTrack};
        let dir = std::env::temp_dir().join(format!(
            "oxidj-export-own-cues-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let peer = catalog
            .insert_track("peer", "/missing/peer.wav", [7; 32], 10)
            .unwrap()
            .id;
        let own = catalog
            .insert_track("own", "/missing/own.wav", [7; 32], 10)
            .unwrap()
            .id;
        catalog.set_hot_cue(peer, [7; 32], 4, 4567).unwrap();
        catalog
            .create_playlist_with_tracks(
                "Own",
                &[PlaylistTrack::Catalog {
                    id: own,
                    sha256: [7; 32],
                    metadata: FileTags::default(),
                }],
                None,
            )
            .unwrap();
        drop(catalog);
        let before = std::fs::read(&path).unwrap();
        let output = dir.join("own.xml");
        let r = export_library_xml(&path, &output, None, false).unwrap();
        assert_eq!(
            (
                r.saved_cues_written,
                r.saved_cue_tracks,
                r.saved_cues_held_back,
                r.saved_cue_conflicts
            ),
            (1, 1, 0, 0)
        );
        assert!(
            std::fs::read_to_string(output)
                .unwrap()
                .contains("Start=\"4.567\" Num=\"3\"")
        );
        let output = dir.join("omitted.xml");
        let r = export_library_xml(&path, &output, DriveLetter::parse("D"), false).unwrap();
        assert_eq!(
            (
                r.saved_cues_written,
                r.saved_cue_tracks,
                r.saved_cues_held_back,
                r.saved_cue_conflicts
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(r.left_out_tracks.len(), 1);
        assert!(
            !std::fs::read_to_string(output)
                .unwrap()
                .contains("<POSITION_MARK")
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn export_writes_saved_hot_cue_for_imported_track() {
        let dir = std::env::temp_dir().join(format!(
            "oxidj-export-saved-cue-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let holder = catalog
            .insert_track("holder", "/else/peer.wav", [1; 32], 1)
            .unwrap()
            .id;
        catalog
            .insert_track("fixture", "/m/Contents/a.wav", [1; 32], 1)
            .unwrap();
        catalog.set_hot_cue(holder, [1; 32], 2, 1234).unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![LibraryTrack {
                    title: "A".into(),
                    duration_seconds: 30,
                    location: "file://localhost/Contents/a.wav".into(),
                    ..LibraryTrack::default()
                }],
                roots: vec![LibraryNode::Playlist {
                    name: "P".into(),
                    members: vec![0],
                }],
            })
            .unwrap();
        drop(catalog);
        let output = dir.join("export.xml");
        export_library_xml(&path, &output, None, false).unwrap();
        let xml = std::fs::read_to_string(output).unwrap();
        assert!(
            xml.contains("<POSITION_MARK Name=\"\" Type=\"0\" Start=\"1.234\" Num=\"1\"/>"),
            "{xml}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn own_path_mapping_covers_device_roots_mounts_native_and_other_drives() {
        let d = DriveLetter::parse("D");
        let special = "/mnt/stick/Loose/Space % # & ü.wav";
        assert_eq!(
            own_export_location(special, Some("/mnt/stick"), None).unwrap(),
            "file://localhost/Loose/Space%20%25%20%23%20%26%20%C3%BC.wav"
        );
        assert_eq!(
            own_export_location(special, Some("/mnt/stick"), d).unwrap(),
            "file://localhost/D:/Loose/Space%20%25%20%23%20%26%20%C3%BC.wav"
        );
        assert_eq!(
            own_export_location(
                "/run/media/test/USB/Loose/A.wav",
                Some("/run/media/test/USB"),
                d
            )
            .unwrap(),
            "file://localhost/D:/Loose/A.wav"
        );
        assert_eq!(
            own_export_location("/media/test/USB/Loose/A.wav", Some("/media/test/USB"), None)
                .unwrap(),
            "file://localhost/Loose/A.wav"
        );
        assert_eq!(
            own_export_location("/home/test/A.wav", None, None).unwrap(),
            "file://localhost/home/test/A.wav"
        );
        assert_eq!(own_export_location("/home/test/A.wav", None, d), None);
        assert_eq!(
            own_export_location(
                "/run/media/test/OTHER/A.wav",
                Some("/run/media/test/USB"),
                d
            ),
            None
        );
        assert_eq!(
            own_export_location("/mnt/stick-other/A.wav", Some("/mnt/stick"), d),
            None
        );
    }

    #[test]
    fn pdb_preview_maps_to_ordered_library_with_encoded_locations() {
        let (snapshot, encoded) = library_from_pdb_preview(&preview()).unwrap();
        assert_eq!(encoded, 2);
        assert_eq!(
            snapshot.tracks[0].location,
            "file://localhost/Contents/t%207.mp3"
        );
        assert_eq!(
            snapshot.roots,
            vec![
                LibraryNode::Playlist {
                    name: "P21".into(),
                    members: vec![0]
                },
                LibraryNode::Folder {
                    name: "F".into(),
                    children: vec![LibraryNode::Playlist {
                        name: "P20".into(),
                        members: vec![1, 0, 1]
                    }]
                }
            ]
        );
    }

    #[test]
    fn anlz_waveforms_map_to_labelled_vendor_waveforms_only_when_present() {
        let mut source = preview();
        source.tracks[0].waveform_detail = Some(vec![oxidj_rekordbox::AnlzDetailColumn {
            height: 31,
            whiteness: 2,
        }]);
        source.tracks[0].colour_waveform_detail = Some(vec![oxidj_rekordbox::AnlzColourColumn {
            red: 1,
            green: 2,
            blue: 3,
            height: 4,
        }]);
        source.tracks[1].colour_waveform_detail = Some(vec![]);
        let (snapshot, _) = library_from_pdb_preview(&source).unwrap();
        assert_eq!(
            snapshot.tracks[0].vendor_waveforms,
            vec![
                VendorWaveform::RekordboxDetail(vec![[31, 2]]),
                VendorWaveform::RekordboxColourDetail(vec![[1, 2, 3, 4]]),
            ]
        );
        assert_eq!(
            snapshot.tracks[1].vendor_waveforms,
            vec![VendorWaveform::RekordboxColourDetail(vec![])]
        );
        assert!(
            snapshot.tracks[2..]
                .iter()
                .all(|t| t.vendor_waveforms.is_empty())
        );
        // Persisted in the vendor table and read back verbatim.
        let path = std::env::temp_dir().join(format!(
            "oxidj-vendor-waveform-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut catalog = Catalog::open(&path).unwrap();
        catalog.import_library(&snapshot).unwrap();
        assert_eq!(catalog.library_snapshot().unwrap(), snapshot);
        drop(catalog);
        for file in catalog_files(&path) {
            let _ = std::fs::remove_file(file);
        }
    }

    #[test]
    fn pdb_mapping_fails_closed_on_missing_member_orphan_and_duplicate_ids() {
        let mut missing = preview();
        missing.playlists[0].ordered_track_ids.push(PdbTrackId(99));
        assert_eq!(
            library_from_pdb_preview(&missing).unwrap_err(),
            fail("playlist member references a missing track")
        );
        let mut orphan = preview();
        orphan.folders[0].parent_id = PdbNodeId(55);
        assert_eq!(
            library_from_pdb_preview(&orphan).unwrap_err(),
            fail("playlist-tree node is unreachable from the root")
        );
        let mut duplicate = preview();
        duplicate.tracks[1].source_id = PdbTrackId(7);
        assert_eq!(
            library_from_pdb_preview(&duplicate).unwrap_err(),
            fail("duplicate source track identity")
        );
    }

    #[test]
    fn onelibrary_cross_check_reports_counts_and_equality_only() {
        let (snapshot, _) = library_from_pdb_preview(&preview()).unwrap();
        let id = |v: &str| crate::OneLibrarySourceId::new(v.into()).unwrap();
        let one = crate::OneLibraryPreview {
            protocol_version: 1,
            schema_profile: 2,
            tracks: vec![
                crate::OneLibraryTrack {
                    id: id("a"),
                    title: None,
                    artist: None,
                    album: None,
                },
                crate::OneLibraryTrack {
                    id: id("b"),
                    title: None,
                    artist: None,
                    album: None,
                },
            ],
            playlists: vec![crate::OneLibraryPlaylist {
                id: id("p"),
                parent_id: None,
                sibling_order: 0,
                name: "x".into(),
                track_ids: vec![id("a")],
            }],
        };
        let check = onelibrary_cross_check(&snapshot.counts(), &one, true);
        assert_eq!(
            check,
            OneLibraryCrossCheck {
                tracks: 2,
                playlists: 1,
                memberships: 1,
                tracks_equal: true,
                playlists_equal: false,
                memberships_equal: false,
                source_unchanged: true,
            }
        );
    }

    #[test]
    fn export_verification_checks_every_tempo_and_mark_field() {
        let mut t = track(1, None);
        t.beat_grid = vec![oxidj_rekordbox::AnlzBeat {
            beat_in_bar: 2,
            tempo_hundredths_bpm: 12_345,
            time_ms: 1_001,
        }];
        t.cues = vec![oxidj_rekordbox::AnlzCue {
            hot_cue: 2,
            start_ms: 5,
            loop_end_ms: Some(9),
            comment: Some("N".into()),
            rgb: Some([1, 2, 3]),
        }];
        let source = PdbPreview {
            tracks: vec![t],
            playlists: vec![],
            folders: vec![],
        };
        let (snapshot, _) = library_from_pdb_preview(&source).unwrap();
        let (tracks, roots) = xml_library(&snapshot, None).unwrap();
        let preview =
            oxidj_rekordbox::parse(&oxidj_rekordbox::write_library_xml(&tracks, &roots).unwrap())
                .unwrap();
        assert!(verify_export(&snapshot, &preview, None));
        let mutations: [fn(&mut LibraryTrack); 10] = [
            (|t| t.beat_grid[0].time_ms += 1),
            (|t| t.beat_grid[0].tempo_hundredths_bpm += 1),
            (|t| t.beat_grid[0].beat_in_bar = 3),
            (|t| t.beat_grid.clear()),
            (|t| t.cues[0].start_ms += 1),
            (|t| t.cues[0].end_ms = None),
            (|t| t.cues[0].hot_cue = None),
            (|t| t.cues[0].name.clear()),
            (|t| t.cues[0].colour = Some([1, 2, 4])),
            (|t| t.cues[0].colour = None),
        ];
        for mutate in mutations {
            let mut changed = snapshot.clone();
            mutate(&mut changed.tracks[0]);
            assert!(!verify_export(&changed, &preview, None));
        }
    }

    #[test]
    fn drive_letter_parses_one_ascii_letter_and_qualifies_device_relative_locations_only() {
        for ok in ["d", "D", "a", "Z"] {
            assert!(DriveLetter::parse(ok).is_some(), "{ok}");
        }
        for bad in ["", "DD", "C:", "1", "-", "\u{e9}", " D"] {
            assert_eq!(DriveLetter::parse(bad), None, "{bad:?}");
        }
        let d = DriveLetter::parse("d");
        for (input, want) in [
            (
                "file://localhost/Contents/a%20b.mp3",
                "file://localhost/D:/Contents/a%20b.mp3",
            ),
            // Already drive-qualified, other paths/hosts: unchanged.
            (
                "file://localhost/E:/Contents/x.mp3",
                "file://localhost/E:/Contents/x.mp3",
            ),
            (
                "file://localhost/D:/Music/x.mp3",
                "file://localhost/D:/Music/x.mp3",
            ),
            ("file://localhost/b.wav", "file://localhost/b.wav"),
            (
                "file://server/Contents/x.mp3",
                "file://server/Contents/x.mp3",
            ),
        ] {
            assert_eq!(drive_qualified_location(input, d), want);
            assert_eq!(drive_qualified_location(input, None), input);
        }
    }

    #[test]
    fn malformed_source_leaves_no_catalog() {
        let dir = std::env::temp_dir().join(format!(
            "oxidj-app-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let catalog = dir.join("new.sqlite");
        // A malformed source is rejected before any catalog is created.
        std::fs::write(dir.join("bad.pdb"), b"not a pdb").unwrap();
        assert!(import_library_with(&dir.join("bad.pdb"), &catalog, |_| Ok(None)).is_err());
        assert!(!catalog.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn computed_export_handles_missing_and_stray_beats_on_fitted_line() {
        use oxidj_core::tempo::TempoGrid;
        use oxidj_library::TempoBasis;
        let dir = std::env::temp_dir().join(format!("oxidj-steady-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut catalog = Catalog::open(dir.join("catalog.sqlite")).unwrap();
        let id = catalog
            .insert_track("synthetic", "/m/Contents/grid.wav", [1; 32], 1)
            .unwrap()
            .id;
        let mut beats: Vec<u32> = (0..700)
            .filter(|i| *i != 40)
            .map(|i| (123.0 + f64::from(i) * 60_000.0 / 123.456).round() as u32)
            .collect();
        beats.push(73_123);
        beats.sort_unstable();
        let grid = TempoGrid::new(123.456, beats, 0.9, "test").unwrap();
        catalog
            .store_computed_beat_grid(
                id,
                [1; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 350_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
        let mut snapshot = LibrarySnapshot {
            tracks: vec![LibraryTrack {
                location: "file://localhost/Contents/grid.wav".into(),
                ..LibraryTrack::default()
            }],
            roots: vec![],
        };
        assert_eq!(
            add_computed_grids(&catalog, &mut snapshot).unwrap(),
            vec![ComputedGridDecision::Written]
        );
        let lines = &snapshot.tracks[0].beat_grid;
        assert!(!lines.is_empty());
        let last = lines.last().unwrap();
        let start = f64::from(last.time_ms);
        let count = ((339_000.0 - start) / (60_000.0 / 123.456)).floor();
        let projected = start + count * 6_000_000.0 / f64::from(last.tempo_hundredths_bpm);
        let nearest =
            123.0 + ((projected - 123.0) / (60_000.0 / 123.456)).round() * (60_000.0 / 123.456);
        assert!((projected - nearest).abs() < 3.0);
        for beat in lines {
            let time = f64::from(beat.time_ms);
            let index = ((time - 123.0) / (60_000.0 / 123.456)).round();
            assert!((time - (123.0 + index * 60_000.0 / 123.456)).abs() < 3.0);
        }
        drop(catalog);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn computed_export_preserves_legacy_fit_when_steady_fit_rejects() {
        use oxidj_core::tempo::{TempoGrid, steady_grid};
        use oxidj_library::TempoBasis;
        let dir = std::env::temp_dir().join(format!("oxidj-legacy-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let id = catalog
            .insert_track("legacy", "/m/Contents/legacy.wav", [1; 32], 1)
            .unwrap()
            .id;
        let grid = TempoGrid::new(
            125.0,
            (0..300).map(|i| 300 + i * 500).collect(),
            0.9,
            "synthetic",
        )
        .unwrap();
        assert!(steady_grid(&grid).is_none());
        catalog
            .store_computed_beat_grid(
                id,
                [1; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 150_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![LibraryTrack {
                    title: "Legacy".into(),
                    duration_seconds: 150,
                    location: "file://localhost/Contents/legacy.wav".into(),
                    ..LibraryTrack::default()
                }],
                roots: vec![],
            })
            .unwrap();
        drop(catalog);
        let output = dir.join("out.xml");
        let report = export_library_xml(&path, &output, None, true).unwrap();
        assert_eq!(report.computed_grids, vec![ComputedGridDecision::Written]);
        let preview = oxidj_rekordbox::parse(&std::fs::read(output).unwrap()).unwrap();
        let tempos = &preview.tracks[0].tempos;
        assert_eq!(tempos.len(), 1);
        assert_eq!(tempos[0].bpm, "120.00");
        assert_eq!(tempos[0].start_seconds, "0.300");
        assert_eq!(tempos[0].beat, "1");
        // A non-hundredth legacy fit must re-anchor from the original first beat.
        let bpm = 120.123;
        let beats: Vec<u32> = (0..600)
            .map(|i| (317.0 + f64::from(i) * 60_000.0 / bpm).round() as u32)
            .collect();
        let grid = TempoGrid::new(125.0, beats, 0.9, "synthetic").unwrap();
        assert!(steady_grid(&grid).is_none());
        let mut catalog = Catalog::open(&path).unwrap();
        catalog
            .store_computed_beat_grid(
                id,
                [1; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 300_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
        drop(catalog);
        let output = dir.join("fractional.xml");
        export_library_xml(&path, &output, None, true).unwrap();
        let preview = oxidj_rekordbox::parse(&std::fs::read(output).unwrap()).unwrap();
        let tempos = &preview.tracks[0].tempos;
        assert!(tempos.len() > 1);
        assert_eq!(tempos[0].start_seconds, "0.317");
        for tempo in tempos {
            assert_eq!(tempo.bpm, "120.12");
            let time = tempo.start_seconds.parse::<f64>().unwrap() * 1000.0;
            let index = ((time - 317.0) / (60_000.0 / bpm)).round();
            assert!((time - (317.0 + index * 60_000.0 / bpm)).abs() < 1.0);
            assert_eq!(tempo.beat.parse::<usize>().unwrap(), index as usize % 4 + 1);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn computed_export_reanchors_serialized_quantization_drift() {
        use oxidj_core::tempo::TempoGrid;
        use oxidj_library::TempoBasis;
        let dir = std::env::temp_dir().join(format!(
            "oxidj-anchor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let bpm = 123.456;
        let beats: Vec<u32> = (0..)
            .map(|i| (300.0 + i as f64 * 60_000.0 / bpm).round() as u32)
            .take_while(|t| *t < 300_000)
            .collect();
        let id = catalog
            .insert_track("synthetic", "/m/Contents/anchor.wav", [1; 32], 1)
            .unwrap()
            .id;
        let grid = TempoGrid::new(bpm, beats.clone(), 0.9, "synthetic").unwrap();
        catalog
            .store_computed_beat_grid(
                id,
                [1; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 300_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
        let exact_id = catalog
            .insert_track("exact", "/m/Contents/exact.wav", [2; 32], 1)
            .unwrap()
            .id;
        let exact_beats = (0..)
            .map(|i| (300.0 + i as f64 * 60_000.0 / 140.0).round() as u32)
            .take_while(|t| *t < 300_000)
            .collect();
        let exact = TempoGrid::new(140.0, exact_beats, 0.9, "synthetic").unwrap();
        catalog
            .store_computed_beat_grid(
                exact_id,
                [2; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 300_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &exact,
            )
            .unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![
                    LibraryTrack {
                        title: "Synthetic".into(),
                        duration_seconds: 300,
                        location: "file://localhost/Contents/anchor.wav".into(),
                        ..LibraryTrack::default()
                    },
                    LibraryTrack {
                        title: "Exact".into(),
                        duration_seconds: 300,
                        location: "file://localhost/Contents/exact.wav".into(),
                        ..LibraryTrack::default()
                    },
                ],
                roots: vec![],
            })
            .unwrap();
        drop(catalog);
        let output = dir.join("computed.xml");
        let report = export_library_xml(&path, &output, None, true).unwrap();
        assert!(report.preview_verified);
        let bytes = std::fs::read(&output).unwrap();
        let preview = oxidj_rekordbox::parse(&bytes).unwrap();
        assert_eq!(preview.tracks[1].tempos.len(), 1);
        let xml = std::str::from_utf8(&bytes).unwrap();
        assert!(xml.contains("<TRACK TrackID=\"2\" Name=\"Exact\" TotalTime=\"300\" AverageBpm=\"140.00\" Location=\"file://localhost/Contents/exact.wav\">\n      <TEMPO Inizio=\"0.300\" Bpm=\"140.00\" Metro=\"4/4\" Battito=\"1\"/>\n    </TRACK>"), "{xml}");
        let tempos = &preview.tracks[0].tempos;
        assert!(tempos.len() > 1, "quantization drift needs re-anchors");
        let mut anchor = 0;
        let fitted_period = 60_000.0 / export_computed_bpm(&grid);
        for i in 0..beats.len() {
            let fitted = 300.0 + i as f64 * fitted_period;
            while anchor + 1 < tempos.len()
                && (tempos[anchor + 1].start_seconds.parse::<f64>().unwrap() * 1000.0).round()
                    <= fitted.round()
            {
                anchor += 1;
                assert_eq!(tempos[anchor].beat.parse::<usize>().unwrap(), i % 4 + 1);
            }
            let start = (tempos[anchor].start_seconds.parse::<f64>().unwrap() * 1000.0).round();
            let anchor_index = ((start - 300.0) / fitted_period).round() as usize;
            let serialized_bpm = tempos[anchor].bpm.parse::<f64>().unwrap();
            assert_eq!(tempos[anchor].bpm, "123.46");
            let projected = start + (i - anchor_index) as f64 * 60_000.0 / serialized_bpm;
            assert!(
                (projected - fitted).abs() <= 1.5,
                "beat {i}: projected {projected}, fitted {fitted}"
            );
        }
        // Balanced jitter preserves the least-squares fitted period and first beat.
        let mut jittered = beats.clone();
        for (i, delta) in [(31, 4), (32, -4), (100, -4), (101, 4)] {
            jittered[i] = (jittered[i] as i32 + delta) as u32;
        }
        let jittered_grid = TempoGrid::new(bpm, jittered, 0.9, "synthetic").unwrap();
        assert_eq!(
            export_computed_bpm(&grid),
            export_computed_bpm(&jittered_grid)
        );
        let mut catalog = Catalog::open(&path).unwrap();
        catalog
            .store_computed_beat_grid(
                id,
                [1; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 300_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &jittered_grid,
            )
            .unwrap();
        drop(catalog);
        let jitter_output = dir.join("jitter.xml");
        assert!(
            export_library_xml(&path, &jitter_output, None, true)
                .unwrap()
                .preview_verified
        );
        assert_eq!(
            std::fs::read(jitter_output).unwrap(),
            bytes,
            "jitter must not move fitted anchors"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exact_computed_grid_matches_parent_full_xml() {
        use oxidj_core::tempo::TempoGrid;
        use oxidj_library::TempoBasis;
        let dir = std::env::temp_dir().join(format!(
            "oxidj-exact-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let id = catalog
            .insert_track("exact", "/m/Contents/exact.wav", [2; 32], 1)
            .unwrap()
            .id;
        let beats = (0..)
            .map(|i| (300.0 + i as f64 * 60_000.0 / 140.0).round() as u32)
            .take_while(|t| *t < 300_000)
            .collect();
        let grid = TempoGrid::new(140.0, beats, 0.9, "synthetic").unwrap();
        catalog
            .store_computed_beat_grid(
                id,
                [2; 32],
                TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 300_000,
                    range_min_bpm: 70,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![LibraryTrack {
                    title: "Exact".into(),
                    duration_seconds: 300,
                    location: "file://localhost/Contents/exact.wav".into(),
                    ..LibraryTrack::default()
                }],
                roots: vec![],
            })
            .unwrap();
        drop(catalog);
        let output = dir.join("exact.xml");
        assert!(
            export_library_xml(&path, &output, None, true)
                .unwrap()
                .preview_verified
        );
        // Full document captured from commit ddd0c4f using this exact fixture.
        let expected = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<DJ_PLAYLISTS Version=\"1.0.0\">\n",
            "  <PRODUCT Name=\"OxiDJ\" Version=\"0.1.0\" Company=\"OxiDJ\"/>\n",
            "  <COLLECTION Entries=\"1\">\n",
            "    <TRACK TrackID=\"1\" Name=\"Exact\" TotalTime=\"300\" AverageBpm=\"140.00\" Location=\"file://localhost/Contents/exact.wav\">\n",
            "      <TEMPO Inizio=\"0.300\" Bpm=\"140.00\" Metro=\"4/4\" Battito=\"1\"/>\n",
            "    </TRACK>\n  </COLLECTION>\n  <PLAYLISTS>\n",
            "    <NODE Type=\"0\" Name=\"ROOT\" Count=\"0\">\n",
            "    </NODE>\n  </PLAYLISTS>\n</DJ_PLAYLISTS>\n"
        );
        assert_eq!(std::fs::read(output).unwrap(), expected.as_bytes());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// M7 slice 5: `computed_grids` adds exactly one constant TEMPO to a no-grid
    /// track with a confident unique computed grid; vendor grids, low
    /// confidence, not analysed, no match and ambiguous matches all leave their
    /// track's bytes as in the plain export, with the exact decision reported.
    #[test]
    fn computed_grids_fill_only_confident_unique_no_grid_tracks() {
        use oxidj_core::tempo::TempoGrid;
        use oxidj_library::TempoBasis;
        let dir = std::env::temp_dir().join(format!(
            "oxidj-computed-grid-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let basis = TempoBasis {
            sample_rate: 44_100,
            duration_ms: 30_000,
            range_min_bpm: 70,
            range_max_bpm: 180,
        };
        let mut analysed = |name: &str, bpm: f64, confidence: f32| {
            let op = format!("op-{name}");
            let digest = match name {
                "V.wav" => [1; 32],
                "W.wav" => [2; 32],
                "L.wav" => [3; 32],
                "N.wav" => [4; 32],
                "A.wav" => [5; 32],
                _ => unreachable!(),
            };
            let id = catalog
                .insert_track(&op, &format!("/m/Contents/{name}"), digest, 1)
                .unwrap()
                .id;
            if bpm > 0.0 {
                let grid =
                    TempoGrid::new(bpm, vec![300, 769, 1_238], confidence, "taktus 0.1.0").unwrap();
                catalog
                    .store_computed_beat_grid(id, digest, basis, &grid)
                    .unwrap();
            }
        };
        analysed("V.wav", 128.0, 0.9);
        analysed("W.wav", 128.0, 0.5);
        analysed("L.wav", 128.0, 0.49);
        analysed("N.wav", 0.0, 0.0);
        analysed("A.wav", 126.5, 0.95);
        catalog
            .insert_track("twin-2", "/n/Contents/Twin/t.wav", [6; 32], 1)
            .unwrap();
        catalog
            .insert_track("twin-1", "/m/Contents/Twin/t.wav", [1; 32], 1)
            .unwrap();
        let track = |name: &str, tempo: u32, grid: bool| LibraryTrack {
            title: name.into(),
            tempo_hundredths_bpm: tempo,
            duration_seconds: 30,
            location: format!("file://localhost/Contents/{name}"),
            beat_grid: if grid {
                vec![LibraryBeat {
                    time_ms: 11,
                    tempo_hundredths_bpm: 12_345,
                    beat_in_bar: 3,
                }]
            } else {
                vec![]
            },
            ..LibraryTrack::default()
        };
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![
                    track("V.wav", 12_345, true),
                    track("W.wav", 0, false),
                    track("L.wav", 0, false),
                    track("N.wav", 0, false),
                    track("Twin/t.wav", 0, false),
                    track("missing.wav", 0, false),
                    track("A.wav", 12_000, false),
                ],
                roots: vec![LibraryNode::Playlist {
                    name: "P".into(),
                    members: vec![1, 0],
                }],
            })
            .unwrap();
        drop(catalog);
        let export = |name: &str, computed: bool| {
            let out = dir.join(name);
            let report = export_library_xml(&path, &out, None, computed).unwrap();
            (report, std::fs::read_to_string(out).unwrap())
        };
        let (plain_report, plain) = export("plain.xml", false);
        assert!(plain_report.computed_grids.is_empty());
        let (report, computed) = export("computed.xml", true);
        use ComputedGridDecision as D;
        assert_eq!(
            report.computed_grids,
            [
                D::VendorKept,
                D::Written,
                D::LowConfidence,
                D::NotAnalyzed,
                D::Ambiguous,
                D::NoMatch,
                D::Written
            ]
        );
        // Expected bytes: the plain export with exactly two tracks gaining one
        // TEMPO each (W: AverageBpm filled; A: its own AverageBpm kept).
        let tempo = |bpm: &str| {
            format!(
                "      <TEMPO Inizio=\"0.300\" Bpm=\"{bpm}\" Metro=\"4/4\" Battito=\"1\"/>\n    </TRACK>"
            )
        };
        let w_plain =
            "TotalTime=\"30\" AverageBpm=\"0.00\" Location=\"file://localhost/Contents/W.wav\"/>";
        let a_plain =
            "TotalTime=\"30\" AverageBpm=\"120.00\" Location=\"file://localhost/Contents/A.wav\"/>";
        assert_eq!(plain.matches(w_plain).count(), 1, "{plain}");
        assert_eq!(plain.matches(a_plain).count(), 1, "{plain}");
        let expected = plain
            .replace(
                w_plain,
                &format!(
                    "TotalTime=\"30\" AverageBpm=\"128.00\" Location=\"file://localhost/Contents/W.wav\">\n{}",
                    tempo("128.00")
                ),
            )
            .replace(
                a_plain,
                &format!(
                    "TotalTime=\"30\" AverageBpm=\"120.00\" Location=\"file://localhost/Contents/A.wav\">\n{}",
                    tempo("126.50")
                ),
            );
        assert_eq!(computed, expected);
        // Vendor track: unchanged even though a confident computed grid exists.
        assert!(
            computed
                .contains("<TEMPO Inizio=\"0.011\" Bpm=\"123.45\" Metro=\"4/4\" Battito=\"3\"/>")
        );
        assert_eq!(computed.matches("<TEMPO ").count(), 3);
        // The catalog is only read: a later plain export is byte-identical.
        let (_, again) = export("again.xml", false);
        assert_eq!(again, plain);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
