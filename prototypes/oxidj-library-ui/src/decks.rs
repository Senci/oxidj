//! M8/D1 + D2: the deck area, playing through the realtime engine.
//!
//! Top to bottom: a slim section bar (one chevron toggle per optional
//! section), ONE merged zoomed detail waveform (deck A above the seam growing
//! up, deck B below growing down, one time axis, one playhead), a thin
//! club-standard control strip (A left, B right, CUE/PLAY outermost), an
//! optional D4 mixer (trim, 3-band EQ, filter, faders, crossfader, meters;
//! see `mixer_view`) and, at the bottom, two SEPARATE
//! full-track overviews (A first, B second). Every section is optional and
//! persisted in [`Settings`]; the whole area still toggles with Ctrl+D.
//!
//! Decks are told apart by temperature (A warm, B cool, or the Classic
//! cyan/purple preset), a tinted half wash, a coloured rail, a faint
//! watermark letter and position (A always above / left).
//!
//! D2: every control drives the `oxidj-audio` engine (CPAL output, both
//! decks mixed at unity; a silent paced output when no device opens). A
//! loaded track decodes to RAM off the UI thread with progress, then plays;
//! the playhead is the audio callback's sample position, never the frame
//! clock. CUE follows CDJ rules (set at stop, preview while held, return).
//! Your hot cues are saved asynchronously with a session-only fallback; imported Rekordbox
//! cues and loops are drawn as stored and never written back.

use crate::LibraryApp;
use crate::beat_grid::{self, BeatGrid, GridColours};
use crate::deck_audio::Loading;
use crate::icons::Icon;
use crate::settings::{DeckArrangement, DeckPalette, DeckSections, Playhead, TempoRange};
use crate::theme::ColorTokens;
use crate::track_waveform::{GridSource, Loaded};
use crate::waveform_view::pick_level;
use eframe::egui::{self, Color32, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use oxidj_application::{WaveformBand, WaveformPeaks};
use oxidj_audio::{
    Assign, ChannelParams, Command, Curve, Engine, METERS, Meter, MixerParams, Renderer,
};
use oxidj_library::{Catalog, LibraryCue, TrackDetails};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Deck letters, A first.
pub const DECKS: [&str; 2] = ["A", "B"];
/// Height of the section bar holding the collapse toggles.
pub const SECTION_BAR_HEIGHT: f32 = 24.0;
/// One full-track overview strip.
pub const OVERVIEW_HEIGHT: f32 = 34.0;
/// Gap between stacked deck-area sections.
pub const GAP: f32 = 4.0;
/// Hot-cue pads per deck.
pub const PADS: usize = 8;
/// Detail window per "bar" when a deck has no beat grid (2/4/8/16 s).
pub const NO_GRID_BAR_MS: f64 = 2000.0;
/// Quiet caption in a half/overview whose waveform is unavailable.
pub const NOT_READY: &str = "Waveform not available";
/// Rail width on each half's / overview's left edge.
pub const RAIL: f32 = 4.0;
/// Overview content starts after the rail and the deck chip.
pub const OVERVIEW_INSET: f32 = RAIL + 22.0;
/// Width of the anti-aliasing fringe along the waveform edge.
const FRINGE: f32 = 1.0;
/// Display auto-gain ceiling (a near-silent track is not blown up).
const MAX_GAIN: f32 = 4.0;
/// Auto-gain target: the loudest column reaches this fraction of the half.
const GAIN_TARGET: f32 = 0.95;

/// Rekordbox-like default hot-cue colours when the source stores none.
pub const PAD_COLOURS: [Color32; PADS] = [
    Color32::from_rgb(0xe5, 0x48, 0x4d),
    Color32::from_rgb(0xf7, 0x6b, 0x15),
    Color32::from_rgb(0xff, 0xc5, 0x3d),
    Color32::from_rgb(0x46, 0xa7, 0x58),
    Color32::from_rgb(0x12, 0xa5, 0x94),
    Color32::from_rgb(0x00, 0x90, 0xff),
    Color32::from_rgb(0x8e, 0x4e, 0xc6),
    Color32::from_rgb(0xd6, 0x40, 0x9f),
];

// ---------------------------------------------------------------- colours

/// Every colour one deck paints with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckColours {
    /// Deck accent: rail, bar lines, chip fill, active buttons.
    pub outer: Color32,
    /// W12 band colours (deep low, mid, pale high core on dark themes;
    /// on light themes the core is the darkest). Each >= 3:1 on the plate
    /// and adjacent bands >= 1.5:1 apart, so the three layers separate.
    pub low: Color32,
    pub mid: Color32,
    pub high: Color32,
    pub wash: Color32,
    pub beat: Color32,
    pub watermark: Color32,
    /// Text on an `outer` chip (>= 4.5:1).
    pub chip_text: Color32,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// WCAG relative luminance.
pub fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio of two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The deck palette for `deck` (0 = A) on the current theme.
pub fn deck_colours(palette: DeckPalette, deck: usize, tokens: ColorTokens) -> DeckColours {
    let light = luminance(tokens.background) > 0.4;
    let a = deck == 0;
    // Accent (rail/chip/buttons), unchanged from D1.
    let outer = match (palette, a, light) {
        (DeckPalette::WarmCool, true, false) => rgb(0xff, 0x9e, 0x3d),
        (DeckPalette::WarmCool, true, true) => rgb(0xb0, 0x52, 0x00),
        (DeckPalette::WarmCool, false, false) => rgb(0x4c, 0x8d, 0xff),
        (DeckPalette::WarmCool, false, true) => rgb(0x1f, 0x5f, 0xd6),
        (DeckPalette::Classic, true, false) => rgb(0x7d, 0xcf, 0xff),
        (DeckPalette::Classic, true, true) => rgb(0x00, 0x71, 0x97),
        (DeckPalette::Classic, false, false) => rgb(0xbb, 0x9a, 0xf7),
        (DeckPalette::Classic, false, true) => rgb(0x7a, 0x3f, 0xd1),
    };
    // W12 bands: [low, mid, high].
    let [low, mid, high] = match (palette, a, light) {
        // Warm A: deep red-orange low, amber mid, pale-yellow core.
        (DeckPalette::WarmCool, true, false) => [
            rgb(0xe8, 0x59, 0x0c),
            rgb(0xff, 0xb3, 0x40),
            rgb(0xff, 0xf4, 0xc2),
        ],
        (DeckPalette::WarmCool, true, true) => [
            rgb(0xdc, 0x4c, 0x0c),
            rgb(0x7a, 0x4a, 0x00),
            rgb(0x2e, 0x16, 0x00),
        ],
        // Cool B: deep blue low, cyan mid, ice-white core.
        (DeckPalette::WarmCool, false, false) => [
            rgb(0x3a, 0x6d, 0xf0),
            rgb(0x22, 0xd3, 0xee),
            rgb(0xe6, 0xfb, 0xff),
        ],
        (DeckPalette::WarmCool, false, true) => [
            rgb(0x3b, 0x7d, 0xdd),
            rgb(0x00, 0x68, 0x7e),
            rgb(0x00, 0x1f, 0x33),
        ],
        // Classic: cyan A, purple B.
        (DeckPalette::Classic, true, false) => [
            rgb(0x2a, 0x8f, 0xd6),
            rgb(0x7d, 0xcf, 0xff),
            rgb(0xe6, 0xf7, 0xff),
        ],
        (DeckPalette::Classic, true, true) => [
            rgb(0x2f, 0x7f, 0xbf),
            rgb(0x00, 0x5f, 0x87),
            rgb(0x00, 0x24, 0x3a),
        ],
        (DeckPalette::Classic, false, false) => [
            rgb(0x7a, 0x4f, 0xd8),
            rgb(0xbb, 0x9a, 0xf7),
            rgb(0xf3, 0xec, 0xff),
        ],
        (DeckPalette::Classic, false, true) => [
            rgb(0x8a, 0x5a, 0xd8),
            rgb(0x5a, 0x2f, 0xa8),
            rgb(0x24, 0x0f, 0x4a),
        ],
    };
    let chip_text = crate::theme::ink_on(outer);
    DeckColours {
        outer,
        low,
        mid,
        high,
        wash: alpha(outer, if light { 26 } else { 18 }),
        beat: alpha(outer, 80),
        watermark: alpha(outer, if light { 36 } else { 22 }),
        chip_text,
    }
}

/// Colour of hot cue `n` (1-based) from the stored cue or the default pad colour.
fn pad_colour(n: usize, cue: Option<&LibraryCue>) -> Color32 {
    cue.and_then(|c| c.colour)
        .map(|[r, g, b]| rgb(r, g, b))
        .unwrap_or(PAD_COLOURS[(n.max(1) - 1) % PADS])
}

/// Imported colours keep precedence; local metadata supplies all other pads.
fn deck_pad_colour(deck: &Deck, n: usize) -> Color32 {
    if let Some(cue) = deck.track.as_ref().and_then(|t| t.hot_cue(n)) {
        return pad_colour(n, Some(cue));
    }
    deck.pads[n - 1]
        .as_ref()
        .and_then(|c| c.colour)
        .map_or_else(|| pad_colour(n, None), |[r, g, b]| rgb(r, g, b))
}

fn deck_pad_name(deck: &Deck, n: usize) -> Option<&str> {
    if deck.track.as_ref().and_then(|t| t.hot_cue(n)).is_some() {
        return None;
    }
    deck.pads[n - 1].as_ref().and_then(|c| c.name.as_deref())
}

/// One row, Unicode-safe ellipsis, using the same painter and font as its caller.
fn cue_text(
    painter: &egui::Painter,
    text: String,
    width: f32,
    font: FontId,
    ink: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, ink);
    job.wrap.max_width = width.max(0.0);
    job.wrap.max_rows = 1;
    painter.layout_job(job)
}

// ------------------------------------------------------------------ model

/// A track loaded on a deck (read once, on load).
pub(crate) struct DeckTrack {
    pub(crate) id: u64,
    pub(crate) imported_position: Option<usize>,
    pub(crate) imported_location: Option<String>,
    pub(crate) name: String,
    /// Imported key.
    pub(crate) key: Option<String>,
    /// Audio file (decoded on load).
    pub(crate) path: PathBuf,
    pub(crate) duration_ms: f64,
    /// `None` = not analysed yet (time grid + quiet caption instead).
    pub(crate) peaks: Option<WaveformPeaks>,
    /// Imported grid wins over a computed one (same rule as the details panel).
    pub(crate) grid: Option<(BeatGrid, GridSource)>,
    pub(crate) grid_error: Option<String>,
    /// Imported Rekordbox cues and loops, as stored.
    pub(crate) cues: Vec<LibraryCue>,
    /// Loudest band extent over the whole track (auto-gain input).
    pub(crate) loudest: f32,
    /// Constant-tempo fit of `grid` (SYNC, BPM display, seam readout).
    pub(crate) fit: Option<GridFit>,
    /// Analyser confidence of a computed grid (`None` for imported grids).
    pub(crate) confidence: Option<f32>,
    /// Analyser BPM of a computed grid: its beat times are quantized, so the
    /// display uses this instead of a fit over them.
    pub(crate) computed_bpm: Option<f64>,
    pub(crate) computed: Result<Option<crate::track_waveform::ComputedTempo>, String>,
    pub(crate) source_sha256: [u8; 32],
    pub(crate) key_suggestion: Option<oxidj_core::key::Key>,
}

impl DeckTrack {
    #[cfg(test)]
    pub(crate) fn read(catalog: Option<&Catalog>, item: &TrackDetails) -> Self {
        Self::read_with_position(catalog, item, None)
    }

    pub(crate) fn read_with_position(
        catalog: Option<&Catalog>,
        item: &TrackDetails,
        imported_position: Option<usize>,
    ) -> Self {
        let loaded = Loaded::read_with_position(catalog, item, imported_position);
        let peaks = loaded.computed.ok().flatten();
        let (grid, grid_error) = match loaded.grid {
            Ok(grid) => (grid, None),
            Err(error) => (None, Some(error)),
        };
        let (confidence, computed_bpm) = match (&grid, &loaded.tempo) {
            (Some((_, GridSource::Computed)), Ok(Some(tempo))) => {
                (Some(tempo.confidence), Some(tempo.bpm))
            }
            _ => (None, None),
        };
        let fit = match (&grid, &loaded.tempo) {
            (Some((_, GridSource::Computed)), Ok(Some(tempo))) if tempo.steady.is_some() => {
                tempo.steady.map(|fit| {
                    let first = f64::from(tempo.beats_ms[0]);
                    let anchor = fit.start_beat(first, tempo.correction_ms).0;
                    GridFit {
                        beat_ms: fit.period_ms,
                        anchor_ms: anchor,
                        residual_ms: 0.0,
                    }
                })
            }
            _ => grid.as_ref().and_then(|(g, _)| GridFit::of(g)),
        };
        let computed_bpm = match (&grid, &loaded.tempo) {
            (Some((_, GridSource::Computed)), Ok(Some(tempo))) => tempo
                .steady
                .map(|fit| 60_000.0 / fit.period_ms)
                .or(computed_bpm),
            _ => computed_bpm,
        };
        let cues = loaded.cues.unwrap_or_default();
        let duration_ms = match &peaks {
            Some(p) => p.sample_count() as f64 * 1000.0 / f64::from(p.sample_rate().max(1)),
            None => item.duration_seconds.unwrap_or(0.0) * 1000.0,
        };
        let loudest = peaks.as_ref().map_or(1.0, loudest_extent);
        Self {
            id: item.track.id.as_u64(),
            imported_position,
            imported_location: None,
            name: std::path::Path::new(&item.track.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            key: None,
            key_suggestion: None,
            path: PathBuf::from(&item.track.path),
            duration_ms,
            peaks,
            grid,
            grid_error,
            cues,
            loudest,
            fit,
            confidence,
            computed_bpm,
            computed: loaded.tempo,
            source_sha256: item.track.sha256,
        }
    }

    /// Update display text without touching source-verified preparation/transport.
    pub(crate) fn rename_from(&mut self, row: Option<&crate::library_rows::Row>) {
        let Some(row) = row else {
            return;
        };
        self.name = match &row.artist {
            Some(artist) if !artist.is_empty() => format!("{} – {artist}", row.title),
            _ => row.title.clone(),
        };
    }

    /// Show title, artist and key as the library does.
    pub(crate) fn name_from(&mut self, row: Option<&crate::library_rows::Row>) {
        self.rename_from(row);
        let Some(row) = row else {
            return;
        };
        self.key = row.key.as_ref().map(|_| row.cell(4));
        self.key_suggestion = row.key_suggestion;
    }

    /// The fit when the grid is constant for its source: what SYNC and the
    /// seam readout both align on.
    pub(crate) fn constant_fit(&self) -> Option<GridFit> {
        let source = self.grid.as_ref()?.1;
        self.fit.filter(|fit| fit.constant_for(source))
    }

    /// Track BPM at `ms`: the analyser BPM of a computed grid, the constant
    /// fit when the grid is constant, else the local beat length. Display
    /// only: SYNC keeps its own grid gate.
    pub(crate) fn bpm_at(&self, ms: f64) -> Option<f64> {
        if self.computed_bpm.is_some() {
            return self.computed_bpm;
        }
        match self.fit {
            Some(fit) if fit.constant() => Some(fit.bpm()),
            _ => beat_len_at(self.beat_grid()?, ms).map(|len| 60_000.0 / len),
        }
    }

    /// Display gain: auto-gain lifts quiet masters so the loudest column
    /// fills [`GAIN_TARGET`] of the half (display only, audio unchanged).
    pub(crate) fn gain(&self, auto: bool) -> f32 {
        if auto && self.loudest > f32::EPSILON {
            (GAIN_TARGET / self.loudest).clamp(1.0, MAX_GAIN)
        } else {
            1.0
        }
    }

    pub(crate) fn beat_grid(&self) -> Option<&BeatGrid> {
        self.grid.as_ref().map(|(g, _)| g)
    }

    /// Imported hot cue `n` (1..=8).
    pub(crate) fn hot_cue(&self, n: usize) -> Option<&LibraryCue> {
        self.cues.iter().find(|c| c.hot_cue == Some(n as u32))
    }
}

fn amplitude_ext(p: oxidj_application::WaveformPeak) -> f32 {
    let s = |v: u8| ((f32::from(v) - 128.0) / 127.0).clamp(-1.0, 1.0);
    s(p.max()).max(-s(p.min())).max(0.0)
}

fn loudest_extent(peaks: &WaveformPeaks) -> f32 {
    let level = peaks.level_count() - 1;
    WaveformBand::ALL
        .iter()
        .filter_map(|b| peaks.band(level, *b))
        .flat_map(|col| col.iter().map(|p| amplitude_ext(*p)))
        .fold(0.0, f32::max)
}

/// A deck's audio: decoding, playable from RAM, or refused.
#[derive(Default)]
pub(crate) enum DeckAudio {
    #[default]
    None,
    Loading(Loading),
    /// Handed to the engine; positions convert at the track's own rate.
    Ready {
        rate: u32,
    },
    Failed(String),
}

/// Constant-tempo model of a beat grid: `time = anchor + i × beat` fitted
/// to every beat by least squares (imported beat times are whole ms, so a
/// single beat pair is not precise enough for sub-millisecond SYNC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GridFit {
    pub(crate) beat_ms: f64,
    pub(crate) anchor_ms: f64,
    /// Largest distance of a beat from the fitted line.
    pub(crate) residual_ms: f64,
}

/// A grid whose beats stray further than this from one tempo is variable
/// (tempo changes); SYNC refuses it.
pub(crate) const MAX_GRID_RESIDUAL_MS: f64 = 3.0;

impl GridFit {
    pub(crate) fn of(grid: &BeatGrid) -> Option<Self> {
        let beats = grid.beats_in((f64::NEG_INFINITY, f64::INFINITY));
        if beats.len() < 2 {
            return None;
        }
        let n = beats.len() as f64;
        let (mut si, mut st, mut sii, mut sit) = (0.0, 0.0, 0.0, 0.0);
        for (i, (t, _)) in beats.iter().enumerate() {
            let i = i as f64;
            (si, st, sii, sit) = (si + i, st + t, sii + i * i, sit + i * t);
        }
        let beat_ms = (n * sit - si * st) / (n * sii - si * si);
        let anchor_ms = (st - beat_ms * si) / n;
        let residual_ms = beats
            .iter()
            .enumerate()
            .map(|(i, (t, _))| (t - (anchor_ms + i as f64 * beat_ms)).abs())
            .fold(0.0, f64::max);
        (beat_ms.is_finite() && beat_ms > 0.0 && anchor_ms.is_finite()).then_some(Self {
            beat_ms,
            anchor_ms,
            residual_ms,
        })
    }

    pub(crate) fn constant(&self) -> bool {
        self.residual_ms <= MAX_GRID_RESIDUAL_MS
    }

    fn constant_for(&self, source: GridSource) -> bool {
        // Taktus emits beats on a 100 Hz onset grid: one frame is 10 ms.
        let tolerance = if matches!(source, GridSource::Computed) {
            1000.0 / oxidj_application::ONSETS_PER_SECOND as f64
        } else {
            MAX_GRID_RESIDUAL_MS
        };
        self.residual_ms <= tolerance
    }

    pub(crate) fn bpm(&self) -> f64 {
        60_000.0 / self.beat_ms
    }

    /// Fraction `0..1` of the beat at track time `ms`.
    pub(crate) fn phase(&self, ms: f64) -> f64 {
        ((ms - self.anchor_ms) / self.beat_ms).rem_euclid(1.0)
    }
}

/// What SYNC sends: the follower's speed and both constant grids (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SyncPlan {
    pub(crate) speed: f64,
    pub(crate) fit: GridFit,
    pub(crate) master: usize,
    pub(crate) master_fit: GridFit,
}

/// SYNC deck `d` to the other deck: match its tempo (track BPM × speed)
/// and phase. `Err` is the visible refusal reason.
pub(crate) fn sync_plan(decks: &[Deck; 2], d: usize, range_pct: f32) -> Result<SyncPlan, String> {
    let master = 1 - d;
    let mut fits = [None; 2];
    for k in [d, master] {
        let letter = DECKS[k];
        let deck = &decks[k];
        let Some(track) = &deck.track else {
            return Err(format!("SYNC: deck {letter} is empty"));
        };
        if !deck.ready() {
            return Err(format!("SYNC: deck {letter} is not playable yet"));
        }
        if track.beat_grid().is_none() {
            if let Some(reason) = &track.grid_error {
                return Err(format!(
                    "SYNC: deck {letter} beat grid unavailable: {reason}"
                ));
            }
            return Err(format!("SYNC: deck {letter} has no beat grid"));
        }
        if let Some(c) = track
            .confidence
            .filter(|c| *c < crate::track_waveform::LOW_CONFIDENCE)
        {
            let confidence = crate::track_waveform::format_confidence(c);
            return Err(format!(
                "SYNC: deck {letter} grid confidence is low ({confidence})"
            ));
        }
        match track.constant_fit() {
            Some(fit) => fits[k] = Some(fit),
            _ => {
                return Err(format!(
                    "SYNC: deck {letter} grid does not fit a constant tempo"
                ));
            }
        }
    }
    let (Some(fit), Some(master_fit)) = (fits[d], fits[master]) else {
        return Err("SYNC: no beat grid".into());
    };
    let speed = master_fit.bpm() * decks[master].speed() / fit.bpm();
    let pct = (speed - 1.0) * 100.0;
    if pct.abs() > f64::from(range_pct) + 1e-9 {
        return Err(format!(
            "SYNC: needs {pct:+.1} %, beyond the ±{range_pct:.0} % tempo range"
        ));
    }
    Ok(SyncPlan {
        speed,
        fit,
        master,
        master_fit,
    })
}

/// Preserve imported pad metadata in the same value as locally saved pads.
pub(crate) fn saved_pad(cue: &LibraryCue) -> oxidj_library::SavedHotCue {
    oxidj_library::SavedHotCue {
        start_ms: cue.start_ms,
        end_ms: cue.end_ms,
        name: (!cue.name.is_empty()).then(|| cue.name.clone()),
        colour: cue.colour,
    }
}

/// A deck-local engine request (converted to source frames on flush).
enum Op {
    Sync(SyncPlan),
    TogglePlay,
    CueDown,
    CueUp,
    Seek(f64),
    RecallLoop(f64, f64),
    LeaveLoop,
    LoopIn,
    LoopOut,
    LoopScale(f64),
}

/// Linear deck volume `0..=1` (default unity).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Volume(pub(crate) f32);

impl Default for Volume {
    fn default() -> Self {
        Self(1.0)
    }
}

/// D4 channel knobs of one deck (UI units; the channel fader is
/// [`Deck::volume`]). Kept across track loads, like a hardware mixer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChannelUi {
    /// Trim in dB (±[`oxidj_audio::TRIM_DB`]).
    pub(crate) trim_db: f32,
    /// Low, mid, high in dB; at or below [`oxidj_audio::EQ_KILL_DB`] = kill.
    pub(crate) eq_db: [f32; 3],
    /// −1 low-pass .. 0 off .. +1 high-pass.
    pub(crate) filter: f32,
    pub(crate) assign: Assign,
    /// Cue button: when active, this channel is routed to the headphone cue bus.
    pub(crate) cue: bool,
}

impl Default for ChannelUi {
    fn default() -> Self {
        Self {
            trim_db: 0.0,
            eq_db: [0.0; 3],
            filter: 0.0,
            assign: Assign::Thru,
            cue: false,
        }
    }
}

/// A level meter as drawn: decaying peak and clip-indicator hold, fed by
/// the engine's meter readings once per UI frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct MeterLevel {
    /// Displayed peak (linear, 1.0 = 0 dBFS).
    pub(crate) level: f32,
    /// UI frames the clip indicator stays lit.
    pub(crate) clip_frames: u32,
}

/// Frames a clip stays lit (~1.5 s at 60 fps).
pub(crate) const CLIP_HOLD_FRAMES: u32 = 90;
/// Per-frame decay of the displayed peak.
const METER_DECAY: f32 = 0.88;

impl MeterLevel {
    pub(crate) fn update(&mut self, reading: Meter) {
        let peak = if reading.peak.is_finite() {
            reading.peak.max(0.0)
        } else {
            0.0
        };
        self.level = peak.max(self.level * METER_DECAY);
        if self.level < 1e-4 {
            self.level = 0.0;
        }
        self.clip_frames = if reading.clip {
            CLIP_HOLD_FRAMES
        } else {
            self.clip_frames.saturating_sub(1)
        };
    }

    pub(crate) fn clipping(&self) -> bool {
        self.clip_frames > 0
    }

    /// Still animating (needs repaints).
    pub(crate) fn active(&self) -> bool {
        self.level > 0.0 || self.clipping()
    }
}

/// One deck: the loaded track, its audio and a mirror of the engine's
/// state (position, play, cue, loop), refreshed every frame from the audio
/// callback's snapshot. Controls queue engine commands; only a seek also
/// moves the mirror at once (scrub feel) until the callback confirms it.
#[derive(Default)]
pub(crate) struct Deck {
    pub(crate) grid_open: bool,
    pub(crate) grid_note: Option<String>,
    pub(crate) track: Option<DeckTrack>,
    pub(crate) audio: DeckAudio,
    pub(crate) position_ms: f64,
    pub(crate) playing: bool,
    pub(crate) previewing: bool,
    pub(crate) cue_ms: f64,
    /// Tempo fader in percent (within the Settings range).
    pub(crate) tempo_pct: f32,
    /// Key lock (master tempo): the fader changes tempo, not pitch.
    pub(crate) keylock: bool,
    /// SYNC is on: the speed follows the other deck's tempo.
    pub(crate) sync: bool,
    /// Speed set by SYNC (exact; the fader shows it while SYNC is on).
    sync_speed: Option<f64>,
    /// Why the last SYNC press was refused (shown until the next press or load).
    pub(crate) sync_note: Option<String>,
    /// Channel fader (mixer); out of the path whenever the mixer is hidden.
    pub(crate) volume: Volume,
    /// D4 channel knobs (trim, EQ, filter, crossfader assign).
    pub(crate) channel: ChannelUi,
    pub(crate) loop_in: Option<f64>,
    /// Active manual loop `[start, end)`.
    pub(crate) loop_range: Option<(f64, f64)>,
    /// Pad that owns the running loop (scaling never edits its saved value).
    loop_pad: Option<usize>,
    /// Hot-cue pads (ms), seeded from the imported hot cues.
    pub(crate) pads: [Option<oxidj_library::SavedHotCue>; PADS],
    pub(crate) saved_cues: crate::saved_cues::DeckCues,
    /// CUE key (Q / P) is held and owes a release.
    pub(crate) cue_held: bool,
    /// CUE button is held by the pointer and owes a release.
    pub(crate) cue_pointer: bool,
    /// Album artwork: async load, decoded texture, or the placeholder.
    pub(crate) art: crate::artwork::DeckArt,
    outbox: Vec<Op>,
    /// The engine still plays the previous track: unload it before anything
    /// else is sent for this deck (a failed replacement must not leave
    /// hidden, uncontrollable audio).
    unload: bool,
    sent_gain: Option<f32>,
    sent_speed: Option<f64>,
    sent_keylock: Option<bool>,
}

impl Deck {
    /// Show `track` and start decoding its audio off the UI thread.
    pub(crate) fn load(&mut self, track: DeckTrack) {
        let mut pads = [const { None }; PADS];
        for (n, pad) in pads.iter_mut().enumerate() {
            *pad = track.hot_cue(n + 1).map(saved_pad);
        }
        let audio = DeckAudio::Loading(Loading::spawn(track.path.clone()));
        *self = Self {
            track: Some(track),
            audio,
            pads,
            tempo_pct: self.tempo_pct,
            keylock: self.keylock,
            volume: self.volume,
            channel: self.channel,
            sent_gain: self.sent_gain,
            sent_speed: self.sent_speed,
            sent_keylock: self.sent_keylock,
            unload: true,
            ..Self::default()
        };
    }

    /// Legacy cue-position assertions keep testing times; loop tests compare
    /// the complete pad value directly.
    #[cfg(test)]
    pub(crate) fn pad_ms(&self, slot: usize) -> Option<f64> {
        self.pads[slot].as_ref().map(|cue| f64::from(cue.start_ms))
    }

    /// Audio decoded and handed to the engine: the controls are live.
    pub(crate) fn ready(&self) -> bool {
        self.track.is_some() && matches!(self.audio, DeckAudio::Ready { .. })
    }

    pub(crate) fn duration(&self) -> f64 {
        self.track.as_ref().map_or(0.0, |t| t.duration_ms)
    }

    /// Position, length and live speed for the shared overview scale.
    pub(crate) fn overview_span(&self) -> Option<crate::overview_scale::DeckSpan> {
        (self.duration() > 0.0).then(|| crate::overview_scale::DeckSpan {
            position_ms: self.position_ms,
            duration_ms: self.duration(),
            rate: self.speed(),
        })
    }

    /// Effective speed multiplier: SYNC's while it is on, else the fader's.
    pub(crate) fn speed(&self) -> f64 {
        self.sync_speed
            .unwrap_or(1.0 + f64::from(self.tempo_pct) / 100.0)
    }

    /// SYNC off; the fader keeps the synced tempo (clamped to `range`).
    pub(crate) fn sync_off(&mut self, range: f32) {
        if let Some(speed) = self.sync_speed.take() {
            self.tempo_pct = (((speed - 1.0) * 100.0) as f32).clamp(-range, range);
        }
        self.sync = false;
    }

    pub(crate) fn toggle_keylock(&mut self) {
        self.keylock = !self.keylock;
    }

    fn queue(&mut self, op: Op) {
        if self.ready() {
            self.outbox.push(op);
        }
    }

    /// Jump to `ms` (seek, scrub, hot cue); the mirror moves at once.
    pub(crate) fn seek(&mut self, ms: f64) {
        if self.ready() {
            self.position_ms = ms.clamp(0.0, self.duration());
            self.queue(Op::Seek(self.position_ms));
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        self.queue(Op::TogglePlay);
    }

    /// CUE pressed (CDJ): playing → stop at the cue point; paused off the
    /// cue point → set it here; paused on it → preview while held.
    pub(crate) fn cue_down(&mut self) {
        self.queue(Op::CueDown);
    }

    /// CUE released: a preview returns to the cue point.
    pub(crate) fn cue_up(&mut self) {
        self.queue(Op::CueUp);
    }

    /// Empty pads save the active loop or current cue. Loop recall is one
    /// atomic audio command; cue recall exits a running loop before seeking.
    pub(crate) fn pad(&mut self, index: usize) {
        if !self.ready() || index >= PADS {
            return;
        }
        match self.pads[index].clone() {
            Some(cue) => {
                let start = f64::from(cue.start_ms);
                if let Some(end) = cue.end_ms {
                    let end = f64::from(end);
                    if self.loop_pad == Some(index) && self.loop_range.is_some() {
                        self.leave_loop();
                    } else if end <= self.duration() && end - start >= oxidj_audio::MIN_LOOP_MS {
                        self.queue(Op::RecallLoop(start, end));
                        self.position_ms = start;
                        self.loop_in = Some(start);
                        self.loop_range = Some((start, end));
                        self.loop_pad = Some(index);
                    } else {
                        // Invalid imported ranges still work as jump points.
                        self.leave_loop();
                        self.seek(start);
                    }
                } else {
                    // Always queue this, even when the last snapshot has no loop.
                    self.leave_loop();
                    self.seek(start);
                }
            }
            None => {
                let (start, end) = self.loop_range.map_or((self.position_ms, None), |(a, b)| {
                    (a, Some(b.round() as u32))
                });
                self.pads[index] = Some(oxidj_library::SavedHotCue {
                    start_ms: start.round() as u32,
                    end_ms: end,
                    name: None,
                    colour: None,
                });
                self.saved_cues
                    .change(index, None, self.pads[index].clone());
                if end.is_some() {
                    self.loop_pad = Some(index);
                }
            }
        }
    }

    /// Imported cues are read-only; only locally set pads may be cleared.
    fn clear_pad(&mut self, index: usize) {
        if self.ready()
            && index < PADS
            && self
                .track
                .as_ref()
                .and_then(|t| t.hot_cue(index + 1))
                .is_none()
            && let Some(previous) = self.pads[index].take()
        {
            self.saved_cues.change(index, Some(previous), None);
        }
    }

    fn leave_loop(&mut self) {
        self.queue(Op::LeaveLoop);
        self.loop_pad = None;
        self.loop_range = None;
    }

    pub(crate) fn loop_in(&mut self) {
        self.loop_pad = None;
        self.queue(Op::LoopIn);
    }

    /// OUT closes a loop after IN; on an active loop it exits the loop.
    pub(crate) fn loop_out(&mut self) {
        // Keep ownership until the next snapshot: a pad pressed after OUT
        // must idempotently leave, not re-enter using the stale active range.
        self.queue(Op::LoopOut);
    }

    pub(crate) fn loop_scale(&mut self, factor: f64) {
        self.queue(Op::LoopScale(factor));
    }
}

/// Rects of the last frame (tests drive real input with them).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DeckLayout {
    pub(crate) area: Option<Rect>,
    pub(crate) toggles: Option<[Rect; 4]>,
    pub(crate) detail: Option<Rect>,
    /// Deck A (upper) and deck B (lower) halves of the merged detail view.
    pub(crate) halves: Option<[Rect; 2]>,
    pub(crate) playhead_x: Option<f32>,
    /// Track-time window `[start, end)` ms each half shows.
    pub(crate) windows: [Option<(f64, f64)>; 2],
    pub(crate) readout: Option<Rect>,
    pub(crate) strip: Option<Rect>,
    pub(crate) cue: [Option<Rect>; 2],
    pub(crate) play: [Option<Rect>; 2],
    pub(crate) sync: [Option<Rect>; 2],
    pub(crate) grid_toggle: [Option<Rect>; 2],
    pub(crate) grid_buttons: [Option<[Rect; 5]>; 2],
    pub(crate) key_lock: [Option<Rect>; 2],
    pub(crate) load: [Option<Rect>; 2],
    pub(crate) tempo: [Option<Rect>; 2],
    /// Track metadata block, large BPM number, time remaining, range button.
    pub(crate) metadata: [Option<Rect>; 2],
    pub(crate) bpm: [Option<Rect>; 2],
    pub(crate) time: [Option<Rect>; 2],
    pub(crate) range: [Option<Rect>; 2],
    pub(crate) pads: [Option<[Rect; PADS]>; 2],
    /// IN, OUT, ½, ×2.
    pub(crate) loops: [Option<[Rect; 4]>; 2],
    pub(crate) mixer: Option<Rect>,
    /// Channel faders.
    pub(crate) volume: [Option<Rect>; 2],
    pub(crate) trim: [Option<Rect>; 2],
    /// Low, mid, high EQ knobs.
    pub(crate) eq: [Option<[Rect; 3]>; 2],
    pub(crate) filter: [Option<Rect>; 2],
    /// Crossfader assign A, THRU, B.
    pub(crate) assign: [Option<[Rect; 3]>; 2],
    /// Level meters A, B, master, cue.
    pub(crate) meters: [Option<Rect>; METERS],
    pub(crate) master: Option<Rect>,
    pub(crate) crossfader: Option<Rect>,
    /// The crossfader's own show/hide icon toggle.
    pub(crate) crossfader_toggle: Option<Rect>,
    /// Mixer CUE buttons for cue bus routing.
    pub(crate) mixer_cue: [Option<Rect>; 2],
    /// Cue mix rotary.
    pub(crate) cue_mix: Option<Rect>,
    /// Cue volume rotary.
    pub(crate) cue_volume: Option<Rect>,
    /// Deck A overview first, deck B second.
    pub(crate) overviews: Option<[Rect; 2]>,
    /// Layout B: the x position of the needle shared by both overviews.
    pub(crate) overview_needle: Option<f32>,
    /// Centered artwork/placeholder rect of each deck half.
    pub(crate) artwork: [Option<Rect>; 2],
}

/// Measured callback statistics, only for an active device with callbacks.
pub(crate) fn audio_metrics(
    output: &oxidj_audio::OutputKind,
    stats: oxidj_audio::StatsSnapshot,
) -> Option<String> {
    if !matches!(output, oxidj_audio::OutputKind::Device { .. }) || stats.callbacks == 0 {
        return None;
    }
    let latency = if stats.latency_ns == 0 {
        "latency unavailable".to_owned()
    } else {
        format!("latency {:.1} ms", stats.latency_ns as f64 / 1_000_000.0)
    };
    Some(format!(
        "{latency} · peak DSP {:.1}%",
        f64::from(stats.max_load_permille) / 10.0
    ))
}

/// The whole deck area's state.
pub(crate) struct DeckArea {
    pub(crate) decks: [Deck; 2],
    /// Deck the keyboard (Space, 1–8, Tab) acts on.
    pub(crate) active: usize,
    /// A Tab press taken by [`LibraryApp::deck_input_hook`].
    pending_tab: bool,
    pub(crate) layout: DeckLayout,
    /// Height of the deck panel's content band in the last frame.
    pub(crate) band_h: f32,
    pub(crate) engine: Engine,
    /// The fake sink: blocks rendered by hand (tests); `None` once a real
    /// output is attached.
    manual: Option<Renderer>,
    /// Tempo fader range ±% (Settings → Decks), set by the app every frame.
    pub(crate) range: f32,
    /// Crossfader 0 (A) .. 0.5 (centre) .. 1 (B).
    pub(crate) crossfader: f32,
    /// Master volume 0..1.
    pub(crate) master: f32,
    /// Crossfader shown (Settings), set by the app every frame.
    pub(crate) crossfader_on: bool,
    /// Crossfader curve (Settings), set by the app every frame.
    pub(crate) curve: Curve,
    /// Cue mix: 0.0 = only deck A in cue, 1.0 = only deck B in cue, 0.5 = both equal.
    pub(crate) cue_mix: f32,
    /// Cue volume: 0.0..1.0, controls the cue bus output level.
    pub(crate) cue_volume: f32,
    /// Last mixer state the engine accepted (`Some(None)` = bypass).
    sent_mixer: Option<Option<MixerParams>>,
    sent_limiter: Option<bool>,
    /// Meters A, B, master, cue as drawn.
    pub(crate) meters: [MeterLevel; METERS],
}

impl Default for DeckArea {
    /// A manual engine (nothing plays until [`DeckArea::render`]);
    /// `main` attaches the device output with [`DeckArea::attach`].
    fn default() -> Self {
        let (engine, renderer) = Engine::manual(48_000);
        let mut decks: [Deck; 2] = Default::default();
        decks[0].channel.assign = Assign::A;
        decks[1].channel.assign = Assign::B;
        Self {
            decks,
            active: 0,
            pending_tab: false,
            layout: DeckLayout::default(),
            band_h: BAND_H,
            engine,
            manual: Some(renderer),
            range: tempo_range(TempoRange::default()),
            crossfader: 0.5,
            master: 1.0,
            crossfader_on: true,
            curve: Curve::default(),
            cue_mix: 0.5,
            cue_volume: 1.0,
            sent_mixer: None,
            sent_limiter: None,
            meters: Default::default(),
        }
    }
}

impl DeckArea {
    /// Use `engine` (the device output, or the silent fallback).
    pub(crate) fn attach(&mut self, engine: Engine) {
        self.engine = engine;
        self.manual = None;
        self.sent_mixer = None;
        self.sent_limiter = None;
        for deck in &mut self.decks {
            (deck.sent_gain, deck.sent_speed, deck.sent_keylock) = (None, None, None);
        }
    }

    /// Render `frames` on the fake sink (tests; no-op with a real output).
    #[cfg(test)]
    pub(crate) fn render(&mut self, frames: usize) -> Vec<f32> {
        self.render_channels(frames, 2)
    }

    #[cfg(test)]
    pub(crate) fn render_channels(&mut self, frames: usize, channels: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * channels];
        if let Some(renderer) = &mut self.manual {
            renderer.render(&mut out, channels);
        }
        out
    }

    /// Start of a frame: engine housekeeping, finished decodes go to the
    /// engine, and every deck mirror takes the callback's latest state (a
    /// deck with unapplied commands keeps its optimistic position).
    pub(crate) fn pump(&mut self) {
        self.engine.poll();
        for (shown, reading) in self.meters.iter_mut().zip(self.engine.meters()) {
            shown.update(reading);
        }
        self.send_unloads();
        for (d, deck) in self.decks.iter_mut().enumerate() {
            if deck.unload {
                continue; // ring full: retry next frame, keep Unload before Load
            }
            let Some(id) = deck.track.as_ref().map(|t| t.id) else {
                continue;
            };
            if let DeckAudio::Loading(loading) = &deck.audio {
                match loading.poll() {
                    None => {}
                    Some(Err(reason)) => deck.audio = DeckAudio::Failed(reason),
                    Some(Ok(pcm)) => {
                        let rate = pcm.sample_rate();
                        if self.engine.send(Command::Load {
                            deck: d,
                            id,
                            track: Arc::new(pcm),
                        }) {
                            deck.audio = DeckAudio::Ready { rate };
                        } else {
                            deck.audio = DeckAudio::Failed("audio engine busy".into());
                        }
                    }
                }
            }
            let DeckAudio::Ready { rate } = deck.audio else {
                continue;
            };
            let snap = self.engine.deck(d);
            if snap.id != Some(id) || self.engine.pending(d) {
                continue;
            }
            let ms = |frame: f64| frame * 1000.0 / f64::from(rate);
            deck.position_ms = ms(snap.frame);
            deck.cue_ms = ms(snap.cue);
            deck.loop_in = snap.loop_in.map(ms);
            deck.loop_range = snap.loop_range.map(|(a, b)| (ms(a), ms(b)));
            deck.playing = snap.playing;
            deck.previewing = snap.previewing;
        }
    }

    /// SYNC pressed on deck `d`: on → off; off → match the other deck's
    /// tempo and phase, or refuse with a visible reason.
    pub(crate) fn press_sync(&mut self, d: usize) {
        if self.decks[d].sync {
            self.decks[d].sync_off(self.range);
            return;
        }
        match sync_plan(&self.decks, d, self.range) {
            Ok(plan) => {
                let deck = &mut self.decks[d];
                deck.sync = true;
                deck.sync_speed = Some(plan.speed);
                deck.sync_note = None;
                deck.queue(Op::Sync(plan));
            }
            Err(reason) => {
                self.decks[d].sync_off(self.range);
                self.decks[d].sync_note = Some(reason);
            }
        }
    }

    /// Capture-only SYNC: retry a full queue, and do not mutate the UI until
    /// the real engine accepted the production grid plan. Both seeks must
    /// already be acknowledged by the caller.
    pub(crate) fn try_capture_sync(&mut self, d: usize) -> Result<bool, String> {
        let plan = sync_plan(&self.decks, d, self.range)?;
        let rate = |n: usize| match self.decks[n].audio {
            DeckAudio::Ready { rate } => f64::from(rate),
            _ => 0.0,
        };
        let to = |ms: f64, n: usize| ms * rate(n) / 1000.0;
        if !self.engine.send(Command::Sync {
            deck: d,
            master: plan.master,
            speed: plan.speed,
            beat: to(plan.fit.beat_ms, d),
            anchor: to(plan.fit.anchor_ms, d),
            master_beat: to(plan.master_fit.beat_ms, plan.master),
            master_anchor: to(plan.master_fit.anchor_ms, plan.master),
        }) {
            return Ok(false);
        }
        self.decks[d].sync = true;
        self.decks[d].sync_speed = Some(plan.speed);
        self.decks[d].sync_note = None;
        Ok(true)
    }

    /// Drop the old callback and its queue instead of issuing ambiguous
    /// toggles against possibly stale snapshots. No device may be opened.
    pub(crate) fn abort_capture(&mut self, reason: &str) {
        self.attach(Engine::silent("capture session failed"));
        for deck in &mut self.decks {
            deck.audio = DeckAudio::Failed(reason.into());
            deck.playing = false;
            deck.previewing = false;
            deck.outbox.clear();
            deck.sync_off(self.range);
        }
    }

    /// While SYNC is on, the follower's speed tracks the master's tempo
    /// (phase is aligned only on press); a master that can no longer be
    /// followed turns SYNC off with the reason.
    fn follow_sync(&mut self) {
        for d in 0..2 {
            if !self.decks[d].sync {
                continue;
            }
            match sync_plan(&self.decks, d, self.range) {
                Ok(plan) => self.decks[d].sync_speed = Some(plan.speed),
                Err(reason) => {
                    self.decks[d].sync_off(self.range);
                    self.decks[d].sync_note = Some(reason);
                }
            }
        }
    }

    /// Re-send phase after an edit, for a follower or its edited master.
    /// All queueing stays on the UI thread; the callback is unchanged.
    pub(crate) fn realign_sync(&mut self) {
        for d in 0..2 {
            if self.decks[d].sync {
                match sync_plan(&self.decks, d, self.range) {
                    Ok(plan) => {
                        self.decks[d].sync_speed = Some(plan.speed);
                        self.decks[d].queue(Op::Sync(plan));
                    }
                    Err(reason) => {
                        self.decks[d].sync_off(self.range);
                        self.decks[d].sync_note = Some(reason);
                    }
                }
            }
        }
    }

    /// What the mixer knobs ask of the engine.
    pub(crate) fn mixer_params(&self) -> MixerParams {
        MixerParams {
            channels: [0, 1].map(|d| {
                let deck = &self.decks[d];
                let c = deck.channel;
                ChannelParams {
                    trim: oxidj_audio::trim_gain(c.trim_db),
                    eq: c.eq_db.map(oxidj_audio::eq_gain),
                    filter: c.filter,
                    fader: deck.volume.0,
                    assign: c.assign,
                    cue: c.cue,
                }
            }),
            crossfader: self.crossfader_on.then_some(self.crossfader),
            curve: self.curve,
            master: self.master,
            cue_mix: self.cue_mix,
            cue_volume: self.cue_volume,
        }
    }

    /// Any meter still moving (repaint while the mixer is shown).
    pub(crate) fn meters_active(&self) -> bool {
        self.meters.iter().any(MeterLevel::active)
    }

    /// End of a frame: send every queued control, the mixer (D4: its
    /// knobs while `mixer` is shown, else `None` = exact unity bypass),
    /// tempo and key lock changes. Deck gain stays at unity: the channel
    /// fader lives in the mixer.
    pub(crate) fn flush(&mut self, mixer: bool) {
        self.follow_sync();
        self.send_unloads();
        let params = mixer.then(|| self.mixer_params());
        if self.sent_mixer != Some(params) && self.engine.send(Command::Mixer(params)) {
            self.sent_mixer = Some(params);
        }
        let rates = [0, 1].map(|d| match self.decks[d].audio {
            DeckAudio::Ready { rate } => f64::from(rate),
            _ => 0.0,
        });
        for (d, deck) in self.decks.iter_mut().enumerate() {
            let gain = 1.0;
            if deck.sent_gain != Some(gain) && self.engine.send(Command::Gain { deck: d, gain }) {
                deck.sent_gain = Some(gain);
            }
            let speed = deck.speed();
            if deck.sent_speed != Some(speed) && self.engine.send(Command::Speed { deck: d, speed })
            {
                deck.sent_speed = Some(speed);
            }
            if deck.sent_keylock != Some(deck.keylock)
                && self.engine.send(Command::KeyLock {
                    deck: d,
                    on: deck.keylock,
                })
            {
                deck.sent_keylock = Some(deck.keylock);
            }
            let DeckAudio::Ready { rate } = deck.audio else {
                deck.outbox.clear();
                continue;
            };
            let frame = |ms: f64| ms * f64::from(rate) / 1000.0;
            for op in deck.outbox.drain(..) {
                let command = match op {
                    Op::Sync(plan) => {
                        let to = |ms: f64, rate: f64| ms * rate / 1000.0;
                        let master_rate = rates[plan.master];
                        if master_rate <= 0.0 {
                            continue;
                        }
                        Command::Sync {
                            deck: d,
                            master: plan.master,
                            speed: plan.speed,
                            beat: to(plan.fit.beat_ms, f64::from(rate)),
                            anchor: to(plan.fit.anchor_ms, f64::from(rate)),
                            master_beat: to(plan.master_fit.beat_ms, master_rate),
                            master_anchor: to(plan.master_fit.anchor_ms, master_rate),
                        }
                    }
                    Op::TogglePlay => Command::TogglePlay { deck: d },
                    Op::CueDown => Command::CueDown { deck: d },
                    Op::CueUp => Command::CueUp { deck: d },
                    Op::Seek(ms) => Command::Seek {
                        deck: d,
                        frame: frame(ms),
                    },
                    Op::LoopIn => Command::LoopIn { deck: d },
                    Op::RecallLoop(start, end) => Command::RecallLoop {
                        deck: d,
                        start: frame(start),
                        end: frame(end),
                    },
                    Op::LoopOut => Command::LoopOut { deck: d },
                    Op::LeaveLoop => Command::LeaveLoop { deck: d },
                    Op::LoopScale(f) => Command::LoopScale { deck: d, factor: f },
                };
                self.engine.send(command);
            }
        }
    }

    /// Stop and empty the engine deck of every deck that was just replaced.
    fn send_unloads(&mut self) {
        for (d, deck) in self.decks.iter_mut().enumerate() {
            if deck.unload && self.engine.send(Command::Unload { deck: d }) {
                deck.unload = false;
            }
        }
    }

    /// Send changes once; retry on a full command queue.
    pub(crate) fn set_limiter(&mut self, on: bool) {
        if self.sent_limiter != Some(on) && self.engine.send(Command::Limiter(on)) {
            self.sent_limiter = Some(on);
        }
    }

    /// Status-bar text: where audio goes, or that it is silent (the tooltip
    /// says why).
    pub(crate) fn status(&self) -> (String, bool) {
        match self.engine.error() {
            Some(_) => ("No audio output · decks run silently".to_owned(), false),
            None => (format!("AUDIO · {}", self.engine.output()), true),
        }
    }

    pub(crate) fn any_playing(&self) -> bool {
        self.decks.iter().any(|d| d.playing)
    }

    /// Any deck still decoding (repaint for progress).
    pub(crate) fn any_loading(&self) -> bool {
        self.decks
            .iter()
            .any(|d| matches!(d.audio, DeckAudio::Loading(_)))
    }

    /// Collect finished artwork jobs; textures are built on the UI thread.
    pub(crate) fn pump_artwork(&mut self, ctx: &egui::Context) {
        for (d, deck) in self.decks.iter_mut().enumerate() {
            deck.art.poll(ctx, d);
            if deck.art.is_loading() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }
    /// Track id loaded on each deck.
    pub(crate) fn loaded(&self) -> [Option<u64>; 2] {
        [0, 1].map(|d| self.decks[d].track.as_ref().map(|t| t.id))
    }

    /// Real-time window length (ms) of the merged view at `zoom_bars`:
    /// bars of the active deck's grid at its playhead (else the other
    /// deck's), or 2 s per bar without a grid.
    pub(crate) fn window_ms(&self, zoom_bars: usize) -> f64 {
        let order = [self.active, 1 - self.active];
        let bar = order.iter().find_map(|&d| {
            let deck = &self.decks[d];
            let grid = deck.track.as_ref()?.beat_grid()?;
            Some(beat_len_at(grid, deck.position_ms)? * 4.0 / deck.speed())
        });
        bar.unwrap_or(NO_GRID_BAR_MS) * zoom_bars.max(1) as f64
    }
}

/// Beat length (ms) of `grid` around `t`.
pub(crate) fn beat_len_at(grid: &BeatGrid, t: f64) -> Option<f64> {
    let beats = grid.beats_in((f64::NEG_INFINITY, f64::INFINITY));
    let i = beats
        .partition_point(|b| b.0 <= t)
        .clamp(1, beats.len().saturating_sub(1).max(1));
    let len = beats.get(i)?.0 - beats.get(i - 1)?.0;
    (len > 0.0).then_some(len)
}

/// `(beat length, fraction 0..1 since the last beat)` at `t`.
pub(crate) fn phase_at(grid: &BeatGrid, t: f64) -> Option<(f64, f64)> {
    let beats = grid.beats_in((f64::NEG_INFINITY, f64::INFINITY));
    let len = beat_len_at(grid, t)?;
    let i = beats.partition_point(|b| b.0 <= t);
    let last = if i == 0 {
        beats[0].0 - len
    } else {
        beats[i - 1].0
    };
    Some((len, ((t - last) / len).rem_euclid(1.0)))
}

/// Seam readout text: phase offset (ms, wrapped to ±½ beat of deck A) and
/// tempo-adjusted BPM delta; `None` unless both decks have a beat grid.
pub(crate) fn seam_readout(decks: &[Deck; 2]) -> Option<String> {
    let mut phase = [(0.0, 0.0); 2];
    let mut bpm = [0.0; 2];
    for (d, deck) in decks.iter().enumerate() {
        let track = deck.track.as_ref()?;
        phase[d] = match track.constant_fit() {
            Some(fit) => (fit.beat_ms, fit.phase(deck.position_ms)),
            _ => phase_at(track.beat_grid()?, deck.position_ms)?,
        };
        bpm[d] = 60_000.0 / phase[d].0 * deck.speed();
    }
    let real_beat = phase[0].0 / decks[0].speed();
    let offset = ((phase[0].1 - phase[1].1 + 0.5).rem_euclid(1.0) - 0.5) * real_beat;
    Some(format!("Δ {offset:+.0} ms · {:+.2} BPM", bpm[0] - bpm[1]))
}

pub(crate) fn format_clock(ms: f64) -> String {
    let s = (ms.max(0.0) / 1000.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

// --------------------------------------------------------------- geometry

/// How one pixel column summarises the stored peaks it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Envelope {
    /// Loudest peak per band (zoomed detail: every transient shows).
    Peak,
    /// Mean peak per band over finer stored columns (overview: a
    /// time-compressed envelope where breaks, drops and phrases stand out
    /// instead of one flat full-height bar).
    Mean,
}

/// Stored columns per pixel the [`Envelope::Mean`] overview averages.
const MEAN_COLUMNS_PER_PX: usize = 8;
/// Overview auto-gain ceiling (a silent track is not blown up to noise).
const MAX_OVERVIEW_GAIN: f32 = 20.0;

/// Per-pixel band extents of `peaks` over a track-time `window`.
struct Columns<'a> {
    bands: [&'a [oxidj_application::WaveformPeak]; 3],
    /// Samples per stored column at the chosen level.
    col: f64,
    total: f64,
    /// First visible sample and samples per pixel.
    start: f64,
    step: f64,
    envelope: Envelope,
}

impl<'a> Columns<'a> {
    fn new(peaks: &'a WaveformPeaks, (t0, t1): (f64, f64), px: usize, envelope: Envelope) -> Self {
        let rate = f64::from(peaks.sample_rate().max(1));
        let span = (t1 - t0) * rate / 1000.0;
        let want = match envelope {
            Envelope::Peak => px,
            Envelope::Mean => px * MEAN_COLUMNS_PER_PX,
        };
        let level = pick_level(peaks, span.max(1.0) as u64, want);
        Self {
            bands: WaveformBand::ALL.map(|b| peaks.band(level, b).unwrap_or(&[])),
            col: f64::from(peaks.samples_per_peak()) * (1u64 << level) as f64,
            total: peaks.sample_count() as f64,
            start: t0 * rate / 1000.0,
            step: span / px.max(1) as f64,
            envelope,
        }
    }

    /// `[low, mid, high]` extents (ungained, `0..=1`) of the pixel column
    /// centred on point `i`; `None` outside the track.
    fn at(&self, i: usize) -> Option<[f32; 3]> {
        let len = self.bands[0].len();
        let centre = self.start + self.step * i as f64;
        let (s0, s1) = (centre - self.step / 2.0, centre + self.step / 2.0);
        if s1 <= 0.0 || s0 >= self.total || len == 0 {
            return None;
        }
        let c0 = ((s0.max(0.0) / self.col) as usize).min(len - 1);
        let c1 = ((s1 / self.col).ceil() as usize).clamp(c0 + 1, len);
        Some(core::array::from_fn(|b| {
            let it = self.bands[b][c0..c1].iter().map(|p| amplitude_ext(*p));
            match self.envelope {
                Envelope::Peak => it.fold(0.0, f32::max),
                Envelope::Mean => it.sum::<f32>() / (c1 - c0) as f32,
            }
        }))
    }
}

/// Per-track overview auto-gain: the loudest [`Envelope::Mean`] column of
/// the whole track reaches [`GAIN_TARGET`] of the half, so quiet and loud
/// masters both use the height (display only; `auto` off = unity).
pub fn overview_gain(peaks: &WaveformPeaks, window: (f64, f64), width: f32, auto: bool) -> f32 {
    if !auto || width.is_nan() || width < 1.0 || window.1 <= window.0 {
        return 1.0;
    }
    let px = width.floor() as usize;
    let columns = Columns::new(peaks, window, px, Envelope::Mean);
    let loudest = (0..=px)
        .filter_map(|i| columns.at(i))
        .flatten()
        .fold(0.0, f32::max);
    if loudest > f32::EPSILON {
        (GAIN_TARGET / loudest).clamp(1.0, MAX_OVERVIEW_GAIN)
    } else {
        1.0
    }
}

/// Nested `[low, mid, high]` layer extents of one column (`raw` band
/// extents times `gain`): the outer edge is the true loudest band
/// (`max`, clamped to 1) and each band's ring is as thick as its share of
/// the column's ([`SHARE_WEIGHTS`]-weighted) band sum, so low ⊇ mid ⊇
/// high always nest and each colour covers an area proportional to its
/// energy. (Ranking bands by their own
/// extent, as in the details panel, made the smallest band the largest
/// visible area: real masters read as one pale core.)
pub fn stack(raw: [f32; 3], gain: f32) -> [f32; 3] {
    let e = raw.map(|v| (v * gain).max(0.0));
    let total = e.iter().copied().fold(0.0, f32::max).min(1.0);
    let w: [f32; 3] = core::array::from_fn(|b| e[b] * SHARE_WEIGHTS[b]);
    let sum = w[0] + w[1] + w[2];
    if sum <= f32::EPSILON {
        return [0.0; 3];
    }
    [total, total * (w[1] + w[2]) / sum, total * w[2] / sum]
}

/// Display weights of the `[low, mid, high]` ring shares (not the outer
/// edge). Mid-band peaks (200 Hz–2.5 kHz) dominate real masters; checked
/// on real library tracks, an unweighted low ring was a hairline, so the
/// low share is lifted and the high core trimmed a little.
pub const SHARE_WEIGHTS: [f32; 3] = [1.5, 1.0, 0.85];

/// Fill `layers` (cleared first) with deck `colours` waveform strips that
/// grow from the seam: `up` = from `rect.bottom()` upwards (deck A), else
/// from `rect.top()` downwards (deck B). Points sit on pixel boundaries
/// over the track-time `window`; columns outside the track are skipped
/// (the strip breaks there). Every vertex is clamped into `rect`, so the
/// painted bounds never leave it.
///
/// W12: three opaque nested band layers in fixed order — `layers[0]` low
/// (outermost), `[1]` mid, `[2]` high (core) — see [`stack`].
#[allow(clippy::too_many_arguments)]
pub fn build_half(
    peaks: &WaveformPeaks,
    window: (f64, f64),
    gain: f32,
    rect: Rect,
    up: bool,
    colours: DeckColours,
    fringe: f32,
    envelope: Envelope,
    layers: &mut [Mesh; 3],
) {
    for mesh in layers.iter_mut() {
        mesh.vertices.clear();
        mesh.indices.clear();
    }
    let (t0, t1) = window;
    if !(rect.is_finite() && rect.width() >= 1.0 && rect.height() >= 2.0 && t1 > t0) {
        return;
    }
    let px = rect.width().floor() as usize;
    let columns = Columns::new(peaks, window, px, envelope);
    let base = if up { rect.bottom() } else { rect.top() };
    let dir = if up { -1.0 } else { 1.0 };
    let reach = (rect.height() - fringe - 0.5).max(1.0);
    let colors = [colours.low, colours.mid, colours.high];
    let mut connected = false;
    for i in 0..=px {
        let x = rect.left() + rect.width() * i as f32 / px as f32;
        let Some(raw) = columns.at(i) else {
            connected = false;
            continue;
        };
        for (layer, (mesh, ext)) in layers.iter_mut().zip(stack(raw, gain)).enumerate() {
            let height = (ext * reach).max(if layer == 0 { 1.0 } else { 0.0 });
            let edge = base + dir * height;
            let outside = (edge + dir * fringe).clamp(rect.top(), rect.bottom());
            push(mesh, x, outside, edge, base, colors[layer], connected);
        }
        connected = true;
    }
}

/// Append one strip point `[fringe, edge, base]`; joins the previous point
/// when `connect`.
fn push(mesh: &mut Mesh, x: f32, fringe: f32, edge: f32, base: f32, color: Color32, connect: bool) {
    let v = |y: f32, color| egui::epaint::Vertex {
        pos: Pos2::new(x, y),
        uv: egui::epaint::WHITE_UV,
        color,
    };
    let n = mesh.vertices.len() as u32;
    mesh.vertices.extend_from_slice(&[
        v(fringe, Color32::TRANSPARENT),
        v(edge, color),
        v(base, color),
    ]);
    if connect && n >= 3 {
        let a = n - 3;
        for k in 0..2 {
            mesh.indices
                .extend_from_slice(&[a + k, a + k + 1, n + k, a + k + 1, n + k + 1, n + k]);
        }
    }
}

/// x of track time `t` in `rect` showing `window`.
fn x_at(t: f64, (t0, t1): (f64, f64), rect: Rect) -> f32 {
    rect.left() + ((t - t0) / (t1 - t0)) as f32 * rect.width()
}

#[derive(Clone, Default)]
struct Buffers(Arc<Mutex<[Arc<Mesh>; 4]>>);

/// Paint deck `colours` waveform (3 layers) and the grid `lines` mesh with
/// reused buffers keyed by `id`.
fn paint_meshes(
    ui: &Ui,
    painter: &egui::Painter,
    id: egui::Id,
    fill: impl FnOnce(&mut [Mesh; 3], &mut Mesh),
) {
    let buffers = ui.data_mut(|d| d.get_temp_mut_or_default::<Buffers>(id).clone());
    let mut slots = buffers.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut owned: [Mesh; 4] = slots
        .each_mut()
        .map(|s| Arc::get_mut(s).map(std::mem::take).unwrap_or_default());
    let [a, b, c, lines] = &mut owned;
    let mut layers = [std::mem::take(a), std::mem::take(b), std::mem::take(c)];
    fill(&mut layers, lines);
    let [la, lb, lc] = layers;
    owned = [la, lb, lc, std::mem::take(lines)];
    for (slot, mesh) in slots.iter_mut().zip(owned) {
        match Arc::get_mut(slot) {
            Some(dst) => *dst = mesh,
            None => *slot = Arc::new(mesh),
        }
    }
    // Waveform layers first, then the grid lines over them.
    for slot in slots.iter() {
        if !slot.is_empty() {
            painter.add(Shape::Mesh(Arc::clone(slot)));
        }
    }
}

/// Time grid (mm:ss) for a half or overview without a beat grid: minor
/// lines every `step` ms, labelled majors every 4 steps (inside the track).
fn time_grid(
    painter: &egui::Painter,
    rect: Rect,
    window: (f64, f64),
    duration: f64,
    colours: DeckColours,
    label: Color32,
    step: f64,
    labels_at_top: bool,
) {
    let (t0, t1) = window;
    if !(t1 > t0 && step > 0.0) {
        return;
    }
    let first = (t0.max(0.0) / step).ceil() as i64;
    let last = (t1.min(duration) / step).floor() as i64;
    for k in first..=last {
        let t = k as f64 * step;
        let x = x_at(t, window, rect);
        let major = k % 4 == 0;
        let w = if major { 1.5 } else { 1.0 };
        let x0 = (x - w / 2.0).clamp(rect.left(), rect.right() - w);
        let color = if major {
            alpha(colours.outer, 150)
        } else {
            colours.beat
        };
        painter.rect_filled(
            Rect::from_min_max(pos2(x0, rect.top()), pos2(x0 + w, rect.bottom())),
            0.0,
            color,
        );
        if major {
            let galley = painter.layout_no_wrap(format_clock(t), crate::theme::small_mono(), label);
            let y = if labels_at_top {
                rect.top() + 2.0
            } else {
                rect.bottom() - 2.0 - galley.size().y
            };
            let pos = pos2(x0 + w + 2.0, y);
            if Rect::from_min_size(pos, galley.size()).max.x <= rect.right() && y >= rect.top() {
                painter.galley(pos, galley, label);
            }
        }
    }
}

/// Bars per phrase tick on the overview.
pub const PHRASE_BARS: usize = 16;
/// Hot-cue flag size on the overview (>= 6 px tall, numbered).
pub const OVERVIEW_FLAG: f32 = 12.0;
/// Pointer distance (px) at which an overview cue names itself on hover.
const CUE_HOVER_PX: f32 = 6.0;

/// One 1 px full-height phrase tick every [`PHRASE_BARS`] bars (bar 1, 17,
/// 33, …) of `grid` in `window`, clamped into `rect`, appended to `mesh`.
pub fn phrase_lines(
    grid: &BeatGrid,
    window: (f64, f64),
    rect: Rect,
    colour: Color32,
    mesh: &mut Mesh,
) {
    for &(t, bar) in grid.beats_in(window) {
        if bar.is_some_and(|n| (n - 1) % PHRASE_BARS == 0) {
            let x0 = (x_at(t, window, rect) - 0.5).clamp(rect.left(), rect.right() - 1.0);
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x0, rect.top()), pos2(x0 + 1.0, rect.bottom())),
                colour,
            );
        }
    }
}

/// Name of the cue, loop or hot cue nearest to `x` (within
/// [`CUE_HOVER_PX`]) on a `rect` showing `window`, for the hover tooltip.
pub(crate) fn cue_label_at(deck: &Deck, window: (f64, f64), rect: Rect, x: f32) -> Option<String> {
    let track = deck.track.as_ref()?;
    let mut best: Option<(f32, String)> = None;
    let mut consider = |ms: f64, label: String| {
        let dx = (x_at(ms, window, rect) - x).abs();
        if dx <= CUE_HOVER_PX && best.as_ref().is_none_or(|(b, _)| dx < *b) {
            best = Some((dx, label));
        }
    };
    for (i, pad) in deck.pads.iter().enumerate() {
        if let Some(cue) = pad {
            let ms = f64::from(cue.start_ms);
            let suffix = deck_pad_name(deck, i + 1)
                .map(|name| format!(" · {name}"))
                .unwrap_or_default();
            if let Some(end) = cue.end_ms {
                let length = f64::from(end - cue.start_ms) / 1000.0;
                consider(
                    ms,
                    format!(
                        "Loop {} · {length:.3} s · {}{suffix}",
                        i + 1,
                        format_clock(ms)
                    ),
                );
                consider(
                    f64::from(end),
                    format!("Loop {} end · {length:.3} s{suffix}", i + 1),
                );
            } else {
                consider(
                    ms,
                    format!("Hot cue {} · {}{suffix}", i + 1, format_clock(ms)),
                );
            }
        }
    }
    for cue in track.cues.iter().filter(|c| c.hot_cue.is_none()) {
        let start = f64::from(cue.start_ms);
        match (cue.hot_cue, cue.end_ms) {
            (_, Some(end)) => {
                let range = format!("{}–{}", format_clock(start), format_clock(f64::from(end)));
                let name = cue
                    .hot_cue
                    .map_or("Loop".to_owned(), |n| format!("Loop (hot cue {n})"));
                consider(start, format!("{name} · {range}"));
                consider(f64::from(end), format!("{name} end · {range}"));
            }
            (None, None) => consider(start, format!("Memory cue · {}", format_clock(start))),
            (Some(_), None) => {}
        }
    }
    if let Some((a, b)) = deck.loop_range {
        let range = format!("{}–{}", format_clock(a), format_clock(b));
        consider(a, format!("Loop IN · {range}"));
        consider(b, format!("Loop OUT · {range}"));
    }
    best.map(|(_, label)| label)
}

/// Imported loops (and the active manual loop) as shaded regions, hot cues
/// as numbered coloured markers with a flag at the `outer` edge, memory
/// cues as small triangles there. Everything is clamped into `rect`.
#[allow(clippy::too_many_arguments)]
fn paint_cues(
    painter: &egui::Painter,
    rect: Rect,
    window: (f64, f64),
    deck: &Deck,
    top_edge: bool,
    flag: f32,
    allow_truncated_names: bool,
    memory: Color32,
    label: Color32,
) {
    let Some(track) = &deck.track else { return };
    let span = |a: f64, b: f64| {
        let (x0, x1) = (x_at(a, window, rect), x_at(b, window, rect));
        Rect::from_x_y_ranges(x0.max(rect.left())..=x1.min(rect.right()), rect.y_range())
    };
    // W12: a loop is a light fill plus an opaque bracket (edge bar + end
    // ticks >= 6 px) so it stays findable on the 34 px overview.
    let bracket = |a: f64, b: f64, colour: Color32, fill: u8| {
        let r = span(a, b);
        if r.width() <= 0.0 {
            return;
        }
        painter.rect_filled(r, 0.0, alpha(colour, fill));
        let tick = (flag * 0.6).max(6.0).min(r.height());
        let (y0, y1) = if top_edge {
            (r.top(), r.top() + tick)
        } else {
            (r.bottom() - tick, r.bottom())
        };
        let bar = if top_edge {
            r.top()..=r.top() + 2.0
        } else {
            r.bottom() - 2.0..=r.bottom()
        };
        painter.rect_filled(Rect::from_x_y_ranges(r.x_range(), bar), 0.0, colour);
        for x in [r.left(), r.right() - 2.0] {
            let x = x.clamp(rect.left(), rect.right() - 2.0);
            painter.rect_filled(
                Rect::from_min_max(pos2(x, y0), pos2(x + 2.0, y1)),
                0.0,
                colour,
            );
        }
    };
    for cue in track
        .cues
        .iter()
        .filter(|c| c.end_ms.is_some() && c.hot_cue.is_none())
    {
        let colour = cue
            .hot_cue
            .map_or(memory, |n| pad_colour(n as usize, Some(cue)));
        bracket(
            f64::from(cue.start_ms),
            f64::from(cue.end_ms.unwrap_or(cue.start_ms)),
            colour,
            46,
        );
    }
    for (index, cue) in deck.pads.iter().enumerate() {
        if let Some(cue) = cue
            && let Some(end) = cue.end_ms
        {
            bracket(
                f64::from(cue.start_ms),
                f64::from(end),
                deck_pad_colour(deck, index + 1),
                46,
            );
        }
    }
    if let Some((a, b)) = deck.loop_range {
        let colour = deck
            .loop_pad
            .filter(|&slot| {
                track.hot_cue(slot + 1).is_none()
                    && deck.pads[slot].as_ref().is_some_and(|cue| {
                        f64::from(cue.start_ms) == a && cue.end_ms.map(f64::from) == Some(b)
                    })
            })
            .map_or(label, |slot| deck_pad_colour(deck, slot + 1));
        bracket(a, b, colour, 40);
    }
    let edge_y = if top_edge { rect.top() } else { rect.bottom() };
    let dir = if top_edge { 1.0 } else { -1.0 };
    for cue in track.cues.iter().filter(|c| c.hot_cue.is_none()) {
        let x = x_at(f64::from(cue.start_ms), window, rect);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let s = (flag * 0.5).min(5.0);
        let x = x.clamp(rect.left() + s, rect.right() - s);
        painter.add(Shape::convex_polygon(
            vec![
                pos2(x - s, edge_y),
                pos2(x + s, edge_y),
                pos2(x, edge_y + dir * s * 1.4),
            ],
            memory,
            Stroke::NONE,
        ));
    }
    for (index, pad) in deck.pads.iter().enumerate() {
        let Some(cue) = pad else { continue };
        let x = x_at(f64::from(cue.start_ms), window, rect);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let n = index + 1;
        let colour = deck_pad_colour(deck, n);
        let x0 = (x - 1.0).clamp(rect.left(), rect.right() - 2.0);
        painter.rect_filled(
            Rect::from_min_max(pos2(x0, rect.top()), pos2(x0 + 2.0, rect.bottom())),
            0.0,
            colour,
        );
        let size = vec2(flag, flag.min(rect.height()));
        let fx = x0.min(rect.right() - size.x).max(rect.left());
        let fy = if top_edge {
            rect.top()
        } else {
            rect.bottom() - size.y
        };
        let f = Rect::from_min_size(pos2(fx, fy), size);
        painter.rect_filled(f, 2.0, colour);
        let dark = rgb(0x10, 0x10, 0x18);
        let text = if track.hot_cue(n).is_none() {
            crate::theme::ink_on(colour)
        } else if contrast(colour, dark) >= contrast(colour, Color32::WHITE) {
            dark
        } else {
            Color32::WHITE
        };
        let galley = painter.layout_no_wrap(
            n.to_string(),
            FontId::proportional((size.y - 2.0).clamp(6.0, 11.0)),
            text,
        );
        let gp = f.center() - galley.size() / 2.0;
        if f.contains_rect(Rect::from_min_size(gp, galley.size())) {
            painter.galley(gp, galley, text);
        }
        if let Some(name) = deck_pad_name(deck, n) {
            let left = f.right() + 2.0;
            // Stop before the next pad marker, never paint over its flag.
            let right = deck
                .pads
                .iter()
                .flatten()
                .map(|c| x_at(f64::from(c.start_ms), window, rect))
                .filter(|next| *next > left)
                .fold(rect.right(), f32::min);
            let width = (right - left - 2.0).min(130.0);
            if width >= 12.0 {
                let g = cue_text(
                    painter,
                    name.to_owned(),
                    width - 4.0,
                    FontId::proportional(11.0),
                    text,
                );
                // Overview names must fit whole; detail truncation must retain
                // at least three characters, never an uninformative lone ellipsis.
                let minimum = painter.layout_no_wrap(
                    format!("{}…", name.chars().take(3).collect::<String>()),
                    FontId::proportional(11.0),
                    text,
                );
                if g.elided && (!allow_truncated_names || minimum.size().x > width - 4.0) {
                    continue;
                }
                let r = Rect::from_min_size(pos2(left, fy), vec2(g.size().x + 4.0, size.y));
                painter.rect_filled(r, 2.0, colour);
                painter.galley(r.center() - g.size() / 2.0, g, text);
            }
        }
    }
}

/// Deck letter chip (fill + letter) inside `rect`.
pub(crate) fn chip(painter: &egui::Painter, rect: Rect, letter: &str, colours: DeckColours) {
    painter.rect_filled(rect, crate::theme::RADIUS, colours.outer);
    let galley = painter.layout_no_wrap(
        letter.to_owned(),
        crate::theme::small_font(),
        colours.chip_text,
    );
    painter.galley(
        rect.center() - galley.size() / 2.0,
        galley,
        colours.chip_text,
    );
}

// ------------------------------------------------------------------ input

/// `key` went down in this frame; the repeats of a held key do not count.
pub(crate) fn first_press(input: &egui::InputState, key: egui::Key) -> bool {
    input.events.iter().any(|event| {
        matches!(event, egui::Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key)
    })
}

/// The deck asked for with A or B, as long as it is certain which track is
/// meant. One frame can hold several inputs, and the load runs after the table
/// has handled them: a load key that comes before a click or a table key, or
/// after more than one change of selection by key, loads nothing.
fn requested_deck(events: &[egui::Event]) -> Option<usize> {
    let (mut deck, mut picked, mut clicked) = (None, false, false);
    for event in events {
        if crate::table::is_click(event) {
            if picked || deck.is_some() {
                return None;
            }
            clicked = true;
        } else if crate::table::table_key(event).is_some() {
            if picked || clicked || deck.is_some() {
                return None;
            }
            picked = true;
        } else if let egui::Event::Key {
            key: key @ (egui::Key::A | egui::Key::B),
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } = event
            && modifiers.matches_logically(egui::Modifiers::NONE)
        {
            let wanted = usize::from(*key == egui::Key::B);
            if deck.is_some_and(|deck| deck != wanted) {
                return None;
            }
            deck = Some(wanted);
        }
    }
    deck
}

impl LibraryApp {
    /// eframe raw-input hook: with the decks shown and nothing focused, Tab
    /// switches the active deck instead of starting focus traversal
    /// (Shift+Tab still enters the controls; Esc leaves them).
    pub(crate) fn deck_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.capture_preset.is_some() {
            return;
        }
        if !self.show_decks
            || self.keyboard_owner(ctx).is_some()
            || ctx.memory(|m| m.focused()).is_some()
        {
            return;
        }
        let is_tab = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Tab, modifiers, .. } if modifiers.is_none());
        if raw
            .events
            .iter()
            .any(|e| is_tab(e) && matches!(e, egui::Event::Key { pressed: true, .. }))
        {
            self.decks.pending_tab = true;
        }
        raw.events.retain(|e| !is_tab(e));
    }

    /// Deck keys, only with the decks shown and no dialog or text field owning
    /// the keyboard. Section toggles (Ctrl+Shift+1–4, 5 = crossfader) also work
    /// while a button or slider is focused; the DJ keys only when no
    /// widget has keyboard focus, so focused controls keep Space/Enter.
    pub(crate) fn handle_deck_keys(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.decks.pending_tab) && self.show_decks {
            self.decks.active = 1 - self.decks.active;
        }
        // A cue preview always owes a release, even if focus/settings changes
        // while the key is held. Never leave preview audio stuck behind a guard.
        let cue_keys = if self.settings.simple_dj_keys {
            [egui::Key::Z, egui::Key::N]
        } else {
            [egui::Key::Q, egui::Key::P]
        };
        let owned = !self.show_decks || self.keyboard_owner(ctx).is_some();
        let guarded = owned || ctx.memory(|m| m.focused()).is_some();
        for (d, key) in cue_keys.into_iter().enumerate() {
            if self.decks.decks[d].cue_held
                && (guarded || ctx.input(|i| !i.key_down(key) || !i.focused))
            {
                self.decks.decks[d].cue_held = false;
                self.decks.decks[d].cue_up();
            }
        }
        if owned {
            return;
        }
        let chord = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        let digits = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
        ];
        ctx.input_mut(|i| {
            for (s, key) in digits.iter().take(4).enumerate() {
                if i.consume_key(chord, *key) {
                    let slot = self.settings.sections.get_mut(s);
                    *slot = !*slot;
                }
            }
            if i.consume_key(chord, egui::Key::Num5) {
                self.settings.crossfader = !self.settings.crossfader;
            }
        });
        if guarded {
            return;
        }
        let none = egui::Modifiers::NONE;
        self.load_request = ctx.input_mut(|i| {
            let active = self.decks.active;
            if i.consume_key(none, egui::Key::Space) {
                self.decks.decks[active].toggle_play();
            }
            // CUE keys: press = CUE down, release = CUE up (hold-preview).
            let cue_keys = if self.settings.simple_dj_keys {
                [egui::Key::Z, egui::Key::N]
            } else {
                [egui::Key::Q, egui::Key::P]
            };
            for (d, key) in cue_keys.into_iter().enumerate() {
                let deck = &mut self.decks.decks[d];
                if i.consume_key(none, key) && !deck.cue_held {
                    deck.cue_held = true;
                    deck.cue_down();
                }
                if deck.cue_held && i.key_released(key) {
                    deck.cue_held = false;
                    deck.cue_up();
                }
            }
            if self.settings.simple_dj_keys {
                for (d, key) in [egui::Key::X, egui::Key::M].into_iter().enumerate() {
                    if i.consume_key(none, key) {
                        self.decks.decks[d].toggle_play();
                    }
                }
            }
            let mut shifted = [false; PADS];
            i.events.retain(|event| {
                if let egui::Event::Key {
                    physical_key: Some(physical),
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                    && modifiers.matches_logically(egui::Modifiers::SHIFT)
                    && let Some(slot) = digits.iter().position(|key| key == physical)
                {
                    shifted[slot] = true;
                    false
                } else {
                    true
                }
            });
            for (pad, key) in digits.iter().enumerate() {
                if shifted[pad] || i.consume_key(egui::Modifiers::SHIFT, *key) {
                    self.decks.decks[active].clear_pad(pad);
                } else if i.consume_key(none, *key) {
                    self.decks.decks[active].pad(pad);
                }
            }
            if i.consume_key(none, egui::Key::Plus) || i.consume_key(none, egui::Key::Equals) {
                self.settings.zoom_bars = zoom_step(self.settings.zoom_bars, -1);
            }
            if i.consume_key(none, egui::Key::Minus) {
                self.settings.zoom_bars = zoom_step(self.settings.zoom_bars, 1);
            }
            let load = requested_deck(&i.events);
            i.consume_key(none, egui::Key::A);
            i.consume_key(none, egui::Key::B);
            load
        });
    }

    /// Load the deck asked for with A or B, once this frame's clicks and table
    /// keys have changed the selection. A dialog, menu or text field that opened
    /// meanwhile takes the key instead.
    pub(crate) fn finish_load_request(&mut self, ctx: &egui::Context) {
        if let Some(deck) = self.load_request.take()
            && self.keyboard_owner(ctx).is_none()
        {
            self.load_selected(deck);
            ctx.request_repaint();
        }
    }

    /// Apply Settings without waiting on a decoder; stale jobs and textures are
    /// dropped, and both loaded decks restart under the new budget.
    pub(crate) fn sync_artwork_settings(&mut self) {
        let bytes = if self.settings.show_artwork {
            self.settings.artwork_cache_mib.clamp(1, 1024) as usize * 1024 * 1024
        } else {
            0
        };
        if self.artwork_cache.configure(bytes) {
            for d in 0..2 {
                self.decks.decks[d].art = Default::default();
                if bytes > 0
                    && let Some(id) = self.decks.decks[d].track.as_ref().map(|t| t.id)
                {
                    self.decks.decks[d].art.load(
                        id,
                        self.artwork_cache.clone(),
                        self.db_path.clone(),
                        None,
                    );
                }
            }
        }
    }

    /// Load catalog track `id` onto `deck` (0 = A).
    pub(crate) fn load_deck(&mut self, deck: usize, id: u64) {
        self.load_deck_with_position(deck, id, None);
    }

    pub(crate) fn load_deck_with_position(
        &mut self,
        deck: usize,
        id: u64,
        imported_position: Option<usize>,
    ) {
        self.pump_saved_cues(None);
        let imported_position = imported_position.filter(|position| {
            self.catalog
                .as_ref()
                .ok()
                .and_then(|db| db.own_track_ids().ok())
                .is_some_and(|own| !own.contains_key(position))
        });
        let Some(requested) = self.tracks.iter().find(|t| t.track.id.as_u64() == id) else {
            return;
        };
        let holders: Vec<_> = self
            .preparation_conflicts
            .get(&requested.track.id)
            .map(|c| {
                c.cue_holders
                    .iter()
                    .chain(&c.correction_holders)
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        let item = self
            .group_index
            .get(&requested.track.id)
            .and_then(|&index| self.track_groups.get(index))
            .and_then(|group| {
                group.choose_copy(
                    Some(&requested.track.path),
                    |copy| std::path::Path::new(&copy.track.path).is_file(),
                    &holders,
                )
            })
            .unwrap_or(requested);
        let id = item.track.id.as_u64();
        let mut track =
            DeckTrack::read_with_position(self.catalog.as_ref().ok(), item, imported_position);
        track.imported_location = imported_position.and_then(|p| {
            self.imported_navigation
                .as_ref()
                .ok()?
                .tracks
                .get(p)
                .map(|t| t.location.clone())
        });
        track.name_from(
            imported_position
                .and_then(|p| self.rows.imported.get(p))
                .or_else(|| self.row_of(id)),
        );
        self.sync_artwork_settings();
        self.notice = format!("Loaded {} to deck {}", track.name, DECKS[deck]);
        self.decks.decks[deck].load(track);
        self.start_saved_cues(deck, true);
        if self.settings.show_artwork {
            #[cfg(test)]
            let gate = self.artwork_gate.take();
            #[cfg(not(test))]
            let gate = None;
            self.decks.decks[deck].art.load(
                id,
                self.artwork_cache.clone(),
                self.db_path.clone(),
                gate,
            );
        }
    }

    /// Re-read loaded tracks after a catalog reload (a waveform analysed
    /// meanwhile replaces the time grid in place); position is kept.
    pub(crate) fn refresh_decks(&mut self) {
        // Flush edits under the old identity before replacing imported metadata.
        self.pump_saved_cues(None);
        for d in 0..2 {
            let Some(id) = self.decks.decks[d].track.as_ref().map(|t| t.id) else {
                continue;
            };
            let Some(item) = self.tracks.iter().find(|t| t.track.id.as_u64() == id) else {
                continue;
            };
            // Only a same-waveform Rebound may update the identity of an
            // already-loaded buffer. A replacement keeps playing its old audio
            // and must be explicitly loaded again before new-source cue writes.
            if self.decks.decks[d].track.as_ref().unwrap().source_sha256 != item.track.sha256 {
                continue;
            }
            let previous = self.decks.decks[d].track.as_ref().unwrap();
            let imported_position = previous.imported_position.filter(|&p| {
                self.catalog
                    .as_ref()
                    .ok()
                    .and_then(|db| db.own_track_ids().ok())
                    .is_some_and(|own| !own.contains_key(&p))
                    && self
                        .imported_navigation
                        .as_ref()
                        .ok()
                        .and_then(|n| n.tracks.get(p))
                        .is_some_and(|t| Some(&t.location) == previous.imported_location.as_ref())
            });
            let mut track =
                DeckTrack::read_with_position(self.catalog.as_ref().ok(), item, imported_position);
            track.imported_location = imported_position.and(previous.imported_location.clone());
            track.name_from(
                imported_position
                    .and_then(|p| self.rows.imported.get(p))
                    .or_else(|| self.row_of(id)),
            );
            self.decks.decks[d].track = Some(track);
            self.start_saved_cues(d, false);
        }
    }
}

/// Next zoom in [`crate::settings::ZOOM_BARS`] (`-1` = closer, `+1` = wider).
pub(crate) fn zoom_step(bars: usize, dir: i32) -> usize {
    let z = crate::settings::ZOOM_BARS;
    let i = z.iter().position(|b| *b == bars).unwrap_or(2) as i32;
    z[(i + dir).clamp(0, z.len() as i32 - 1) as usize]
}

pub(crate) fn tempo_range(range: TempoRange) -> f32 {
    match range {
        TempoRange::Six => 6.0,
        TempoRange::Ten => 10.0,
        TempoRange::Sixteen => 16.0,
    }
}

// ------------------------------------------------------------------- view

/// Height of the merged detail view for a window of `screen_h`.
pub(crate) fn detail_height(screen_h: f32) -> f32 {
    (screen_h * 0.28).clamp(DETAIL_MIN_H, 260.0)
}

/// Smallest height of the deck row: header, loop row, CUE and PLAY.
pub(crate) const BAND_H: f32 = 108.0;

const BTN_GAP: f32 = 2.0;
/// Fixed gap between the blocks of a deck: cover, transport, pads.
const BLOCK_GAP: f32 = 8.0;
/// Load, GRID, SYNC, key-lock and range buttons: the 24 px target.
const LOOP_H: f32 = 24.0;
/// Width of the Load and GRID buttons.
const HEAD_W: f32 = 40.0;
/// Transport column: four loop buttons over full-width CUE and PLAY.
const TRANSPORT_W: std::ops::RangeInclusive<f32> = 102.0..=168.0;
const TRANSPORT_TALL_MAX: f32 = 240.0;
/// Side of a square hot-cue pad.
const PAD_MIN: f32 = 24.0;
const PAD_TALL_MAX: f32 = 60.0;
const PAD_GAP: f32 = 2.0;
/// Tempo block: every row starts at its left edge and ends at its right one.
const PITCH_W: f32 = 80.0;
const FADER_W: f32 = 24.0;
const META_H: f32 = 30.0;
/// From here on the row (made tall by the mixer) stacks the cover and the
/// title above the controls instead of putting the cover beside them.
const TALL_H: f32 = 170.0;

/// Where everything in one deck column goes. It depends on the column, the
/// cover setting and nothing else: a loaded and an empty deck look alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DeckGrid {
    pub(crate) cover: Option<Rect>,
    pub(crate) meta: Rect,
    grid: Rect,
    load: Rect,
    loops: [Rect; 4],
    cue: Rect,
    play: Rect,
    pads: [Rect; PADS],
    /// Tempo block and the fader beside it.
    pitch: Rect,
    fader: Rect,
    tall: bool,
}

impl DeckGrid {
    /// `mirror`: fader and tempo block on the left, next to the mixer.
    pub(crate) fn new(col: Rect, mirror: bool, artwork: bool) -> Self {
        let (top, bottom, h) = (col.top(), col.bottom(), col.height());
        let across = |x0: f32, x1: f32| Rect::from_min_max(pos2(x0, top), pos2(x1, bottom));
        let (fader, pitch, body) = if mirror {
            let fader = across(col.left() + 4.0, col.left() + 4.0 + FADER_W);
            let pitch = across(fader.right() + 6.0, fader.right() + 6.0 + PITCH_W);
            let body = across(pitch.right() + BLOCK_GAP, col.right() - RAIL - 4.0);
            (fader, pitch, body)
        } else {
            let fader = across(col.right() - FADER_W, col.right());
            let pitch = across(fader.left() - 6.0 - PITCH_W, fader.left() - 6.0);
            let body = across(col.left() + RAIL + 4.0, pitch.left() - BLOCK_GAP);
            (fader, pitch, body)
        };
        let tall = h >= TALL_H;
        let pads_w = |side: f32| 4.0 * side + 3.0 * PAD_GAP;
        let min_controls = TRANSPORT_W.start() + BLOCK_GAP + pads_w(PAD_MIN);
        let mut cover = None;
        let mut free = body;
        if !tall && artwork && body.width() >= h + BLOCK_GAP + min_controls {
            let x = if mirror {
                body.right() - h
            } else {
                body.left()
            };
            cover = Some(Rect::from_min_size(pos2(x, top), vec2(h, h)));
            if mirror {
                free.max.x -= h + BLOCK_GAP;
            } else {
                free.min.x += h + BLOCK_GAP;
            }
        }
        // Pads are as large as the height and the narrowest transport allow;
        // the transport takes the rest, up to its own maximum.
        let w = free.width();
        let beside = w >= min_controls;
        let side_max = if tall {
            PAD_TALL_MAX
        } else {
            (h - META_H - PAD_GAP) / 2.0
        };
        let pads_from = if beside {
            TRANSPORT_W.start() + BLOCK_GAP
        } else {
            0.0
        };
        let side = ((w - pads_from - 3.0 * PAD_GAP) / 4.0).clamp(PAD_MIN, side_max);
        let side = side.floor();
        let block = if tall && !beside {
            // Very narrow: pads above the transport, which also takes the
            // height the cover is too narrow to use.
            let cover = body.width() - BLOCK_GAP - 2.0 * HEAD_W - 4.0;
            let head = if artwork { cover } else { 0.0 }.max(2.0 * HEAD_W + 4.0);
            let used = head + 2.0 * side + PAD_GAP + 2.0 * BLOCK_GAP;
            (h - used).max(3.0 * LOOP_H + 2.0 * PAD_GAP)
        } else if tall {
            (2.0 * side + PAD_GAP).max(3.0 * LOOP_H + 2.0 * PAD_GAP)
        } else {
            h - META_H
        };
        let transport_w = if beside {
            let max = if tall {
                TRANSPORT_TALL_MAX
            } else {
                *TRANSPORT_W.end()
            };
            (w - BLOCK_GAP - pads_w(side)).min(max).floor()
        } else {
            w
        };
        let x = free.left();
        let y = bottom - block;
        // Loop row, then CUE and PLAY share what is left of the block.
        let loop_h = (block * 0.3).clamp(LOOP_H, 30.0).floor();
        let big = (block - loop_h - 2.0 * PAD_GAP) / 2.0;
        let cue = Rect::from_min_size(pos2(x, y + loop_h + PAD_GAP), vec2(transport_w, big));
        let play = cue.translate(vec2(0.0, big + PAD_GAP));
        let cell = (transport_w - 3.0 * PAD_GAP) / 4.0;
        let loops = std::array::from_fn(|k| {
            let at = pos2(x + k as f32 * (cell + PAD_GAP), y);
            Rect::from_min_size(at, vec2(cell, loop_h))
        });
        let pads_h = 2.0 * side + PAD_GAP;
        let pads_at = if beside {
            pos2(x + transport_w + BLOCK_GAP, bottom - pads_h)
        } else {
            pos2(x, y - BLOCK_GAP - pads_h)
        };
        let pads = std::array::from_fn(|p| {
            let step = vec2((p % 4) as f32, (p / 4) as f32) * (side + PAD_GAP);
            Rect::from_min_size(pads_at + step, vec2(side, side))
        });
        let head = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), vec2(HEAD_W, LOOP_H));
        let (meta, grid, load) = if tall {
            // Cover, and beside it the title over GRID and Load.
            let end = y.min(pads_at.y) - BLOCK_GAP;
            let mut text = Rect::from_min_max(body.min, pos2(body.right(), end));
            if artwork {
                let side = text
                    .height()
                    .min(body.width() - BLOCK_GAP - 2.0 * HEAD_W - 4.0);
                cover = Some(Rect::from_min_size(body.min, vec2(side, side)));
                text.min.x += side + BLOCK_GAP;
            }
            let grid = head(text.left(), end - LOOP_H);
            text.max.y = grid.top() - 4.0;
            (text, grid, grid.translate(vec2(HEAD_W + 4.0, 0.0)))
        } else {
            let load = head(free.right() - HEAD_W, top);
            let grid = load.translate(vec2(-HEAD_W - 4.0, 0.0));
            let end = pos2(grid.left() - 4.0, top + META_H);
            (Rect::from_min_max(free.min, end), grid, load)
        };
        Self {
            cover,
            meta,
            grid,
            load,
            loops,
            cue,
            play,
            pads,
            pitch,
            fader,
            tall,
        }
    }
}

/// Height of the detail + overview stack (0 when both are hidden).
pub(crate) fn wave_height(sections: DeckSections, detail: f32) -> f32 {
    let detail = if sections.detail { detail } else { 0.0 };
    let overviews = if sections.overviews {
        2.0 * OVERVIEW_HEIGHT + 2.0
    } else {
        0.0
    };
    if sections.detail && sections.overviews {
        detail + GAP + overviews
    } else {
        detail + overviews
    }
}

/// Heights of the two blocks below the section bar, in drawing order:
/// B waves, row; A row, waves; C waves, row (mixer docked right); D
/// waves beside the mixer, deck row.
pub(crate) fn block_heights(
    arrangement: DeckArrangement,
    sections: DeckSections,
    mixer_h: f32,
    detail: f32,
) -> [f32; 2] {
    let wave = wave_height(sections, detail);
    let row = bottom_row_height(sections, mixer_h);
    match arrangement {
        DeckArrangement::B | DeckArrangement::C => [wave, row],
        DeckArrangement::A => [row, wave],
        DeckArrangement::D => {
            let mixer = if sections.mixer { mixer_h } else { 0.0 };
            let strip = if sections.strip { BAND_H } else { 0.0 };
            [wave.max(mixer), strip]
        }
    }
}

/// Total deck-area height for `sections` at window `screen` size, for a
/// deck area `width` wide.
pub(crate) fn area_height(
    arrangement: DeckArrangement,
    sections: DeckSections,
    mixer_h: f32,
    detail: f32,
) -> f32 {
    let mut h = SECTION_BAR_HEIGHT;
    for block in block_heights(arrangement, sections, mixer_h, detail) {
        if block > 0.0 {
            h += GAP + block;
        }
    }
    h
}

/// Smallest detail-waveform height.
pub(crate) const DETAIL_MIN_H: f32 = 96.0;

/// Height the deck area may take: the window minus toolbar, status bar and
/// panel margins, minus what the library table keeps.
pub(crate) fn deck_budget(screen_h: f32, toolbar_h: f32) -> f32 {
    (screen_h - toolbar_h - 30.0 - 16.0 - 8.0 - ACTION_BAR_H - LIBRARY_MIN_H).max(100.0)
}

/// Detail-waveform height: the preferred share of the window, shrunk (down
/// to `DETAIL_MIN_H`) before anything else when the deck area exceeds
/// `budget`. The deck row and mixer never shrink; if still too tall the
/// deck area scrolls.
pub(crate) fn fitted_detail(
    arrangement: DeckArrangement,
    sections: DeckSections,
    mixer_h: f32,
    screen_h: f32,
    budget: f32,
) -> f32 {
    let want = detail_height(screen_h);
    let budget = budget - (LIBRARY_GOOD_H - LIBRARY_MIN_H);
    let mut d = want;
    for _ in 0..4 {
        let over = area_height(arrangement, sections, mixer_h, d) - budget;
        if over <= 0.0 || d <= DETAIL_MIN_H {
            break;
        }
        d = (d - over).max(DETAIL_MIN_H);
    }
    d
}

/// Height the track table keeps below the deck area (the deck area scrolls
/// instead of squeezing the table under this).
pub(crate) const LIBRARY_MIN_H: f32 = 120.0;
/// Height the table should have: the detail waveform shrinks for it.
const LIBRARY_GOOD_H: f32 = 176.0;
/// The action bar between the decks and the table.
const ACTION_BAR_H: f32 = 32.0;

/// Layout B bottom row (deck A, mixer, deck B): as tall as its tallest part.
pub(crate) fn bottom_row_height(sections: DeckSections, mixer_h: f32) -> f32 {
    let strip = if sections.strip { BAND_H } else { 0.0 };
    let mixer = if sections.mixer { mixer_h } else { 0.0 };
    strip.max(mixer)
}

impl LibraryApp {
    /// The whole deck area inside its panel.
    pub(crate) fn deck_area(&mut self, ui: &mut Ui, tokens: ColorTokens) {
        let mut layout = DeckLayout::default();
        let width = ui.available_width();
        let screen = ui.ctx().content_rect();
        let sections = self.settings.sections;
        let mixer_h = crate::mixer_view::mixer_height(self.settings.mixer);
        let arrangement = self.settings.arrangement;
        let budget = deck_budget(
            screen.height(),
            self.shell.toolbar.map_or(40.0, |t| t.height()),
        );
        let detail = fitted_detail(arrangement, sections, mixer_h, screen.height(), budget);
        let height = area_height(arrangement, sections, mixer_h, detail);
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        layout.area = Some(area);
        let colours = [0, 1].map(|d| deck_colours(self.settings.deck_palette, d, tokens));
        // Muted text sits on the tinted deck plates here, not on the panel.
        let plates = colours.map(|c| tokens.background.blend(c.wash));
        let tokens = ColorTokens {
            muted_text: crate::theme::ink_over(tokens.muted_text, &plates, tokens),
            ..tokens
        };
        let mut y = area.top();
        let take = |h: f32, y: &mut f32| {
            let r = Rect::from_min_size(pos2(area.left(), *y), vec2(width, h));
            *y += h + GAP;
            r
        };
        let bar = take(SECTION_BAR_HEIGHT, &mut y);
        self.section_bar(ui, bar, tokens, colours, &mut layout);
        let mixer_w = if sections.mixer {
            crate::mixer_view::mixer_total_width(self.settings.mixer, screen.width()).min(width)
        } else {
            0.0
        };
        let heights = block_heights(arrangement, sections, mixer_h, detail);
        let blocks = [0, 1].map(|i| (heights[i] > 0.0).then(|| take(heights[i], &mut y)));
        // Which block holds the waves and which the deck row.
        let (wave_block, row_block) = match arrangement {
            DeckArrangement::A => (blocks[1], blocks[0]),
            _ => (blocks[0], blocks[1]),
        };
        if let Some(block) = wave_block {
            let mut waves = block;
            if arrangement == DeckArrangement::D && mixer_w > 0.0 {
                waves.set_right(block.right() - mixer_w - 12.0);
                let r = Rect::from_center_size(
                    pos2(block.right() - mixer_w / 2.0, block.center().y),
                    vec2(mixer_w, mixer_h),
                );
                self.mixer(ui, r, tokens, colours, &mut layout);
            }
            self.waveforms(ui, waves, detail, tokens, colours, &mut layout);
        }
        if let Some(row) = row_block {
            match arrangement {
                DeckArrangement::B | DeckArrangement::A => {
                    if sections.strip {
                        self.control_strip(ui, row, mixer_w, tokens, colours, &mut layout);
                    }
                    if sections.mixer {
                        let r = Rect::from_center_size(row.center(), vec2(mixer_w, row.height()));
                        self.mixer(ui, r, tokens, colours, &mut layout);
                    }
                }
                DeckArrangement::C => {
                    let mut decks = row;
                    if mixer_w > 0.0 {
                        decks.set_right(row.right() - mixer_w - 12.0);
                        let r = Rect::from_center_size(
                            pos2(row.right() - mixer_w / 2.0, row.center().y),
                            vec2(mixer_w, row.height()),
                        );
                        self.mixer(ui, r, tokens, colours, &mut layout);
                    }
                    if sections.strip {
                        self.control_strip(ui, decks, 0.0, tokens, colours, &mut layout);
                    }
                }
                DeckArrangement::D => {
                    if sections.strip {
                        self.control_strip(ui, row, 0.0, tokens, colours, &mut layout);
                    }
                }
            }
        }
        if self.decks.any_playing() || (sections.mixer && self.decks.meters_active()) {
            ui.ctx().request_repaint();
        } else if self.decks.any_loading() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some([master, mix, cue, mm, cm]) = self.shell.monitor {
            layout.master = Some(master);
            layout.cue_mix = Some(mix);
            layout.cue_volume = Some(cue);
            layout.meters[2] = mm.is_positive().then_some(mm);
            layout.meters[3] = cm.is_positive().then_some(cm);
        }
        self.decks.layout = layout;
    }

    /// Detail waveform above the two overviews inside `rect`.
    fn waveforms(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        detail: f32,
        tokens: ColorTokens,
        colours: [DeckColours; 2],
        layout: &mut DeckLayout,
    ) {
        let sections = self.settings.sections;
        let width = rect.width();
        let mut y = rect.top();
        if sections.detail {
            let h = detail;
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(width, h));
            y += h + GAP;
            self.detail_view(ui, r, tokens, colours, layout);
        }
        if sections.overviews {
            let a = Rect::from_min_size(pos2(rect.left(), y), vec2(width, OVERVIEW_HEIGHT));
            let b = Rect::from_min_size(
                pos2(rect.left(), a.bottom() + 2.0),
                vec2(width, OVERVIEW_HEIGHT),
            );
            // One playback-time scale and one needle x for both strips,
            // recomputed from the live position and rate every frame.
            let inner_left = a.left() + OVERVIEW_INSET;
            let spans = [0, 1].map(|d| self.decks.decks[d].overview_span());
            let scale = crate::overview_scale::SharedScale::new(&spans, inner_left, a.right());
            for (d, rect) in [a, b].into_iter().enumerate() {
                self.overview(ui, d, rect, tokens, colours[d], layout, scale);
            }
            layout.overviews = Some([a, b]);
            let nx = scale.map_or((inner_left + a.right()) / 2.0, |s| s.needle_x);
            ui.painter()
                .vline(nx, a.top()..=b.bottom(), Stroke::new(1.0_f32, tokens.focus));
            layout.overview_needle = Some(nx);
        }
    }

    /// Section bar: deck chips with the active deck marked, then the four
    /// chevron toggles at the right edge.
    fn section_bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        tokens: ColorTokens,
        colours: [DeckColours; 2],
        layout: &mut DeckLayout,
    ) {
        let painter = ui.painter_at(bar);
        let label = painter.layout_no_wrap(
            "DECKS".into(),
            crate::theme::small_font(),
            tokens.muted_text,
        );
        painter.galley(
            pos2(bar.left() + 2.0, bar.center().y - label.size().y / 2.0),
            label,
            tokens.muted_text,
        );
        let mut x = bar.left() + 48.0;
        for d in 0..2 {
            let r = Rect::from_min_size(pos2(x, bar.center().y - 9.0), vec2(18.0, 18.0));
            chip(&painter, r, DECKS[d], colours[d]);
            if self.decks.active == d {
                painter.rect_stroke(
                    r.expand(1.5),
                    4.0,
                    Stroke::new(1.5_f32, tokens.focus),
                    egui::StrokeKind::Outside,
                );
            }
            x += 24.0;
        }
        let active = painter.layout_no_wrap(
            format!("active deck {} · Tab switches", DECKS[self.decks.active]),
            crate::theme::small_font(),
            tokens.muted_text,
        );
        painter.galley(
            pos2(x + 4.0, bar.center().y - active.size().y / 2.0),
            active,
            tokens.muted_text,
        );
        let labels = ["Detail", "Overviews", "Controls", "Mixer"];
        let mut rects = [Rect::NOTHING; 4];
        let mut right = bar.right();
        for i in (0..4).rev() {
            let text =
                painter.layout_no_wrap(labels[i].into(), crate::theme::small_font(), tokens.text);
            let w = text.size().x + 24.0;
            let r = Rect::from_min_max(pos2(right - w, bar.top()), pos2(right, bar.bottom()));
            right -= w + 2.0;
            rects[i] = r;
            let expanded = self.settings.sections.get(i);
            let name = format!("{} section", DeckSections::NAMES[i]);
            let response = ui.interact(r, ui.scope_id().with(("deck-section", i)), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, expanded, &name)
            });
            if response.hovered() || response.has_focus() {
                painter.rect_filled(r, crate::theme::RADIUS, tokens.surface);
            }
            if response.has_focus() {
                painter.rect_stroke(
                    r,
                    crate::theme::RADIUS,
                    Stroke::new(2.0_f32, tokens.focus),
                    egui::StrokeKind::Inside,
                );
            }
            let ink = if expanded {
                tokens.text
            } else {
                tokens.muted_text
            };
            let c = pos2(r.left() + 10.0, r.center().y);
            let pts = if expanded {
                vec![
                    pos2(c.x - 4.0, c.y - 2.0),
                    pos2(c.x + 4.0, c.y - 2.0),
                    pos2(c.x, c.y + 3.0),
                ]
            } else {
                vec![
                    pos2(c.x - 2.0, c.y - 4.0),
                    pos2(c.x - 2.0, c.y + 4.0),
                    pos2(c.x + 3.0, c.y),
                ]
            };
            painter.add(Shape::convex_polygon(pts, ink, Stroke::NONE));
            painter.galley(
                pos2(r.left() + 18.0, r.center().y - text.size().y / 2.0),
                text,
                ink,
            );
            let verb = if expanded { "Hide" } else { "Show" };
            if response
                .on_hover_text(format!(
                    "{verb} the {} (Ctrl+Shift+{}; also in Settings)",
                    DeckSections::NAMES[i].to_lowercase(),
                    i + 1
                ))
                .clicked()
            {
                let slot = self.settings.sections.get_mut(i);
                *slot = !*slot;
            }
        }
        layout.toggles = Some(rects);
    }

    /// The merged detail waveform.
    fn detail_view(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        tokens: ColorTokens,
        colours: [DeckColours; 2],
        layout: &mut DeckLayout,
    ) {
        let response = ui.interact(
            rect,
            ui.scope_id().with("merged-detail"),
            Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Unknown,
                true,
                "Merged deck waveform: deck A above, deck B below",
            )
        });
        let seam = (rect.center().y).round();
        let halves = [
            Rect::from_min_max(rect.min, pos2(rect.right(), seam)),
            Rect::from_min_max(pos2(rect.left(), seam), rect.max),
        ];
        let window_real = self.decks.window_ms(self.settings.zoom_bars);
        let frac = match self.settings.playhead {
            Playhead::Centre => 0.5,
            Playhead::LeftThird => 1.0 / 3.0,
        };
        let ph = (rect.left() + rect.width() * frac).round();
        let mpp = window_real / f64::from(rect.width().max(1.0));
        // Zoom: wheel over the view (one step per wheel frame).
        if response.hovered() {
            let scroll = ui.input(|i| crate::mixer_view::raw_wheel_y(i));
            if scroll != 0.0 {
                self.settings.zoom_bars =
                    zoom_step(self.settings.zoom_bars, if scroll > 0.0 { -1 } else { 1 });
            }
        }
        // Drag scrubs the deck under the pointer (content moves with it).
        if response.dragged() {
            if let Some(p) = response.interact_pointer_pos() {
                let d = usize::from(p.y >= seam);
                let deck = &mut self.decks.decks[d];
                let delta = f64::from(response.drag_delta().x) * mpp * deck.speed();
                deck.seek(deck.position_ms - delta);
            }
        }
        let smooth = crate::waveform_view::smooth(ui.ctx());
        let auto_gain = self.settings.auto_gain;
        let beat_lines = self.settings.beat_lines;
        for (d, half) in halves.into_iter().enumerate() {
            let deck = &self.decks.decks[d];
            let c = colours[d];
            let painter = ui.painter_at(half);
            painter.rect_filled(half, 0.0, tokens.background);
            painter.rect_filled(half, 0.0, c.wash);
            // Large faint watermark letter at the right end.
            let size = (half.height() * 0.85).min(110.0);
            let wm =
                painter.layout_no_wrap(DECKS[d].into(), FontId::proportional(size), c.watermark);
            let wpos = pos2(
                half.right() - wm.size().x - 16.0,
                half.center().y - wm.size().y / 2.0,
            );
            if half.contains_rect(Rect::from_min_size(wpos, wm.size())) {
                painter.galley(wpos, wm, c.watermark);
            }
            let up = d == 0;
            let speed = deck.speed();
            let t0 = deck.position_ms - f64::from(ph - half.left()) * mpp * speed;
            let t1 = deck.position_ms + f64::from(half.right() - ph) * mpp * speed;
            let window = (t0, t1);
            if let Some(track) = &deck.track {
                layout.windows[d] = Some(window);
                paint_meshes(
                    ui,
                    &painter,
                    ui.scope_id().with(("deck-half", d)),
                    |layers, lines| {
                        match &track.peaks {
                            Some(peaks) => build_half(
                                peaks,
                                window,
                                track.gain(auto_gain),
                                half,
                                up,
                                c,
                                if smooth { FRINGE } else { 0.0 },
                                Envelope::Peak,
                                layers,
                            ),
                            None => layers.iter_mut().for_each(|m| {
                                m.vertices.clear();
                                m.indices.clear();
                            }),
                        }
                        lines.vertices.clear();
                        lines.indices.clear();
                        if let (true, Some(grid), Some(_)) =
                            (beat_lines, track.beat_grid(), &track.peaks)
                        {
                            let gc = GridColours {
                                beat: c.beat,
                                bar: c.outer,
                                label: tokens.text,
                            };
                            beat_grid::build_lines(grid, window, half, gc, lines);
                        }
                    },
                );
                if track.peaks.is_none() || track.beat_grid().is_none() {
                    time_grid(
                        &painter,
                        half,
                        window,
                        track.duration_ms,
                        c,
                        tokens.muted_text,
                        1000.0 * speed,
                        up,
                    );
                }
                paint_cues(
                    &painter,
                    half,
                    window,
                    deck,
                    up,
                    14.0,
                    true,
                    tokens.error,
                    tokens.text,
                );
                if track.peaks.is_none() {
                    let g = painter.layout_no_wrap(
                        NOT_READY.into(),
                        crate::theme::small_font(),
                        tokens.muted_text,
                    );
                    let y = if up {
                        half.top() + 16.0
                    } else {
                        half.bottom() - 16.0 - g.size().y
                    };
                    painter.galley(pos2(half.left() + 30.0, y), g, tokens.muted_text);
                }
            } else {
                let g = painter.layout_no_wrap(
                    format!(
                        "Deck {} empty · select a track and press {} (or Load)",
                        DECKS[d], DECKS[d]
                    ),
                    crate::theme::small_font(),
                    tokens.muted_text,
                );
                // Beside the playhead, which would otherwise cross the text.
                let at = pos2(ph + 16.0, half.center().y - g.size().y / 2.0);
                painter.galley(at, g, tokens.muted_text);
            }
            // Coloured rail and deck chip at the outer-left corner.
            painter.rect_filled(
                Rect::from_min_size(half.min, vec2(RAIL, half.height())),
                0.0,
                c.outer,
            );
            let cy = if up {
                half.top() + 4.0
            } else {
                half.bottom() - 22.0
            };
            chip(
                &painter,
                Rect::from_min_size(pos2(half.left() + RAIL + 4.0, cy), vec2(18.0, 18.0)),
                DECKS[d],
                c,
            );
        }
        let painter = ui.painter_at(rect);
        // The seam: a 1 px rect (a line's caps would poke past the clip).
        painter.rect_filled(
            Rect::from_x_y_ranges(rect.x_range(), seam - 0.5..=seam + 0.5),
            0.0,
            tokens.border,
        );
        // One playhead across both halves, with small caps inside the rect.
        painter.rect_filled(
            Rect::from_min_max(pos2(ph - 1.0, rect.top()), pos2(ph + 1.0, rect.bottom())),
            0.0,
            tokens.error,
        );
        painter.add(Shape::convex_polygon(
            vec![
                pos2(ph - 5.0, rect.top()),
                pos2(ph + 5.0, rect.top()),
                pos2(ph, rect.top() + 6.0),
            ],
            tokens.error,
            Stroke::NONE,
        ));
        painter.add(Shape::convex_polygon(
            vec![
                pos2(ph - 5.0, rect.bottom()),
                pos2(ph, rect.bottom() - 6.0),
                pos2(ph + 5.0, rect.bottom()),
            ],
            tokens.error,
            Stroke::NONE,
        ));
        if self.settings.show_phase {
            if let Some(text) = seam_readout(&self.decks.decks) {
                let g = painter.layout_no_wrap(text, crate::theme::small_mono(), tokens.text);
                let box_ = Rect::from_min_size(
                    pos2(ph + 8.0, seam - g.size().y / 2.0 - 3.0),
                    g.size() + vec2(12.0, 6.0),
                );
                let box_ = box_.translate(vec2((rect.right() - box_.right()).min(0.0), 0.0));
                painter.rect_filled(box_, crate::theme::RADIUS, tokens.surface);
                painter.rect_stroke(
                    box_,
                    crate::theme::RADIUS,
                    Stroke::new(1.0_f32, tokens.border),
                    egui::StrokeKind::Inside,
                );
                painter.galley(box_.min + vec2(6.0, 3.0), g, tokens.text);
                layout.readout = Some(box_);
            }
        }
        layout.detail = Some(rect);
        layout.halves = Some(halves);
        layout.playhead_x = Some(ph);
    }

    /// Deck panel: deck A in the left column, deck B in the right one, each
    /// one aligned content band (cover, metadata + controls, pitch column).
    fn control_strip(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        centre_w: f32,
        tokens: ColorTokens,
        colours: [DeckColours; 2],
        layout: &mut DeckLayout,
    ) {
        layout.strip = Some(rect);
        let gap = if centre_w > 0.0 {
            12.0 + centre_w
        } else {
            12.0
        };
        let column = (rect.width() - gap) / 2.0;
        self.decks.band_h = rect.height();
        let cols = [
            Rect::from_min_size(rect.min, vec2(column, rect.height())),
            Rect::from_min_size(
                pos2(rect.right() - column, rect.top()),
                vec2(column, rect.height()),
            ),
        ];
        let range = tempo_range(self.settings.tempo_range);
        self.decks.range = range;
        let mut load = None;
        let mut sync_press = None;
        let mut grid_press = None;
        let mut edit_pad = None;
        let mut range_press = false;
        // Both strips use the grids SYNC actually follows, only while both
        // constant fits are available. Otherwise retain normal display rules.
        let sync_fits = self
            .decks
            .decks
            .iter()
            .any(|deck| deck.sync)
            .then(|| {
                self.decks
                    .decks
                    .each_ref()
                    .map(|deck| deck.track.as_ref().and_then(DeckTrack::constant_fit))
            })
            .filter(|fits| fits.iter().all(Option::is_some));
        for (d, col) in cols.into_iter().enumerate() {
            let c = colours[d];
            let letter = DECKS[d];
            let (top, bottom) = (col.top(), col.bottom());
            let mirror = d == 1 && self.settings.mirror_b;
            let grid = DeckGrid::new(col, mirror, self.settings.show_artwork);
            let painter = ui.painter_at(col);
            painter.rect_filled(col, self.settings.deck_theme.radius(), c.wash);
            let rail_x = if mirror {
                col.right() - RAIL
            } else {
                col.left()
            };
            painter.rect_filled(
                Rect::from_min_size(pos2(rail_x, top), vec2(RAIL, col.height())),
                0.0,
                c.outer,
            );
            let deck = &mut self.decks.decks[d];
            let loaded = deck.ready();
            let (cue_r, play_r) = (grid.cue, grid.play);
            let (fader_r, pitch_left, pitch_right) =
                (grid.fader, grid.pitch.left(), grid.pitch.right());
            if let Some(slot) = grid.cover {
                let mut colours = c;
                if deck.track.is_none() {
                    // The same place, quietly, so nothing moves on loading.
                    colours.outer = tokens.border;
                }
                crate::artwork::paint_cover(&painter, slot, &deck.art, colours, &tokens);
                layout.artwork[d] = Some(slot);
            }
            let at_cue = loaded
                && (deck.previewing
                    || (!deck.playing && (deck.position_ms - deck.cue_ms).abs() < 1.0));
            let cue = icon_button(
                ui,
                cue_r,
                Icon::CircleDot,
                &format!("Deck {letter} cue"),
                at_cue,
                loaded,
                tokens.warning,
                tokens.warning,
                tokens,
            )
            .on_hover_text(format!("Deck {letter} CUE ({}): stopped, sets the cue point; on it, hold to preview; playing, returns to it", ["Q", "P"][d]));
            // Pointer: press = CUE down, release = CUE up; keyboard
            // activation of the focused button is a press + release.
            let held = cue.is_pointer_button_down_on();
            if held && !deck.cue_pointer {
                deck.cue_pointer = true;
                deck.cue_down();
            } else if !held && deck.cue_pointer {
                deck.cue_pointer = false;
                deck.cue_up();
            } else if cue.clicked() {
                deck.cue_down();
                deck.cue_up();
            }
            let (play_icon, play_name) = if deck.playing {
                (Icon::Pause, "pause")
            } else {
                (Icon::Play, "play")
            };
            let play = icon_button(
                ui,
                play_r,
                play_icon,
                &format!("Deck {letter} play/pause"),
                deck.playing,
                loaded,
                tokens.success,
                tokens.success,
                tokens,
            )
            .on_hover_text(format!("Deck {letter} {play_name}"));
            if crate::components::pressed_or_activated(&play) {
                deck.toggle_play();
            }
            layout.cue[d] = Some(cue_r);
            layout.play[d] = Some(play_r);
            // Loop row: IN, OUT, halve, double.
            let has_loop = deck.loop_range.is_some();
            for (k, r) in grid.loops.into_iter().enumerate() {
                let enabled = loaded && (k < 2 || has_loop);
                let active = (k == 0 && deck.loop_in.is_some()) || (k == 1 && has_loop);
                let name = ["loop in", "loop out / exit", "halve loop", "double loop"][k];
                let name = format!("Deck {letter} {name}");
                let response = match k {
                    0 | 1 => icon_button(
                        ui,
                        r,
                        [Icon::LogIn, Icon::LogOut][k],
                        &name,
                        active,
                        enabled,
                        c.outer,
                        tokens.text,
                        tokens,
                    )
                    .on_hover_text(name.clone()),
                    _ => deck_button(
                        ui,
                        r,
                        ["½", "×2"][k - 2],
                        &name,
                        false,
                        enabled,
                        c.outer,
                        tokens,
                    )
                    .on_hover_text(name.clone()),
                };
                if crate::components::pressed_or_activated(&response) {
                    match k {
                        0 => deck.loop_in(),
                        1 => deck.loop_out(),
                        2 => deck.loop_scale(0.5),
                        _ => deck.loop_scale(2.0),
                    }
                }
            }
            layout.loops[d] = Some(grid.loops);
            // Hot-cue pads 4 x 2, beside the transport; always 1..8 left to
            // right, also on deck B.
            for (p, r) in grid.pads.into_iter().enumerate() {
                if deck.grid_open {
                    break;
                }
                let n = p + 1;
                let set = deck.pads[p].is_some();
                let colour = deck_pad_colour(deck, n);
                let loop_length = deck.pads[p]
                    .as_ref()
                    .and_then(|cue| cue.end_ms.map(|end| f64::from(end - cue.start_ms) / 1000.0));
                let name = loop_length.map_or_else(
                    || {
                        format!(
                            "Deck {letter} hot cue {n} ({})",
                            if set { "set" } else { "empty" }
                        )
                    },
                    |seconds| format!("Deck {letter} Loop {n} ({seconds:.3} s)"),
                );
                let imported = deck.track.as_ref().and_then(|t| t.hot_cue(n)).is_some();
                let loop_tip = loop_length.map(|seconds| {
                    format!(
                        "{} Loop · {seconds:.3} s; click to loop, press again to leave{}",
                        if imported { "Imported" } else { "Saved" },
                        if imported {
                            " (read-only)"
                        } else {
                            "; Shift-click or right-click to clear"
                        }
                    )
                });
                let tip = if let Some(tip) = loop_tip.as_deref() {
                    tip
                } else if imported {
                    "Imported hot cue (read-only); click to jump"
                } else if set {
                    "Your hot cue; saved in the background. Click to jump, Shift-click or right-click to clear"
                } else {
                    "Empty hot cue; click to set and save"
                };
                let pad_name = deck_pad_name(deck, n);
                let name = pad_name.map_or(name.clone(), |label| format!("{name} · {label}"));
                let tip = pad_name.map_or(tip.to_owned(), |label| format!("{label}\n{tip}"));
                let response =
                    pad_button(ui, r, d, n, set, colour, loaded, &name, pad_name, tokens)
                        .on_hover_text(tip);
                if loop_length.is_some() {
                    let at = r.right_top() + vec2(-11.0, 4.0);
                    let ink = crate::theme::ink_on(colour);
                    ui.painter().add(Shape::line(
                        vec![
                            at + vec2(0.0, 3.0),
                            at,
                            at + vec2(6.0, 0.0),
                            at + vec2(6.0, 6.0),
                            at + vec2(0.0, 6.0),
                        ],
                        Stroke::new(1.0, ink),
                    ));
                    ui.painter().line_segment(
                        [at + vec2(0.0, 6.0), at + vec2(2.0, 4.0)],
                        Stroke::new(1.0, ink),
                    );
                }
                if let Some(modifiers) = crate::components::activation_modifiers(&response) {
                    if modifiers.shift {
                        deck.clear_pad(p);
                    } else {
                        deck.pad(p);
                    }
                }
                response.context_menu(|ui| {
                    if ui
                        .add_enabled(
                            loaded && set && !imported,
                            egui::Button::new("Name and colour…"),
                        )
                        .on_disabled_hover_text(if imported {
                            "Imported pads are read-only"
                        } else {
                            "Set a pad first"
                        })
                        .clicked()
                    {
                        edit_pad = Some((d, p));
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            loaded && set && !imported,
                            egui::Button::new(format!(
                                "Clear {} {n}",
                                if loop_length.is_some() {
                                    "loop"
                                } else {
                                    "hot cue"
                                }
                            )),
                        )
                        .on_disabled_hover_text(if imported && loop_length.is_some() {
                            "Imported loop (read-only)"
                        } else if imported {
                            "Imported hot cue (read-only)"
                        } else {
                            "No hot cue to clear"
                        })
                        .clicked()
                    {
                        deck.clear_pad(p);
                        ui.close();
                    }
                });
            }
            layout.pads[d] = (!deck.grid_open).then_some(grid.pads);
            // GRID shows the grid corrections in place of this deck's pads.
            let reason = self
                .rekordbox_update
                .write_pause()
                .or_else(|| crate::grid_edit::disabled_reason(deck.track.as_ref()))
                .map(str::to_owned);
            if deck.grid_open {
                let mut buttons = [Rect::NOTHING; 5];
                for (i, (icon, label, tip)) in [
                    (Some(Icon::ChevronLeft), "", "Nudge grid earlier by 5 ms"),
                    (Some(Icon::ChevronRight), "", "Nudge grid later by 5 ms"),
                    (None, "½", "Shift grid by half a beat"),
                    (
                        None,
                        "1",
                        "Make the fitted beat nearest the playhead beat 1",
                    ),
                    (
                        None,
                        "Reset",
                        "Remove your correction; keep the computed analysis",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = if i == 4 {
                        grid.pads[4].union(grid.pads[7])
                    } else {
                        grid.pads[i]
                    };
                    buttons[i] = r;
                    let name = format!("Deck {letter} grid: {tip}");
                    let on = reason.is_none();
                    let response = match icon {
                        Some(icon) => {
                            icon_button(ui, r, icon, &name, false, on, c.outer, tokens.text, tokens)
                        }
                        None => deck_button(ui, r, label, &name, false, on, c.outer, tokens),
                    };
                    if response
                        .on_hover_text(reason.as_deref().unwrap_or(tip))
                        .clicked()
                    {
                        grid_press = Some((d, i));
                    }
                }
                layout.grid_buttons[d] = Some(buttons);
            }
            let load_r = grid.load;
            let r = deck_button(
                ui,
                load_r,
                "Load",
                &format!("Load selected track to deck {letter}"),
                false,
                true,
                c.outer,
                tokens,
            );
            if r.on_hover_text(format!(
                "Load the selected library track to deck {letter} ({letter} key)"
            ))
            .clicked()
            {
                load = Some(d);
            }
            layout.load[d] = Some(load_r);
            let grid_r = grid.grid;
            if deck_button(
                ui,
                grid_r,
                "GRID",
                &format!("Deck {letter} grid controls"),
                deck.grid_open,
                true,
                c.outer,
                tokens,
            )
            .on_hover_text("Show computed beat-grid corrections (imported grids stay read-only)")
            .clicked()
            {
                deck.grid_open = !deck.grid_open;
                ui.ctx().request_repaint();
            }
            layout.grid_toggle[d] = Some(grid_r);
            let meta = grid.meta;
            layout.metadata[d] = Some(meta);
            if self.settings.show_meta && meta.width() > 20.0 {
                let (title, line2, ink2) = match (&deck.track, &deck.audio) {
                    (Some(t), DeckAudio::Failed(reason)) => (
                        t.name.clone(),
                        format!("cannot play: {reason}"),
                        tokens.error,
                    ),
                    (Some(t), DeckAudio::Loading(l)) => {
                        let pct = l
                            .fraction()
                            .map(|f| format!(" {:.0} %", f * 100.0))
                            .unwrap_or_default();
                        (t.name.clone(), format!("decoding{pct}…"), tokens.muted_text)
                    }
                    (Some(t), _) if deck.saved_cues.note.is_some() => (
                        t.name.clone(),
                        deck.saved_cues.note.clone().unwrap_or_default(),
                        tokens.error,
                    ),
                    (Some(t), _) if deck.sync_note.is_some() => (
                        t.name.clone(),
                        deck.sync_note.clone().unwrap_or_default(),
                        tokens.error,
                    ),
                    (Some(t), _) if deck.grid_open => {
                        let adjusted = t
                            .computed
                            .as_ref()
                            .is_ok_and(|c| c.as_ref().is_some_and(|c| c.correction_ms.is_some()));
                        let caption = deck.grid_note.clone().or(reason.clone());
                        let ink = if deck.grid_note.is_some() {
                            tokens.error
                        } else {
                            tokens.muted_text
                        };
                        let state = if adjusted {
                            "computed, adjusted by you"
                        } else {
                            "computed · check the beat by ear"
                        };
                        (t.name.clone(), caption.unwrap_or_else(|| state.into()), ink)
                    }
                    (Some(t), _) => (
                        t.name.clone(),
                        format!(
                            "{}{letter} · {} / {}",
                            if grid.tall { "" } else { "DECK " },
                            format_clock(deck.position_ms),
                            format_clock(t.duration_ms)
                        ),
                        tokens.muted_text,
                    ),
                    (None, _) => (
                        format!("Deck {letter} · empty"),
                        String::new(),
                        tokens.muted_text,
                    ),
                };
                let ink1 = if title.starts_with("Deck ") && deck.track.is_none() {
                    tokens.muted_text
                } else {
                    tokens.text
                };
                let full = if line2.is_empty() {
                    title.clone()
                } else {
                    format!("{title}\n{line2}")
                };
                ui.interact(meta, ui.scope_id().with(("deck-meta", d)), Sense::hover())
                    .on_hover_text(full);
                let mp = ui.painter_at(meta);
                let mut y = meta.top();
                for (text, ink, size, rows) in [
                    (title, ink1, crate::theme::BODY_TEXT, 4),
                    (
                        line2,
                        crate::theme::ink(ink2, tokens),
                        crate::theme::SMALL_TEXT,
                        3,
                    ),
                ] {
                    if text.is_empty() {
                        continue;
                    }
                    // Beside a large cover the name wraps instead of being cut.
                    let font = FontId::proportional(size);
                    let mut job = egui::text::LayoutJob::simple_singleline(text, font, ink);
                    job.wrap.max_width = meta.width();
                    job.wrap.max_rows = if grid.tall { rows } else { 1 };
                    job.wrap.break_anywhere = !grid.tall;
                    job.break_on_newline = false;
                    let g = ui.painter().layout_job(job);
                    let height = g.size().y;
                    mp.galley(pos2(meta.left(), y), g, ink);
                    y += if grid.tall { height + 2.0 } else { 15.5 };
                }
            }
            // Tempo block: BPM, SYNC + key lock, key and remaining time, value
            // and range, spread evenly over the row's height.
            let right_aligned = |ui: &Ui, text: String, font: FontId, ink: Color32, y: f32| {
                let g = ui.painter().layout_no_wrap(text, font, ink);
                let px = if mirror {
                    pitch_left
                } else {
                    pitch_right - g.size().x
                };
                let r = Rect::from_min_size(pos2(px, y), g.size());
                ui.painter().galley(r.min, g, ink);
                r
            };
            let bpm_text = match &deck.track {
                Some(t) => sync_fits
                    .and_then(|fits| fits[d].map(|fit| fit.bpm()))
                    .or_else(|| t.bpm_at(deck.position_ms))
                    .map(|b| format!("{:.1}", b * deck.speed()))
                    .unwrap_or_else(|| "—".into()),
                None => "—".into(),
            };
            let bpm_r = right_aligned(
                ui,
                bpm_text,
                FontId::proportional(crate::theme::DISPLAY_TEXT),
                tokens.text,
                top,
            );
            layout.bpm[d] = Some(bpm_r);
            let line = crate::theme::SMALL_TEXT + 4.0;
            let info_h = if grid.tall { 2.0 * line } else { line };
            let spare = (col.height() - 28.0 - 2.0 * LOOP_H - info_h) / 3.0;
            let sync_r = Rect::from_min_size(
                pos2(pitch_left, top + 28.0 + spare),
                vec2(PITCH_W - 24.0 - BTN_GAP, LOOP_H),
            );
            let lock_r = Rect::from_min_max(
                pos2(sync_r.right() + BTN_GAP, sync_r.top()),
                pos2(pitch_right, sync_r.bottom()),
            );
            let sync_hover = match &deck.sync_note {
                Some(note) => note.clone(),
                None if deck.sync => format!(
                    "Deck {letter} SYNC on: follows deck {}'s tempo; press to release",
                    DECKS[1 - d]
                ),
                None => format!(
                    "Deck {letter} SYNC: match deck {}'s tempo and align to the nearest beat",
                    DECKS[1 - d]
                ),
            };
            if deck_button(
                ui,
                sync_r,
                "SYNC",
                &format!("Deck {letter} sync"),
                deck.sync,
                loaded,
                c.outer,
                tokens,
            )
            .on_hover_text(sync_hover)
            .clicked()
            {
                sync_press = Some(d);
            }
            let key_hover = format!(
                "Deck {letter} key lock (master tempo): {}",
                if deck.keylock {
                    "on, tempo changes keep the pitch"
                } else {
                    "off, pitch follows tempo"
                }
            );
            if icon_button(
                ui,
                lock_r,
                Icon::Lock,
                &format!("Deck {letter} key lock"),
                deck.keylock,
                loaded,
                c.outer,
                tokens.text,
                tokens,
            )
            .on_hover_text(key_hover)
            .clicked()
            {
                deck.toggle_keylock();
            }
            layout.sync[d] = Some(sync_r);
            layout.key_lock[d] = Some(lock_r);
            let key = deck.track.as_ref().and_then(|t| t.key.as_deref());
            let key: String = key.unwrap_or("—").to_owned();
            let remaining = deck
                .track
                .as_ref()
                .map(|t| {
                    format!(
                        "−{}",
                        format_clock((t.duration_ms - deck.position_ms).max(0.0))
                    )
                })
                .unwrap_or_else(|| "−–:––".into());
            // One line; on a tall row the key stands above the time.
            let small = |text: String, ink: Color32| {
                ui.painter()
                    .layout_no_wrap(text, crate::theme::small_font(), ink)
            };
            let time_g = small(remaining, tokens.text);
            let mut key_g = small(format!("KEY {key}"), tokens.muted_text);
            if !grid.tall && key_g.size().x + 4.0 + time_g.size().x > PITCH_W {
                key_g = small(key.clone(), tokens.muted_text);
            }
            let key_width = if grid.tall {
                PITCH_W
            } else {
                (PITCH_W - time_g.size().x - 4.0).max(0.0)
            };
            let mut key_job = egui::text::LayoutJob::simple_singleline(
                key_g.job.text.clone(),
                crate::theme::small_font(),
                tokens.muted_text,
            );
            key_job.wrap.max_width = key_width;
            key_job.wrap.max_rows = 1;
            key_job.wrap.break_anywhere = true;
            key_job.break_on_newline = false;
            key_g = ui.painter().layout_job(key_job);
            let info = sync_r.bottom() + spare;
            let key_region = Rect::from_min_size(pos2(pitch_left, info), vec2(key_width, line));
            let key_tip = if let Some(suggestion) =
                deck.track.as_ref().and_then(|track| track.key_suggestion)
            {
                format!(
                    "{}, {suggestion}. Suggested by OxiDJ, not from Rekordbox.",
                    suggestion.camelot().unwrap_or("—")
                )
            } else {
                key
            };
            ui.interact(
                key_region,
                ui.scope_id().with(("deck-key", d)),
                Sense::hover(),
            )
            .on_hover_text(key_tip);
            let time_y = if grid.tall { info + line } else { info };
            ui.painter_at(key_region)
                .galley(pos2(pitch_left, info), key_g, tokens.muted_text);
            let time_x = if grid.tall {
                pitch_left
            } else {
                pitch_right - time_g.size().x
            };
            let time_r = Rect::from_min_size(pos2(time_x, time_y), time_g.size());
            ui.painter().galley(time_r.min, time_g, tokens.text);
            layout.time[d] = Some(time_r);
            // Range button and the live tempo value on the bottom row.
            let range_r = Rect::from_min_max(
                pos2(pitch_right - HEAD_W, bottom - LOOP_H),
                pos2(pitch_right, bottom),
            );
            if deck_button(
                ui,
                range_r,
                &format!("±{range:.0}%"),
                &format!("Deck {letter} tempo range"),
                false,
                true,
                c.outer,
                tokens,
            )
            .on_hover_text("Tempo range of both faders; click to cycle ±6 / ±10 / ±16 %")
            .clicked()
            {
                range_press = true;
            }
            layout.range[d] = Some(range_r);
            let mut tempo = (((deck.speed() - 1.0) * 100.0) as f32 * 10.0).round() / 10.0;
            tempo = tempo.clamp(-range, range);
            // Vertical pitch fader across the full band.
            let mut slider = ui
                .scope(|ui| {
                    crate::track_waveform::slider_look(ui, tokens);
                    ui.visuals_mut().selection.bg_fill = c.outer;
                    // A visible rail: the default rail fill vanishes on the deck tint.
                    let widgets = &mut ui.visuals_mut().widgets;
                    widgets.inactive.bg_fill = tokens.border;
                    widgets.hovered.bg_fill = tokens.border;
                    widgets.active.bg_fill = tokens.border;
                    ui.spacing_mut().slider_width = col.height();
                    ui.spacing_mut().interact_size.y = FADER_W;
                    ui.put(
                        fader_r,
                        egui::Slider::new(&mut tempo, range..=-range)
                            .vertical()
                            .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.5 })
                            .show_value(false)
                            .step_by(0.1),
                    )
                })
                .inner;
            // Hover-wheel takes the fader's 0.1 % step, in both directions,
            // clamped to the Settings range. The response must be marked
            // changed so the fader's normal SYNC release runs.
            let wheel_id = slider.id.with("tempo-wheel-remainder");
            let mut wheel = ui
                .ctx()
                .data(|data| data.get_temp::<f32>(wheel_id).unwrap_or(0.0));
            if !slider.enabled() || !slider.hovered() {
                wheel = 0.0;
            }
            crate::mixer_view::mixer_wheel(ui, &slider, &mut wheel, -1000.0..=1000.0, 0.1);
            let steps = (wheel * 10.0 + wheel.signum() * 0.00001).trunc();
            wheel -= steps * 0.1;
            let adjusted = (tempo + steps * 0.1).clamp(-range, range);
            if (adjusted >= range && wheel > 0.0) || (adjusted <= -range && wheel < 0.0) {
                wheel = 0.0;
            }
            ui.ctx().data_mut(|data| data.insert_temp(wheel_id, wheel));
            if adjusted != tempo {
                tempo = adjusted;
                slider.mark_changed();
            }
            slider.widget_info(|| {
                egui::WidgetInfo::slider(true, f64::from(tempo), format!("Deck {letter} tempo"))
            });
            // The reversed rail preserves CDJ direction (down = faster).
            // egui 0.37 reports reversed range endpoints verbatim to AccessKit;
            // expose numeric bounds and actions in value order instead.
            ui.ctx().accesskit_node_builder(slider.id, |node| {
                use egui::accesskit::Action;
                node.set_min_numeric_value(f64::from(-range));
                node.set_max_numeric_value(f64::from(range));
                node.remove_action(Action::Increment);
                node.remove_action(Action::Decrement);
                if tempo < range {
                    node.add_action(Action::Increment);
                }
                if tempo > -range {
                    node.add_action(Action::Decrement);
                }
            });
            let slider = slider.on_hover_text(format!(
                "Deck {letter} tempo (±{range:.0} %, Settings → Decks); double-click resets"
            ));
            let reset = reset_clicked(&slider);
            if reset {
                tempo = 0.0;
            }
            if slider.changed() || reset {
                // Moving the fader takes the tempo back from SYNC.
                deck.sync_off(range);
                deck.tempo_pct = tempo;
            } else if !deck.sync {
                // A narrower Settings range clamps the fader.
                deck.tempo_pct = deck.tempo_pct.clamp(-range, range);
            }
            // A true minus is as wide as the plus: the digits stay in place.
            let value = format!("{:+.1}%", ((deck.speed() - 1.0) * 100.0) as f32);
            let value = ui.painter().layout_no_wrap(
                value.replace('-', "−"),
                crate::theme::small_font(),
                tokens.text,
            );
            let at = pos2(pitch_left, range_r.center().y - value.size().y / 2.0);
            ui.painter().galley(at, value, tokens.text);
            layout.tempo[d] = Some(fader_r);
        }
        if let Some((d, p)) = edit_pad {
            self.open_cue_editor(d, p);
        }
        if let Some((d, action)) = grid_press {
            self.edit_deck_grid(d, action);
            ui.ctx().request_repaint();
        }
        if range_press {
            self.settings.tempo_range = match self.settings.tempo_range {
                TempoRange::Six => TempoRange::Ten,
                TempoRange::Ten => TempoRange::Sixteen,
                TempoRange::Sixteen => TempoRange::Six,
            };
        }
        if let Some(d) = sync_press {
            self.decks.press_sync(d);
        }
        if let Some(deck) = load {
            self.load_selected(deck);
        }
    }

    /// Deck `d`'s full-track overview: seek by click/drag, played part
    /// dimmed, detail-window box, cues and loops.
    #[allow(clippy::too_many_arguments)]
    fn overview(
        &mut self,
        ui: &mut Ui,
        d: usize,
        rect: Rect,
        tokens: ColorTokens,
        c: DeckColours,
        layout: &DeckLayout,
        scale: Option<crate::overview_scale::SharedScale>,
    ) {
        let letter = DECKS[d];
        let response = ui.interact(
            rect,
            ui.scope_id().with(("deck-overview", d)),
            Sense::click_and_drag(),
        );
        let deck = &mut self.decks.decks[d];
        let duration = deck.duration();
        let inner = Rect::from_min_max(pos2(rect.left() + OVERVIEW_INSET, rect.top()), rect.max);
        response.widget_info(|| {
            egui::WidgetInfo::slider(
                deck.track.is_some(),
                deck.position_ms / 1000.0,
                format!("Deck {letter} overview: click or drag to seek"),
            )
        });
        let span = deck.overview_span();
        // The mapping is frozen at the press: the seek itself rescales the
        // strip, so a held pointer must keep resolving against the scale it
        // pressed on instead of chasing the moving needle.
        let grab_id = ui.scope_id().with(("deck-overview-grab", d));
        type Grab = Option<(
            crate::overview_scale::SharedScale,
            crate::overview_scale::DeckSpan,
        )>;
        let down = response.is_pointer_button_down_on() || response.dragged() || response.clicked();
        if down {
            if let (Some(span), Some(scale)) = (span, scale) {
                let (scale, span) = ui
                    .data_mut(|m| {
                        *m.get_temp_mut_or_insert_with::<Grab>(grab_id, || Some((scale, span)))
                    })
                    .unwrap_or((scale, span));
                if let Some(p) = response.interact_pointer_pos() {
                    deck.seek(scale.ms_at(&span, p.x));
                }
            }
        } else {
            ui.data_mut(|m| m.remove_temp::<Grab>(grab_id));
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, tokens.background);
        painter.rect_filled(rect, 0.0, c.wash);
        // Track-time window this strip shows: equal x = equal playback time.
        let window = match (span, scale) {
            (Some(span), Some(scale)) => scale.window(&span),
            _ => (0.0, duration.max(1.0)),
        };
        if let Some(track) = &deck.track {
            let mid = inner.center().y.round();
            let up = Rect::from_min_max(inner.min, pos2(inner.right(), mid));
            let down = Rect::from_min_max(pos2(inner.left(), mid), inner.max);
            match &track.peaks {
                Some(peaks) => {
                    // W12: time-compressed mean envelope, per-track auto-gain.
                    let gain = overview_gain(
                        peaks,
                        (0.0, duration.max(1.0)),
                        up.width(),
                        self.settings.auto_gain,
                    );
                    let phrase = alpha(tokens.text, 110);
                    for (k, (half, is_up)) in [(up, true), (down, false)].into_iter().enumerate() {
                        paint_meshes(
                            ui,
                            &painter,
                            ui.scope_id().with(("deck-overview-mesh", d, k)),
                            |layers, lines| {
                                build_half(
                                    peaks,
                                    window,
                                    gain,
                                    half,
                                    is_up,
                                    c,
                                    FRINGE,
                                    Envelope::Mean,
                                    layers,
                                );
                                lines.vertices.clear();
                                lines.indices.clear();
                                if let (0, Some(grid)) = (k, track.beat_grid()) {
                                    phrase_lines(grid, window, inner, phrase, lines);
                                }
                            },
                        );
                    }
                }
                None => {
                    time_grid(
                        &painter,
                        inner,
                        window,
                        duration,
                        c,
                        tokens.muted_text,
                        15_000.0,
                        true,
                    );
                    let g = painter.layout_no_wrap(
                        NOT_READY.into(),
                        crate::theme::small_font(),
                        tokens.muted_text,
                    );
                    painter.galley(
                        pos2(
                            inner.center().x - g.size().x / 2.0,
                            inner.bottom() - g.size().y - 1.0,
                        ),
                        g,
                        tokens.muted_text,
                    );
                }
            }
            let x = x_at(deck.position_ms, window, inner).clamp(inner.left(), inner.right());
            // Played part dimmed (from the track start, which may lie right
            // of the strip edge when the other deck has played longer).
            let start_x = x_at(0.0, window, inner).clamp(inner.left(), x);
            painter.rect_filled(
                Rect::from_min_max(pos2(start_x, inner.top()), pos2(x, inner.bottom())),
                0.0,
                alpha(tokens.background, 150),
            );
            // Cues over the dimming so played markers stay readable.
            paint_cues(
                &painter,
                inner,
                window,
                deck,
                true,
                OVERVIEW_FLAG,
                false,
                tokens.error,
                tokens.text,
            );
            if let Some(label) = response
                .hover_pos()
                .and_then(|p| cue_label_at(deck, window, inner, p.x))
            {
                response.clone().on_hover_text_at_pointer(label);
            }
            if let Some((a, b)) = layout.windows[d] {
                let (x0, x1) = (
                    x_at(a, window, inner).max(inner.left()),
                    x_at(b, window, inner).min(inner.right()),
                );
                if x1 > x0 {
                    let r = Rect::from_x_y_ranges(
                        x0..=x1.max(x0 + 2.0).min(inner.right()),
                        inner.y_range(),
                    );
                    painter.rect_stroke(
                        r,
                        1.0,
                        Stroke::new(1.0_f32, tokens.focus),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let px = x.clamp(inner.left(), inner.right() - 2.0);
            painter.rect_filled(
                Rect::from_min_max(pos2(px, inner.top()), pos2(px + 2.0, inner.bottom())),
                0.0,
                tokens.error,
            );
        } else {
            let g = painter.layout_no_wrap(
                format!("Deck {letter} · empty"),
                crate::theme::small_font(),
                tokens.muted_text,
            );
            painter.galley(
                inner.left_center() + vec2(8.0, -g.size().y / 2.0),
                g,
                tokens.muted_text,
            );
        }
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(RAIL, rect.height())),
            0.0,
            c.outer,
        );
        chip(
            &painter,
            Rect::from_center_size(
                pos2(rect.left() + RAIL + 11.0, rect.center().y),
                vec2(18.0, 18.0),
            ),
            letter,
            c,
        );
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(2.0_f32, tokens.focus),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// A strip button painted at `rect` (exact size, centred label): `active`
/// fills it with `accent`; native click/keyboard response and AccessKit name.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deck_button(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    name: &str,
    active: bool,
    enabled: bool,
    accent: Color32,
    tokens: ColorTokens,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.scope_id().with(("deck-button", name)), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, name));
    let painter = ui.painter_at(rect);
    let ink = crate::components::button_plate(&painter, &response, active, enabled, accent, tokens);
    let g = painter.layout_no_wrap(text.to_owned(), crate::theme::small_font(), ink);
    painter.galley(rect.center() - g.size() / 2.0, g, ink);
    response
}

/// A strip button with a Lucide `icon` instead of a label. The icon is drawn
/// in `idle_ink` when idle and enabled, muted when disabled and in the
/// contrasting ink when `active` fills the button with `accent`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    name: &str,
    active: bool,
    enabled: bool,
    accent: Color32,
    idle_ink: Color32,
    tokens: ColorTokens,
) -> egui::Response {
    let response = deck_button(ui, rect, "", name, active, enabled, accent, tokens);
    let ink = if active {
        crate::theme::ink_on(accent)
    } else if enabled {
        idle_ink
    } else {
        tokens.muted_text
    };
    let side = (rect.width().min(rect.height()) - 8.0).max(crate::theme::ICON_SIZE - 2.0);
    crate::icons::paint(
        &ui.painter_at(rect),
        icon,
        Rect::from_center_size(rect.center(), vec2(side, side)),
        ink,
    );
    response
}

/// A double click on a fader (egui's `Slider` senses drags only, so its
/// own `double_clicked()` never fires).
pub(crate) fn reset_clicked(slider: &egui::Response) -> bool {
    slider.hovered()
        && slider.ctx.input(|i| {
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary)
        })
}

/// A hot-cue pad: filled with its colour when set, outlined when empty.
#[allow(clippy::too_many_arguments)]
fn pad_button(
    ui: &mut Ui,
    rect: Rect,
    deck: usize,
    n: usize,
    set: bool,
    colour: Color32,
    enabled: bool,
    name: &str,
    pad_name: Option<&str>,
    tokens: ColorTokens,
) -> egui::Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("pad", deck, n)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, set, name));
    let painter = ui.painter_at(rect);
    let (fill, ink) = if set {
        (colour, crate::theme::ink_on(colour))
    } else if enabled {
        (tokens.surface, tokens.text)
    } else {
        (tokens.surface, tokens.muted_text)
    };
    painter.rect_filled(rect.shrink(0.5), crate::theme::RADIUS, fill);
    painter.rect_stroke(
        rect.shrink(0.5),
        crate::theme::RADIUS,
        Stroke::new(1.0_f32, alpha(colour, if set { 255 } else { 170 })),
        egui::StrokeKind::Inside,
    );
    if response.hovered() || response.has_focus() {
        painter.rect_stroke(
            rect,
            crate::theme::RADIUS,
            Stroke::new(
                if response.has_focus() { 2.0_f32 } else { 1.0 },
                tokens.focus,
            ),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(name) = pad_name.filter(|_| rect.height() >= 30.0) {
        // Reserve the entire second line for the name at normal pad sizes.
        // The loop glyph owns the top right; the number stays top left.
        let number = painter.layout_no_wrap(n.to_string(), FontId::proportional(9.0), ink);
        painter.galley(rect.left_top() + vec2(3.0, 2.0), number, ink);
        let label = cue_text(
            &painter,
            name.to_owned(),
            rect.width() - 4.0,
            FontId::proportional(10.0),
            ink,
        );
        let lower = Rect::from_min_max(
            rect.left_top() + vec2(2.0, 14.0),
            rect.right_bottom() - vec2(2.0, 2.0),
        );
        painter.galley(lower.center() - label.size() / 2.0, label, ink);
        return response;
    }
    let g = painter.layout_no_wrap(n.to_string(), crate::theme::small_font(), ink);
    painter.galley(rect.center() - g.size() / 2.0, g, ink);
    response
}

/// Deck letters loaded with track `id` (table badges).
pub(crate) fn badges(loaded: [Option<u64>; 2], id: u64) -> [bool; 2] {
    loaded.map(|l| l == Some(id))
}
