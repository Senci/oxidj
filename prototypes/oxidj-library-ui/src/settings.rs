//! M8/D0: the typed, persisted [`Settings`] model and the Settings window
//! (Ctrl+, or the toolbar gear).
//!
//! Settings persist through eframe storage under one string key as
//! `name=value` pairs; a missing, unknown or invalid value falls back to that
//! field's default, so old or corrupt storage never breaks start-up. The
//! theme mode is not duplicated here: the Appearance group edits the existing
//! persisted [`ThemeMode`] (key `ui_theme`), which keeps old stores valid.
//!
//! Wired today: theme, waveform style, smooth, beat/bar lines, default zoom.
//! Auto-gain and the Decks group are stored for the D1+ deck view only.

use crate::LibraryApp;
use crate::components::{segmented_row, toggle_row};
use crate::theme::{self, ThemeMode};
use crate::waveform_view::Style;
use eframe::egui;
use oxidj_audio::Curve;

const SETTINGS_KEY: &str = "ui_settings";
/// Default-zoom choices in bars (seconds = 2 × bars without a beat grid).
pub const ZOOM_BARS: [usize; 4] = [1, 2, 4, 8];
/// Window title (also its AccessKit name).
pub const WINDOW_TITLE: &str = "Settings";
/// Read-only shortcut list shown in the Keyboard group.
pub const SHORTCUTS: [(&str, &str); 30] = [
    ("Ctrl+O", "Add music"),
    ("Ctrl+F", "Search (Enter selects the first result)"),
    ("Ctrl+M", "Show or hide songs that fit the deck"),
    ("↑ ↓ Home End", "Move through the tracks (Shift extends)"),
    ("Ctrl+A", "Select all tracks shown"),
    ("Enter", "Load the track on a free deck (or double-click)"),
    ("A / B", "Load the selected track to deck A / B"),
    ("Alt+↑ ↓", "Move the track in its playlist"),
    ("Delete", "Remove from the playlist"),
    ("F2", "Rename the playlist"),
    ("Ctrl+Z", "Undo a hot-cue clear or the last playlist edit"),
    ("Space", "Play or pause the active deck"),
    (
        "Tab",
        "Switch the active deck (Shift+Tab enters the controls)",
    ),
    ("Q / P", "Cue deck A / deck B (standard mode)"),
    ("Z X / N M", "Cue, play deck A / B (Simple DJ keys)"),
    ("1 – 8", "Hot-cue pads of the active deck"),
    (
        "Shift+1 – 8 / Shift-click",
        "Clear a local hot cue (Ctrl+Z restores; imported cues are read-only)",
    ),
    ("+ / −, wheel", "Zoom the deck waveform (1–8 bars)"),
    ("Ctrl+B", "Show or hide Library"),
    ("Ctrl+I", "Show or hide Details"),
    ("Ctrl+D", "Show or hide Decks"),
    ("Ctrl+Shift+1 – 4", "Show or hide a deck section"),
    ("Ctrl+Shift+5", "Show or hide the crossfader"),
    ("Ctrl+Alt+1 / 2", "Tokyo Night / Tokyo Day theme"),
    ("Ctrl+Alt+3", "Custom theme"),
    ("Ctrl+,", "Open or close Settings"),
    ("Esc", "Close a dialog, a menu or Settings"),
    ("F1", "This overview"),
    ("F5", "Reload the library"),
    ("Tab, Space", "In dialogs and menus: next control, press it"),
];

/// Deck colour palette preset (D1 reads it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckPalette {
    /// A warm (amber/orange), B cool (blue/cyan).
    #[default]
    WarmCool,
    /// Classic cyan A / purple B.
    Classic,
}

/// Deck panel look: Club standard (tight corners) or OxiDJ (rounded).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckTheme {
    #[default]
    Club,
    OxiDj,
}

impl DeckTheme {
    /// Corner radius of the deck panels and the mixer outline.
    pub fn radius(self) -> f32 {
        match self {
            Self::Club => 3.0,
            Self::OxiDj => 8.0,
        }
    }
}

/// How the deck area is arranged (v19): B waveforms on top, decks with the
/// mixer between them below (default); A the same rows swapped; C waveforms
/// on top, decks with the mixer docked right; D mixer beside the waveforms,
/// both decks in a row below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckArrangement {
    #[default]
    B,
    A,
    C,
    D,
}

/// Where the playhead sits in the deck waveform (D1 reads it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playhead {
    #[default]
    Centre,
    LeftThird,
}

/// Tempo fader range in ± percent (D1 reads it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TempoRange {
    Six,
    #[default]
    Ten,
    Sixteen,
}

/// Number of track-table columns.
pub const COLUMNS: usize = 12;

/// Stable column IDs (see `table::LABELS`), visibility and widths in logical
/// points, persisted separately for the library and for playlists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableColumns {
    pub order: [u8; COLUMNS],
    pub visible: [bool; COLUMNS],
    pub widths: [u16; COLUMNS],
}

impl Default for TableColumns {
    fn default() -> Self {
        // Title, artist, BPM, key and duration first: what a DJ picks by.
        let shown = [0, 1, 3, 4, 5, 2, 6];
        Self {
            order: [0, 1, 3, 4, 5, 2, 6, 8, 7, 9, 10, 11],
            visible: std::array::from_fn(|i| shown.contains(&i)),
            widths: [210, 140, 150, 68, 56, 80, 100, 172, 160, 220, 104, 52],
        }
    }
}

impl TableColumns {
    fn encode(self) -> String {
        self.order
            .iter()
            .map(|&i| {
                format!(
                    "{}:{}:{}",
                    i,
                    u8::from(self.visible[i as usize]),
                    self.widths[i as usize]
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn entries(raw: &str, count: usize) -> Option<Vec<(usize, bool, u16)>> {
        let mut seen = vec![false; count];
        let entries = raw
            .split(',')
            .map(|entry| {
                let mut values = entry.split(':');
                let i = values.next()?.parse::<usize>().ok()?;
                let visible = parse_bool(values.next()?)?;
                let width = values.next()?.parse::<u16>().ok()?;
                let fresh = !std::mem::replace(seen.get_mut(i)?, true);
                (fresh && values.next().is_none() && (24..=2000).contains(&width))
                    .then_some((i, visible, width))
            })
            .collect::<Option<Vec<_>>>()?;
        (entries.len() == count && entries.iter().any(|e| e.1)).then_some(entries)
    }

    fn decode(raw: &str) -> Option<Self> {
        let entries = Self::entries(raw, COLUMNS)?;
        Some(Self::default().with(&entries))
    }

    /// Put `entries` first, in their order, with their visibility and widths.
    fn with(mut self, entries: &[(usize, bool, u16)]) -> Self {
        let mut order: Vec<u8> = entries.iter().map(|e| e.0 as u8).collect();
        order.extend(
            self.order
                .iter()
                .filter(|i| !entries.iter().any(|e| e.0 as u8 == **i)),
        );
        self.order.copy_from_slice(&order);
        for &(i, visible, width) in entries {
            self.visible[i] = visible;
            self.widths[i] = width;
        }
        self
    }

    /// Layouts saved before v28 had six columns. `ids` maps them to today's
    /// columns; `untouched` is the old default, which becomes the new one.
    /// Title, artist, BPM and key did not exist in the library table, so they
    /// stay in front of a customised layout.
    fn migrate(raw: &str, untouched: &str, ids: [usize; 6]) -> Option<Self> {
        if raw.trim() == untouched {
            return Some(Self::default());
        }
        let old = Self::entries(raw, 6)?;
        let default = Self::default();
        let mut entries: Vec<_> = [0, 1, 3, 4]
            .into_iter()
            .filter(|i| !ids.contains(i))
            .map(|i| (i, true, default.widths[i]))
            .collect();
        entries.extend(old.into_iter().map(|(i, v, w)| (ids[i], v, w)));
        let mut columns = default.with(&entries);
        for i in 0..COLUMNS {
            columns.visible[i] &= entries.iter().any(|e| e.0 == i);
        }
        Some(columns)
    }
}

/// Every user-configurable option except the theme (see the module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub catalog_columns: TableColumns,
    pub playlist_columns: TableColumns,
    pub waveform_style: Style,
    /// Anti-aliased waveform edges.
    pub smooth: bool,
    /// Per-track display auto-gain (stored; D1).
    pub auto_gain: bool,
    /// Beat and bar lines over the detail waveform.
    pub beat_lines: bool,
    /// Detail window length in bars, one of [`ZOOM_BARS`].
    pub zoom_bars: usize,
    pub deck_palette: DeckPalette,
    pub playhead: Playhead,
    /// Phase offset readout between the decks (stored; D1).
    pub show_phase: bool,
    pub tempo_range: TempoRange,
    /// D1 deck-area sections (collapsible; the mixer is hidden by default).
    pub sections: DeckSections,
    /// D4: the crossfader inside the mixer is shown (and in the path).
    pub crossfader: bool,
    /// D4 crossfader curve.
    pub xfader_curve: Curve,
    /// Deck album artwork: show the artwork (or vinyl placeholder) in the
    /// deck control strip, so it hides with the strip. Off = no artwork and
    /// no placeholder.
    pub show_artwork: bool,
    /// Pixel/cache memory budget in MiB, including the deck texture allowance.
    pub artwork_cache_mib: u32,
    /// Opt-in compact Rekordbox-inspired transport pairs.
    pub simple_dj_keys: bool,
    /// Mixer v2 layout preferences.
    pub mixer: MixerPrefs,
    /// Layout B: deck panel look.
    pub deck_theme: DeckTheme,
    /// Layout B: the track title / time lines in each deck panel.
    pub show_meta: bool,
    /// Layout B: deck B puts its pitch fader nearest the mixer.
    pub mirror_b: bool,
    /// Deck area arrangement (B default).
    pub arrangement: DeckArrangement,
    /// Enable the master peak limiter.
    pub limiter: bool,
    /// None inherits the environment; Some(None) requests the host default.
    pub audio_buffer: Option<Option<u32>>,
    /// None inherits the environment; Some selects an exact host and device ID.
    pub audio_device: Option<(String, String)>,
}

/// Persisted Settings window rectangle (whole points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowGeom {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Smallest Settings window; content scrolls below its natural size.
pub(crate) const WINDOW_MIN_SIZE: egui::Vec2 = egui::vec2(360.0, 240.0);
/// Settings tabs, in [`SettingsUi::tab`] order.
const TAB_NAMES: [&str; 5] = ["Appearance", "Layout", "Waveform", "Keyboard", "Audio"];
/// Room the five tabs need side by side.
const TAB_ROW_WIDTH: f32 = 380.0;
/// Output buffer choices: environment, host default, or a fixed size.
const BUFFERS: [(&str, Option<Option<u32>>); 8] = [
    ("Environment", None),
    ("Host default", Some(None)),
    ("64 frames", Some(Some(64))),
    ("128 frames", Some(Some(128))),
    ("256 frames", Some(Some(256))),
    ("512 frames", Some(Some(512))),
    ("1024 frames", Some(Some(1024))),
    ("2048 frames", Some(Some(2048))),
];
/// Default Settings window width (fits the widest row, so tabs keep it).
const WINDOW_DEFAULT_WIDTH: f32 = 520.0;
/// Gap kept between the window and the screen edge.
const WINDOW_MARGIN: f32 = 8.0;

const WINDOW_KEY: &str = "settings_window";

impl WindowGeom {
    /// `x,y,w,h`; absent or invalid storage means the centred default.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Option<Self> {
        Self::decode(&storage?.get_string(WINDOW_KEY)?)
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(WINDOW_KEY, self.encode());
    }

    pub(crate) fn encode(&self) -> String {
        format!("{},{},{},{}", self.x, self.y, self.w, self.h)
    }

    pub(crate) fn decode(raw: &str) -> Option<Self> {
        let n: Vec<i32> = raw
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        match n[..] {
            [x, y, w, h] if (1..=20_000).contains(&w) && (1..=20_000).contains(&h) => {
                Some(Self { x, y, w, h })
            }
            _ => None,
        }
    }

    fn from_rect(r: egui::Rect) -> Self {
        Self {
            x: r.min.x.round() as i32,
            y: r.min.y.round() as i32,
            w: r.width().round() as i32,
            h: r.height().round() as i32,
        }
    }

    /// Size and position fitted to `screen`: never below the minimum (unless
    /// the screen is smaller), never larger than the screen, fully on it.
    pub(crate) fn clamped(self, screen: egui::Rect) -> egui::Rect {
        let avail =
            (screen.size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN)).max(egui::Vec2::splat(1.0));
        let size = egui::vec2(self.w as f32, self.h as f32)
            .max(WINDOW_MIN_SIZE.min(avail))
            .min(avail);
        let lo = screen.min + egui::Vec2::splat(WINDOW_MARGIN);
        let hi = (screen.max - egui::Vec2::splat(WINDOW_MARGIN) - size).max(lo);
        let min = egui::pos2(
            (self.x as f32).clamp(lo.x, hi.x),
            (self.y as f32).clamp(lo.y, hi.y),
        );
        egui::Rect::from_min_size(min, size)
    }
}

/// Mixer width as a share of the screen width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerDensity {
    Ultra,
    Compact,
    Roomy,
}

impl MixerDensity {
    /// Share of the screen width the mixer block takes (about 9.5 / 11 / 14 %).
    pub fn share(self) -> f32 {
        match self {
            Self::Ultra => 0.095,
            Self::Compact => 0.11,
            Self::Roomy => 0.14,
        }
    }
}

/// Mixer v2 preferences (persisted; all in Settings, Layout tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerPrefs {
    pub density: MixerDensity,
    /// Show the A / B channel labels.
    pub ab_labels: bool,
    /// Show the input selectors.
    pub inputs: bool,
    /// Knobs in an outer column beside the faders (default) instead of above.
    pub knobs_outside: bool,
    /// Where the master / cue-mix / cue-volume controls sit.
    pub monitor: MonitorPlacement,
}

/// Placement of the master and cue controls (Settings > Layout).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorPlacement {
    TopBar,
    Above,
    Below,
    Beside,
}

pub(crate) const MONITORS: [(MonitorPlacement, &str); 4] = [
    (MonitorPlacement::TopBar, "top"),
    (MonitorPlacement::Above, "above"),
    (MonitorPlacement::Below, "below"),
    (MonitorPlacement::Beside, "beside"),
];

impl Default for MixerPrefs {
    fn default() -> Self {
        Self {
            density: MixerDensity::Compact,
            ab_labels: false,
            inputs: false,
            knobs_outside: true,
            monitor: MonitorPlacement::TopBar,
        }
    }
}

/// Which optional deck-area sections are expanded (D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckSections {
    pub detail: bool,
    pub overviews: bool,
    pub strip: bool,
    pub mixer: bool,
}

impl Default for DeckSections {
    fn default() -> Self {
        Self {
            detail: true,
            overviews: true,
            strip: true,
            mixer: false,
        }
    }
}

impl DeckSections {
    /// Section names in display order (tooltips, AccessKit, Settings).
    pub const NAMES: [&'static str; 4] = [
        "Detail waveform",
        "Overviews",
        "Control strip",
        "Mixer / crossfader",
    ];
    const KEYS: [&'static str; 4] = ["sec_detail", "sec_overviews", "sec_strip", "sec_mixer"];

    pub fn get(self, index: usize) -> bool {
        [self.detail, self.overviews, self.strip, self.mixer][index]
    }

    pub fn get_mut(&mut self, index: usize) -> &mut bool {
        match index {
            0 => &mut self.detail,
            1 => &mut self.overviews,
            2 => &mut self.strip,
            _ => &mut self.mixer,
        }
    }

    /// The combination with bit `i` = section `i` expanded (tests).
    #[cfg(test)]
    pub fn from_bits(bits: u8) -> Self {
        let mut s = Self::default();
        for i in 0..4 {
            *s.get_mut(i) = bits & (1 << i) != 0;
        }
        s
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            catalog_columns: TableColumns::default(),
            playlist_columns: TableColumns::default(),
            waveform_style: Style::Mono,
            smooth: true,
            auto_gain: true,
            beat_lines: true,
            zoom_bars: 4,
            deck_palette: DeckPalette::Classic,
            playhead: Playhead::LeftThird,
            show_phase: true,
            tempo_range: TempoRange::Ten,
            sections: DeckSections::default(),
            crossfader: true,
            xfader_curve: Curve::Smooth,
            show_artwork: true,
            artwork_cache_mib: 100,
            simple_dj_keys: false,
            mixer: MixerPrefs::default(),
            deck_theme: DeckTheme::Club,
            show_meta: true,
            mirror_b: false,
            arrangement: DeckArrangement::B,
            limiter: true,
            audio_buffer: None,
            audio_device: None,
        }
    }
}

const STYLES: [(Style, &str); 3] = [
    (Style::Mono, "mono"),
    (Style::ThreeBand, "3-band"),
    (Style::Rgb, "rgb"),
];
const PALETTES: [(DeckPalette, &str); 2] = [
    (DeckPalette::WarmCool, "warm-cool"),
    (DeckPalette::Classic, "classic"),
];
const PLAYHEADS: [(Playhead, &str); 2] = [
    (Playhead::Centre, "centre"),
    (Playhead::LeftThird, "left-third"),
];
const TEMPOS: [(TempoRange, &str); 3] = [
    (TempoRange::Six, "6"),
    (TempoRange::Ten, "10"),
    (TempoRange::Sixteen, "16"),
];
const DECK_THEMES: [(DeckTheme, &str); 2] =
    [(DeckTheme::Club, "club"), (DeckTheme::OxiDj, "oxidj")];
const ARRANGEMENTS: [(DeckArrangement, &str); 4] = [
    (DeckArrangement::B, "b"),
    (DeckArrangement::A, "a"),
    (DeckArrangement::C, "c"),
    (DeckArrangement::D, "d"),
];
const DENSITIES: [(MixerDensity, &str); 3] = [
    (MixerDensity::Ultra, "ultra"),
    (MixerDensity::Compact, "compact"),
    (MixerDensity::Roomy, "roomy"),
];
const CURVES: [(Curve, &str); 3] = [
    (Curve::Smooth, "smooth"),
    (Curve::Sharp, "sharp"),
    (Curve::Cut, "cut"),
];

fn name_of<T: PartialEq + Copy>(table: &[(T, &'static str)], value: T) -> &'static str {
    table
        .iter()
        .find(|(v, _)| *v == value)
        .map_or("", |(_, n)| n)
}

fn parse_in<T: Copy>(table: &[(T, &str)], raw: &str) -> Option<T> {
    table.iter().find(|(_, n)| *n == raw).map(|(v, _)| *v)
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

impl Settings {
    /// `name=value;…` (stable names, independent of labels).
    pub fn encode(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let sections: String = (0..4)
            .map(|i| format!(";{}={}", DeckSections::KEYS[i], b(self.sections.get(i))))
            .collect();
        format!(
            "style={};smooth={};auto_gain={};beat_lines={};zoom={};deck_palette={};playhead={};phase={};tempo={};sec_xfader={};xf_curve={};artwork={};artwork_mib={};simple_keys={};mixer_density={};mixer_ab={};mixer_input={};mixer_outer={};mixer_monitor={};deck_theme={};deck_meta={};mirror_b={};arrangement={}",
            name_of(&STYLES, self.waveform_style),
            b(self.smooth),
            b(self.auto_gain),
            b(self.beat_lines),
            self.zoom_bars,
            name_of(&PALETTES, self.deck_palette),
            name_of(&PLAYHEADS, self.playhead),
            b(self.show_phase),
            name_of(&TEMPOS, self.tempo_range),
            b(self.crossfader),
            name_of(&CURVES, self.xfader_curve),
            b(self.show_artwork),
            self.artwork_cache_mib,
            b(self.simple_dj_keys),
            name_of(&DENSITIES, self.mixer.density),
            b(self.mixer.ab_labels),
            b(self.mixer.inputs),
            b(self.mixer.knobs_outside),
            name_of(&MONITORS, self.mixer.monitor),
            name_of(&DECK_THEMES, self.deck_theme),
            b(self.show_meta),
            b(self.mirror_b),
            name_of(&ARRANGEMENTS, self.arrangement),
        ) + &sections
            + &format!(
                ";columns_library={};columns_playlist={}",
                self.catalog_columns.encode(),
                self.playlist_columns.encode()
            )
            + &format!(";limiter={}", b(self.limiter))
            + &self
                .audio_device
                .as_ref()
                .map(|(host, id)| format!(";audio_device={}:{}", hex_encode(host), hex_encode(id)))
                .unwrap_or_default()
            + &self
                .audio_buffer
                .map(|buffer| {
                    format!(
                        ";audio_buffer={}",
                        buffer.map_or_else(|| "host".to_owned(), |n| n.to_string())
                    )
                })
                .unwrap_or_default()
    }

    /// Never fails: unknown names are ignored and an invalid value keeps
    /// that field's default.
    pub fn decode(raw: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in raw.split(';').filter_map(|pair| pair.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "columns_library" => {
                    s.catalog_columns = TableColumns::decode(value).unwrap_or(s.catalog_columns)
                }
                "columns_catalog" => {
                    let old = "0:1:90,1:1:52,2:1:220,3:1:160,4:1:90,5:1:172";
                    s.catalog_columns = TableColumns::migrate(value, old, [10, 11, 9, 8, 5, 7])
                        .unwrap_or(s.catalog_columns)
                }
                "columns_playlist" => {
                    let old = "0:1:240,1:1:165,2:1:140,3:1:90,4:1:90,5:1:100";
                    s.playlist_columns = TableColumns::decode(value)
                        .or_else(|| TableColumns::migrate(value, old, [0, 1, 2, 3, 4, 5]))
                        .unwrap_or(s.playlist_columns)
                }
                "mixer_density" => {
                    s.mixer.density = parse_in(&DENSITIES, value).unwrap_or(s.mixer.density)
                }
                "deck_theme" => {
                    s.deck_theme = parse_in(&DECK_THEMES, value).unwrap_or(s.deck_theme)
                }
                "deck_meta" => s.show_meta = parse_bool(value).unwrap_or(s.show_meta),
                "arrangement" => {
                    s.arrangement = parse_in(&ARRANGEMENTS, value).unwrap_or(s.arrangement)
                }
                "mirror_b" => s.mirror_b = parse_bool(value).unwrap_or(s.mirror_b),
                "limiter" => s.limiter = parse_bool(value).unwrap_or(s.limiter),
                "audio_device" => {
                    s.audio_device = value
                        .split_once(':')
                        .and_then(|(h, d)| Some((hex_decode(h)?, hex_decode(d)?)))
                        .filter(|(h, d)| !h.is_empty() && !d.is_empty());
                }
                "audio_buffer" => {
                    s.audio_buffer = if value == "host" {
                        Some(None)
                    } else {
                        value
                            .parse::<u32>()
                            .ok()
                            .filter(|n| (64..=2048).contains(n))
                            .map(Some)
                    };
                }
                "mixer_ab" => s.mixer.ab_labels = parse_bool(value).unwrap_or(s.mixer.ab_labels),
                "mixer_input" => s.mixer.inputs = parse_bool(value).unwrap_or(s.mixer.inputs),
                "mixer_outer" => {
                    s.mixer.knobs_outside = parse_bool(value).unwrap_or(s.mixer.knobs_outside)
                }
                "mixer_monitor" => {
                    s.mixer.monitor = parse_in(&MONITORS, value).unwrap_or(s.mixer.monitor)
                }
                "simple_keys" => s.simple_dj_keys = parse_bool(value).unwrap_or(s.simple_dj_keys),
                "style" => s.waveform_style = parse_in(&STYLES, value).unwrap_or(s.waveform_style),
                "smooth" => s.smooth = parse_bool(value).unwrap_or(s.smooth),
                "auto_gain" => s.auto_gain = parse_bool(value).unwrap_or(s.auto_gain),
                "beat_lines" => s.beat_lines = parse_bool(value).unwrap_or(s.beat_lines),
                "zoom" => {
                    s.zoom_bars = value
                        .parse()
                        .ok()
                        .filter(|z| ZOOM_BARS.contains(z))
                        .unwrap_or(s.zoom_bars)
                }
                "deck_palette" => {
                    s.deck_palette = parse_in(&PALETTES, value).unwrap_or(s.deck_palette)
                }
                "playhead" => s.playhead = parse_in(&PLAYHEADS, value).unwrap_or(s.playhead),
                "phase" => s.show_phase = parse_bool(value).unwrap_or(s.show_phase),
                "tempo" => s.tempo_range = parse_in(&TEMPOS, value).unwrap_or(s.tempo_range),
                "sec_xfader" => s.crossfader = parse_bool(value).unwrap_or(s.crossfader),
                "xf_curve" => s.xfader_curve = parse_in(&CURVES, value).unwrap_or(s.xfader_curve),
                "artwork" => s.show_artwork = parse_bool(value).unwrap_or(s.show_artwork),
                "artwork_mib" => {
                    s.artwork_cache_mib = value
                        .parse::<u32>()
                        .ok()
                        .filter(|v| (1..=1024).contains(v))
                        .unwrap_or(s.artwork_cache_mib)
                }
                other => {
                    if let Some(i) = DeckSections::KEYS.iter().position(|k| *k == other) {
                        let slot = s.sections.get_mut(i);
                        *slot = parse_bool(value).unwrap_or(*slot);
                    }
                }
            }
        }
        s
    }

    /// Restore from eframe storage (defaults when absent).
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        storage
            .and_then(|s| s.get_string(SETTINGS_KEY))
            .map_or_else(Self::default, |raw| Self::decode(&raw))
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(SETTINGS_KEY, self.encode());
    }
}

fn hex_encode(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in value.as_bytes() {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn hex_decode(value: &str) -> Option<String> {
    if !value.len().is_multiple_of(2) || !value.is_ascii() {
        return None;
    }
    let bytes = value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

impl Settings {
    pub(crate) fn output_config(
        &self,
        mut config: oxidj_audio::OutputConfig,
    ) -> oxidj_audio::OutputConfig {
        if let Some((host, device)) = &self.audio_device {
            if config.implicit_device_rate {
                config.sample_rate = None;
            }
            if config.implicit_device_channels {
                config.channels = None;
            }
            config.implicit_device_rate = false;
            config.implicit_device_channels = false;
            config.host = Some(host.clone());
            config.device = Some(device.clone());
            config.device_id_only = true;
        }
        if let Some(buffer) = self.audio_buffer {
            config.buffer_frames = buffer;
        }
        config
    }
}

type OutputScanResult = Result<Vec<oxidj_audio::OutputChoice>, String>;

/// One bounded, detached discovery job. Neither polling nor dropping this
/// state waits for the host; a hung backend must not freeze Settings/close.
pub(crate) struct OutputScan {
    pub(crate) provider: std::sync::Arc<dyn Fn() -> OutputScanResult + Send + Sync>,
    pending: Option<std::sync::mpsc::Receiver<OutputScanResult>>,
    requested: bool,
    error: Option<String>,
}

impl Default for OutputScan {
    fn default() -> Self {
        Self {
            provider: std::sync::Arc::new(oxidj_audio::list_output_choices),
            pending: None,
            requested: false,
            error: None,
        }
    }
}

impl std::fmt::Debug for OutputScan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputScan")
            .field("pending", &self.pending.is_some())
            .field("requested", &self.requested)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl OutputScan {
    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn request(&mut self, ctx: &egui::Context) {
        if self.is_pending() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        let provider = self.provider.clone();
        let ctx = ctx.clone();
        self.requested = true;
        self.error = None;
        match std::thread::Builder::new()
            .name("oxidj-output-discovery".into())
            .spawn(move || {
                let _ = send.send(provider());
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(receive),
            Err(error) => self.error = Some(format!("Cannot start output discovery: {error}")),
        }
    }

    fn poll(&mut self, outputs: &mut Vec<oxidj_audio::OutputChoice>) {
        let Some(receive) = &self.pending else {
            return;
        };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("Output discovery worker stopped without a result".into())
            }
        };
        self.pending = None;
        match result {
            Ok(found) => {
                *outputs = found;
                self.error = None;
            }
            Err(error) => {
                outputs.clear();
                self.error = Some(error);
            }
        }
    }
}

/// Window state that is not a setting (focus return, test rects).
#[derive(Debug, Default)]
pub(crate) struct SettingsUi {
    pub(crate) open: bool,
    pub(crate) tab: usize,
    /// Last Settings window rectangle (persisted separately from Settings).
    pub(crate) geom: Option<WindowGeom>,
    pub(crate) outputs: Vec<oxidj_audio::OutputChoice>,
    pub(crate) output_scan: OutputScan,
    /// Widget focused before the window opened; refocused on close.
    return_focus: Option<egui::Id>,
    /// Focus the first control on the frame after opening.
    focus_first: bool,
    /// Tab the window was last sized for (`usize::MAX`: none yet); `None`
    /// right after opening.
    sized_tab: Option<usize>,
    /// Window height that shows the whole current tab, title bar included.
    full_height: Option<f32>,
    chrome: f32,
    /// Last frame's window and control rects (tests drive real input).
    pub(crate) layout: SettingsLayout,
}

#[derive(Clone, Debug, Default, Copy)]
pub(crate) struct SettingsLayout {
    pub(crate) window: Option<egui::Rect>,
    pub(crate) tabs: Option<[egui::Rect; 5]>,
    pub(crate) limiter: Option<egui::Rect>,
    /// Theme cells in ThemeMode::ALL order.
    pub(crate) theme: Option<[egui::Rect; 12]>,
    pub(crate) style: Option<[egui::Rect; 3]>,
    pub(crate) smooth: Option<egui::Rect>,
    pub(crate) beat_lines: Option<egui::Rect>,
    pub(crate) zoom: Option<[egui::Rect; 4]>,
    pub(crate) reset: Option<egui::Rect>,
    /// D1 deck-section toggles (detail, overviews, strip, mixer).
    pub(crate) sections: Option<[egui::Rect; 4]>,
    /// D4 crossfader curve cells (Smooth, Sharp, Cut).
    pub(crate) curve: Option<[egui::Rect; 3]>,
    /// Deck artwork display toggle.
    pub(crate) artwork: Option<egui::Rect>,
    pub(crate) artwork_budget: Option<egui::Rect>,
    pub(crate) first_control: Option<egui::Id>,
}

fn rects<const N: usize>(responses: &[egui::Response]) -> [egui::Rect; N] {
    core::array::from_fn(|i| responses.get(i).map_or(egui::Rect::NOTHING, |r| r.rect))
}

impl LibraryApp {
    /// Ctrl+, toggles the window; Esc closes it while open. Runs before any
    /// widget so a focused text field cannot swallow the chord.
    pub(crate) fn handle_settings_shortcuts(&mut self, ctx: &egui::Context) {
        let open = self.settings_ui.open;
        if !open && self.window_owns_keyboard(ctx) {
            return;
        }
        let (toggle, escape) = ctx.input_mut(|input| {
            let toggle = input.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma);
            let escape =
                open && !toggle && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            (toggle, escape)
        });
        if toggle {
            self.set_settings_open(ctx, !open);
        } else if escape {
            self.set_settings_open(ctx, false);
        }
    }

    /// Open (remembering the focused widget) or close (returning focus).
    pub(crate) fn set_settings_open(&mut self, ctx: &egui::Context, open: bool) {
        let state = &mut self.settings_ui;
        if open && !state.open {
            state.return_focus = ctx.memory(|m| m.focused());
            state.sized_tab = None;
            state.full_height = None;
            state.focus_first = true;
        } else if !open && state.open {
            let back = state.return_focus.take();
            ctx.memory_mut(|m| match back {
                Some(id) => m.request_focus(id),
                None => {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                }
            });
        }
        state.open = open;
    }

    /// Reset every setting and the theme mode (custom colours are kept).
    pub(crate) fn reset_settings(&mut self) {
        self.settings = Settings::default();
        self.select_theme(ThemeMode::default());
    }

    pub(crate) fn settings_window(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        self.settings_ui
            .output_scan
            .poll(&mut self.settings_ui.outputs);
        self.settings_ui.layout = SettingsLayout::default();
        if !self.settings_ui.open {
            return;
        }
        let mut open = true;
        let mut layout = SettingsLayout::default();
        let screen = ctx.content_rect();
        // egui 0.37 window sizes include frame margins and title bar.
        let avail =
            (screen.size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN)).max(egui::Vec2::splat(1.0));
        // First show: saved geometry (fitted to this screen) or centred default.
        let initial = self.settings_ui.geom.map_or_else(
            || {
                let size = egui::vec2(
                    WINDOW_DEFAULT_WIDTH.min(avail.x),
                    (screen.height() - 64.0).clamp(WINDOW_MIN_SIZE.y.min(avail.y), avail.y),
                );
                egui::Rect::from_center_size(screen.center(), size)
            },
            |g| g.clamped(screen),
        );
        // No taller than its content; another tab brings its own height.
        // Below that the user's size counts and the content scrolls.
        let tab = self.settings_ui.tab;
        let least = WINDOW_MIN_SIZE.min(avail);
        let full = self
            .settings_ui
            .full_height
            .map_or(avail.y, |h| h.clamp(least.y, avail.y));
        let snap = self.settings_ui.sized_tab.is_some_and(|sized| sized != tab);
        let least = egui::vec2(least.x, if snap { full } else { least.y });
        let mut content = egui::Rect::NOTHING;
        let shown = egui::Window::new(WINDOW_TITLE)
            .id(egui::Id::unique("oxidj-settings"))
            .open(&mut open)
            .collapsible(false)
            .default_pos(initial.min)
            .default_size(initial.size())
            .min_size(least)
            .max_size(egui::vec2(avail.x, full))
            .constrain_to(screen.shrink(WINDOW_MARGIN))
            .vscroll(true)
            .resizable(true)
            .show(ctx, |ui| {
                self.settings_contents(ui, tokens, &mut layout);
                content = ui.min_rect();
                // Native keyboard focus can advance to a clipped widget;
                // keep that control visible within the window's scroll area.
                if let Some(response) = ui
                    .memory(|m| m.focused())
                    .and_then(|id| ui.ctx().read_response(id))
                {
                    if response.gained_focus()
                        && response.layer_id == ui.layer_id()
                        && !ui.clip_rect().contains_rect(response.rect)
                    {
                        ui.scroll_to_rect(response.rect, None);
                    }
                }
            });
        layout.window = shown.map(|w| w.response.rect);
        if let Some(window) = layout.window.filter(|_| content.is_positive()) {
            // Title bar above and margin below the content; the largest seen,
            // as scrolling moves the content's top up.
            let state = &mut self.settings_ui;
            let border = content.left() - window.left();
            state.chrome = state.chrome.max(content.top() - window.top() + border);
            let full = Some((content.height() + state.chrome).ceil());
            if state.sized_tab.is_none() {
                // Just opened: a saved size is kept as far as it is filled.
                state.sized_tab = state.geom.is_some().then_some(tab).or(Some(usize::MAX));
            } else if snap {
                state.sized_tab = Some(tab);
            }
            if state.full_height != full {
                state.full_height = full;
                ctx.request_discard("Settings window sized to its content");
                ctx.request_repaint();
            }
        }
        if let Some(rect) = layout.window {
            let geom = WindowGeom::from_rect(rect);
            if self.settings_ui.geom != Some(geom) {
                self.settings_ui.geom = Some(geom);
            }
        }
        if self.settings_ui.focus_first {
            if let Some(id) = layout.first_control {
                ctx.memory_mut(|m| m.request_focus(id));
                self.settings_ui.focus_first = false;
            }
        }
        self.settings_ui.layout = layout;
        if !open {
            self.set_settings_open(ctx, false);
        }
    }

    fn settings_contents(
        &mut self,
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        layout: &mut SettingsLayout,
    ) {
        // The narrowest window has room for three tabs in a row.
        let per_row = if ui.available_width() < TAB_ROW_WIDTH {
            3
        } else {
            TAB_NAMES.len()
        };
        let mut responses = Vec::with_capacity(TAB_NAMES.len());
        for names in TAB_NAMES.chunks(per_row) {
            let first = responses.len();
            let cells: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(i, name)| (*name, self.settings_ui.tab == first + i))
                .collect();
            responses.extend(crate::components::segmented_toggles(ui, tokens, &cells));
        }
        if let Some(i) = responses.iter().position(egui::Response::clicked) {
            self.settings_ui.tab = i;
        }
        layout.first_control = responses.first().map(|r| r.id);
        layout.tabs = Some(rects(&responses));
        ui.separator();
        if self.settings_ui.tab == 0 {
            ui.label("Theme");
            let options = ThemeMode::ALL.map(|mode| (mode.label(), self.theme == mode));
            let responses = crate::components::choice_grid(ui, tokens, &options, 3);
            if let Some(i) = responses.iter().position(egui::Response::clicked) {
                self.select_theme(ThemeMode::ALL[i]);
            }
            layout.theme = Some(rects(&responses));
            ui.collapsing("Theme sources and licenses", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.label(include_str!("../THIRD-PARTY-THEMES.md"));
                    });
            });
            if ui.button("Edit custom palette…").clicked() {
                self.select_theme(ThemeMode::Custom);
            }
        }

        if self.settings_ui.tab == 2 {
            let s = &mut self.settings;
            let mut index = Style::ALL
                .iter()
                .position(|v| *v == s.waveform_style)
                .unwrap_or(0);
            let responses = segmented_row(
                ui,
                tokens,
                "Style",
                &Style::ALL.map(Style::label),
                &mut index,
            );
            s.waveform_style = Style::ALL[index];
            layout.style = Some(rects(&responses));
            layout.smooth = Some(toggle_row(ui, tokens, "Smooth edges", &mut s.smooth).rect);
            toggle_row(ui, tokens, "Auto-gain (decks)", &mut s.auto_gain);
            layout.beat_lines =
                Some(toggle_row(ui, tokens, "Beat and bar lines", &mut s.beat_lines).rect);
            let mut index = ZOOM_BARS
                .iter()
                .position(|z| *z == s.zoom_bars)
                .unwrap_or(2);
            let labels = ["1 bar", "2 bars", "4 bars", "8 bars"];
            let responses = segmented_row(ui, tokens, "Default zoom", &labels, &mut index);
            s.zoom_bars = ZOOM_BARS[index];
            layout.zoom = Some(rects(&responses));
        }

        if self.settings_ui.tab == 4 {
            let s = &mut self.settings;
            layout.limiter = Some(toggle_row(ui, tokens, "Master limiter", &mut s.limiter).rect);
            ui.label(
                "Output device (takes effect after restart; list may include input-only devices)",
            );
            let scan = &mut self.settings_ui.output_scan;
            if ui
                .add_enabled(
                    !scan.is_pending(),
                    egui::Button::new("Refresh output devices"),
                )
                .clicked()
            {
                scan.request(ui.ctx());
            }
            if scan.is_pending() {
                ui.label("Scanning output devices…");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            } else if let Some(error) = &scan.error {
                ui.label(format!("Output discovery failed: {error}"));
            } else if !scan.requested && self.settings_ui.outputs.is_empty() {
                ui.label("Output devices not yet enumerated. Refresh to list devices.");
            } else if self.settings_ui.outputs.is_empty() {
                ui.label("No output devices found.");
            }
            if ui
                .selectable_label(s.audio_device.is_none(), "Environment / automatic")
                .clicked()
            {
                s.audio_device = None;
            }

            if let Some((host, id)) = &s.audio_device {
                if !self
                    .settings_ui
                    .outputs
                    .iter()
                    .any(|o| &o.host == host && &o.id == id)
                {
                    ui.label(format!("Saved output not found in last enumeration (which may have failed): {host} / {id}"));
                }
            }
            for output in &self.settings_ui.outputs {
                if output.id.is_empty() {
                    continue;
                }
                let selected = s
                    .audio_device
                    .as_ref()
                    .is_some_and(|(host, id)| host == &output.host && id == &output.id);
                if ui
                    .selectable_label(
                        selected,
                        format!("{} — {} ({})", output.host, output.device, output.id),
                    )
                    .clicked()
                {
                    s.audio_device = Some((output.host.clone(), output.id.clone()));
                }
            }
            ui.label("Output buffer (takes effect after restart)");
            let cells = BUFFERS.map(|(label, choice)| (label, s.audio_buffer == choice));
            let responses = crate::components::choice_grid(ui, tokens, &cells, 4);
            if let Some(i) = responses.iter().position(egui::Response::clicked) {
                s.audio_buffer = BUFFERS[i].1;
            }
        }

        if self.settings_ui.tab == 1 {
            let s = &mut self.settings;
            macro_rules! pick {
                ($label:expr, $cells:expr, $index:expr $(,)?) => {
                    segmented_row(ui, tokens, $label, $cells, $index)
                };
            }
            let mut i = usize::from(s.deck_palette == DeckPalette::Classic);
            pick!(
                "Deck colours",
                &["Warm / Cool", "Classic cyan / purple"],
                &mut i,
            );
            s.deck_palette = PALETTES[i].0;
            let mut i = usize::from(s.deck_theme == DeckTheme::OxiDj);
            pick!("Deck theme", &["Club standard", "OxiDJ"], &mut i);
            s.deck_theme = DECK_THEMES[i].0;
            toggle_row(ui, tokens, "Track metadata", &mut s.show_meta);
            toggle_row(ui, tokens, "Crossfader", &mut s.crossfader);
            toggle_row(ui, tokens, "Mirror deck B", &mut s.mirror_b);
            let mut i = ARRANGEMENTS
                .iter()
                .position(|(a, _)| *a == s.arrangement)
                .unwrap_or(0);
            pick!("Deck arrangement", &["B (default)", "A", "C", "D"], &mut i,);
            s.arrangement = ARRANGEMENTS[i].0;
            let mut i = usize::from(s.playhead == Playhead::LeftThird);
            pick!("Playhead", &["Centre", "Left third"], &mut i);
            s.playhead = PLAYHEADS[i].0;
            let mut i = TEMPOS
                .iter()
                .position(|(t, _)| *t == s.tempo_range)
                .unwrap_or(1);
            pick!("Tempo range", &["±6 %", "±10 %", "±16 %"], &mut i);
            s.tempo_range = TEMPOS[i].0;
            toggle_row(ui, tokens, "Phase readout", &mut s.show_phase);
            let mut sections = [egui::Rect::NOTHING; 4];
            for (i, name) in DeckSections::NAMES.iter().enumerate() {
                sections[i] =
                    toggle_row(ui, tokens, &format!("Show {name}"), s.sections.get_mut(i)).rect;
            }
            layout.sections = Some(sections);
            let mut i = CURVES
                .iter()
                .position(|(c, _)| *c == s.xfader_curve)
                .unwrap_or(0);
            let responses = segmented_row(
                ui,
                tokens,
                "Crossfader curve",
                &["Smooth", "Sharp", "Cut"],
                &mut i,
            );
            s.xfader_curve = CURVES[i].0;
            layout.curve = Some(rects(&responses));
            let mut i = DENSITIES
                .iter()
                .position(|(d, _)| *d == s.mixer.density)
                .unwrap_or(1);
            segmented_row(
                ui,
                tokens,
                "Mixer width",
                &["Ultra compact", "Compact", "Roomy"],
                &mut i,
            );
            s.mixer.density = DENSITIES[i].0;
            toggle_row(
                ui,
                tokens,
                "Knobs outside faders",
                &mut s.mixer.knobs_outside,
            );
            let mut i = MONITORS
                .iter()
                .position(|(m, _)| *m == s.mixer.monitor)
                .unwrap_or(0);
            segmented_row(
                ui,
                tokens,
                "Master and cue controls",
                &["Top bar", "Above mixer", "Below mixer", "Beside mixer"],
                &mut i,
            );
            s.mixer.monitor = MONITORS[i].0;
            toggle_row(ui, tokens, "Mixer A / B labels", &mut s.mixer.ab_labels);
            toggle_row(ui, tokens, "Mixer input selectors", &mut s.mixer.inputs);
            layout.artwork =
                Some(toggle_row(ui, tokens, "Deck album artwork", &mut s.show_artwork).rect);
            crate::components::setting_row(ui, tokens, "Artwork cache (MiB)", |ui| {
                layout.artwork_budget = Some(ui.add(egui::DragValue::new(&mut s.artwork_cache_mib)
                    .range(1..=1024)).on_hover_text("Default 100 MiB. Shared LRU plus bounded deck textures and decoder pixel scratch; not total process RAM. Oversized images use the placeholder.").rect);
            });
        }

        if self.settings_ui.tab == 3 {
            let s = &mut self.settings;
            toggle_row(ui, tokens, "Simple DJ keys (Rekordbox-inspired)", &mut s.simple_dj_keys)
                .on_hover_text("Z / X: cue / play A; N / M: cue / play B. A / B loads the selected track. Esc cancels a track drag. Not a complete Rekordbox mapping.");
            crate::actions::shortcut_grid(ui, tokens);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let reset = ui
                .button("Reset to defaults")
                .on_hover_text("Restore every setting and the Tokyo Night theme");
            layout.reset = Some(reset.rect);
            if reset.clicked() {
                self.reset_settings();
            }
            // Full-size twin of the 14 px cross egui draws in the title bar.
            if ui.button("Close").on_hover_text("Esc").clicked() {
                self.set_settings_open(ui.ctx(), false);
            }
        });
    }
}

#[cfg(test)]
mod column_persistence_regression {
    use super::Settings;

    #[test]
    fn stored_column_layout_survives_settings_roundtrip() {
        let mut s = Settings::default();
        s.catalog_columns.order.swap(0, 5);
        s.catalog_columns.visible[7] = true;
        s.playlist_columns.widths[3] = 91;
        assert_eq!(Settings::decode(&s.encode()), s);
    }

    /// v28 replaced six columns with twelve: an untouched old layout becomes
    /// the new default, a customised one keeps its order, widths and hiding.
    #[test]
    fn six_column_layouts_saved_before_v28_are_migrated() {
        let untouched = "columns_catalog=0:1:90,1:1:52,2:1:220,3:1:160,4:1:90,5:1:172;\
                         columns_playlist=0:1:240,1:1:165,2:1:140,3:1:90,4:1:90,5:1:100";
        assert_eq!(Settings::decode(untouched), Settings::default());
        let c = Settings::decode("columns_catalog=2:1:210,0:0:36,1:1:80,3:1:160,4:1:90,5:0:100")
            .catalog_columns;
        assert_eq!(c.order[..10], [0, 1, 3, 4, 9, 10, 11, 8, 5, 7]);
        assert_eq!((c.visible[9], c.widths[9]), (true, 210));
        assert!(!c.visible[10] && !c.visible[7] && !c.visible[2]);
        let c = Settings::decode("columns_playlist=3:1:70,0:1:300,1:0:165,2:1:140,4:1:90,5:1:100")
            .playlist_columns;
        assert_eq!(c.order[..6], [3, 0, 1, 2, 4, 5]);
        assert!(!c.visible[1] && !c.visible[6]);
        let bad = "columns_playlist=0:1:300,0:1:165,2:1:140,3:1:90,4:1:90,5:1:100";
        assert_eq!(Settings::decode(bad), Settings::default());
    }
}

/// The app with its library listed by filename, for tests that pick files.
#[cfg(test)]
pub(crate) fn filename_app(
    db: std::path::PathBuf,
    mode: ThemeMode,
    tokens: theme::ColorTokens,
) -> LibraryApp {
    let mut app = LibraryApp::new(db, mode, tokens);
    let columns = &mut app.settings.catalog_columns;
    columns.order = [9, 0, 1, 3, 4, 5, 2, 6, 8, 7, 10, 11];
    columns.visible[0] = false;
    columns.visible[9] = true;
    app
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryStorage(HashMap<String, String>);

    impl eframe::Storage for MemoryStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn defaults_when_storage_is_absent_or_empty() {
        assert_eq!(Settings::load(None), Settings::default());
        assert_eq!(
            Settings::load(Some(&MemoryStorage::default())),
            Settings::default()
        );
        let d = Settings::default();
        assert_eq!(
            (d.waveform_style, d.smooth, d.beat_lines, d.zoom_bars),
            (Style::Mono, true, true, 4)
        );
        assert_eq!(
            (d.deck_palette, d.playhead, d.tempo_range),
            (DeckPalette::Classic, Playhead::LeftThird, TempoRange::Ten)
        );
    }

    #[test]
    fn audio_device_choice_round_trips_arbitrary_strings() {
        let raw = "audio_device=4a3b3d:69643b3d";
        assert!(Settings::decode(raw).encode().contains(raw));
    }

    #[test]
    fn audio_buffer_choice_round_trips_without_disturbing_old_settings() {
        for raw in ["audio_buffer=host", "audio_buffer=256", "audio_buffer=2048"] {
            let saved = Settings::decode(raw).encode();
            assert!(
                saved.split(';').any(|entry| entry == raw),
                "lost {raw}: {saved}"
            );
        }
        assert!(!Settings::decode("").encode().contains("audio_buffer="));
    }

    #[test]
    fn every_field_round_trips_through_storage() {
        let edited = Settings {
            waveform_style: Style::Rgb,
            smooth: false,
            auto_gain: false,
            beat_lines: false,
            zoom_bars: 8,
            deck_palette: DeckPalette::Classic,
            playhead: Playhead::LeftThird,
            show_phase: false,
            tempo_range: TempoRange::Sixteen,
            sections: DeckSections {
                detail: false,
                overviews: false,
                strip: false,
                mixer: true,
            },
            crossfader: false,
            xfader_curve: Curve::Cut,
            show_artwork: false,
            artwork_cache_mib: 42,
            simple_dj_keys: true,
            mixer: MixerPrefs {
                density: MixerDensity::Roomy,
                ab_labels: true,
                inputs: true,
                knobs_outside: false,
                monitor: MonitorPlacement::Below,
            },
            deck_theme: DeckTheme::OxiDj,
            show_meta: false,
            mirror_b: true,
            arrangement: DeckArrangement::C,
            limiter: false,
            audio_buffer: None,
            audio_device: None,
            ..Settings::default()
        };
        let mut storage = MemoryStorage::default();
        edited.save(&mut storage);
        assert_eq!(Settings::load(Some(&storage)), edited);
        for style in Style::ALL {
            let s = Settings {
                waveform_style: style,
                ..Settings::default()
            };
            assert_eq!(Settings::decode(&s.encode()), s);
        }
        for zoom in ZOOM_BARS {
            let s = Settings {
                zoom_bars: zoom,
                ..Settings::default()
            };
            assert_eq!(Settings::decode(&s.encode()), s);
        }
        for (curve, _) in CURVES {
            for crossfader in [false, true] {
                let s = Settings {
                    xfader_curve: curve,
                    crossfader,
                    ..Settings::default()
                };
                assert_eq!(Settings::decode(&s.encode()), s);
            }
        }
        for bits in 0..16 {
            let s = Settings {
                sections: DeckSections::from_bits(bits),
                ..Settings::default()
            };
            assert_eq!(Settings::decode(&s.encode()), s, "sections {bits:04b}");
        }
        // Stores written before D1 keep the section defaults (mixer hidden).
        let old = "style=mono;smooth=1;auto_gain=1;beat_lines=1;zoom=4;deck_palette=warm-cool;playhead=centre;phase=1;tempo=10";
        assert_eq!(Settings::decode(old).sections, DeckSections::default());
        assert!(!DeckSections::default().mixer);
        // ...and D4's defaults: crossfader shown, Smooth curve.
        assert!(Settings::decode(old).crossfader);
        assert_eq!(Settings::decode(old).xfader_curve, Curve::Smooth);
        // Artwork defaults on, including for a store written before the toggle.
        assert_eq!(Settings::decode(old).artwork_cache_mib, 100);
        assert_eq!(Settings::decode("artwork_mib=17").artwork_cache_mib, 17);
        for invalid in ["0", "1025", "-1", "bad"] {
            assert_eq!(
                Settings::decode(&format!("artwork_mib={invalid}")).artwork_cache_mib,
                100
            );
        }
        assert!(Settings::decode(old).show_artwork);
        assert!(Settings::decode("artwork=0").show_artwork == false);
        assert_eq!(
            Settings::decode("artwork=wobbly").show_artwork,
            Settings::default().show_artwork
        );
        assert_eq!(
            Settings::decode("xf_curve=wobbly").xfader_curve,
            Curve::Smooth
        );
    }

    #[test]
    fn corrupt_unknown_and_old_values_fall_back_per_field() {
        let d = Settings::default();
        for raw in ["", "garbage", ";;;==", "\u{0}\u{fffd}", "style", "zoom=4=4"] {
            let s = Settings::decode(raw);
            // "zoom=4=4" splits once: value "4=4" is invalid → default.
            assert_eq!(s, d, "{raw:?}");
        }
        // Invalid values keep defaults; valid neighbours still apply;
        // unknown (future/removed) keys are ignored.
        let s = Settings::decode(
            "style=wavy;smooth=0;zoom=3;tempo=12;future_option=1;playhead=left-third",
        );
        assert_eq!(s.waveform_style, d.waveform_style);
        assert!(!s.smooth);
        assert_eq!(s.zoom_bars, d.zoom_bars);
        assert_eq!(s.tempo_range, d.tempo_range);
        assert_eq!(s.playhead, Playhead::LeftThird);
        let mut storage = MemoryStorage::default();
        eframe::Storage::set_string(&mut storage, SETTINGS_KEY, "beat_lines=yes;zoom=-1".into());
        assert_eq!(Settings::load(Some(&storage)), d);
    }
}
