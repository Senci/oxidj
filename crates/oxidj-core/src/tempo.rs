//! Tempo and beat grid of one track (analysis B2, layer 0).
//!
//! A [`TempoGrid`] is a *computed suggestion*: one constant-ish tempo plus the
//! beat positions an analyser found. It is produced by `oxidj-analysis` and is
//! neutral data only; persistence and UI live in higher crates.

use core::fmt;

/// Most beats a grid may hold: 4 hours at 400 BPM. Analysers stay far below.
pub const MAX_BEATS: usize = 4 * 60 * 400;

/// Smallest absolute speed change that reaches a target BPM, also considering
/// half and double time. `range` is a fraction (e.g. 0.06 for six percent).
pub fn matching_tempo_change(song: f64, target: f64, range: f64) -> Option<f64> {
    if !song.is_finite()
        || song <= 0.0
        || !target.is_finite()
        || target <= 0.0
        || !range.is_finite()
        || range < 0.0
    {
        return None;
    }
    [0.5, 1.0, 2.0]
        .into_iter()
        .map(|factor| (target / (song * factor) - 1.0).abs())
        .filter(|change| *change <= range + 1e-12)
        .min_by(f64::total_cmp)
}

/// A track's tempo and beat grid.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoGrid {
    bpm: f64,
    beats_ms: Vec<u32>,
    confidence: f32,
    algorithm: String,
}

/// Why a [`TempoGrid`] was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempoGridError {
    /// BPM is not finite or not positive.
    InvalidBpm,
    /// Beat positions are not strictly ascending.
    BeatsNotAscending,
    /// More than [`MAX_BEATS`] beats.
    TooManyBeats,
    /// Confidence is not finite or outside `0.0..=1.0`.
    InvalidConfidence,
    /// The algorithm label is empty.
    EmptyAlgorithm,
}

impl fmt::Display for TempoGridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidBpm => "bpm must be finite and positive",
            Self::BeatsNotAscending => "beat positions must be strictly ascending",
            Self::TooManyBeats => "too many beats",
            Self::InvalidConfidence => "confidence must be within 0..=1",
            Self::EmptyAlgorithm => "algorithm label is empty",
        })
    }
}

impl std::error::Error for TempoGridError {}

impl TempoGrid {
    /// A validated grid. `bpm` is rounded to 0.01.
    pub fn new(
        bpm: f64,
        beats_ms: Vec<u32>,
        confidence: f32,
        algorithm: impl Into<String>,
    ) -> Result<Self, TempoGridError> {
        if !(bpm.is_finite() && bpm > 0.0) {
            return Err(TempoGridError::InvalidBpm);
        }
        if beats_ms.len() > MAX_BEATS {
            return Err(TempoGridError::TooManyBeats);
        }
        if beats_ms.windows(2).any(|w| w[0] >= w[1]) {
            return Err(TempoGridError::BeatsNotAscending);
        }
        if !(confidence.is_finite() && (0.0..=1.0).contains(&confidence)) {
            return Err(TempoGridError::InvalidConfidence);
        }
        let algorithm = algorithm.into();
        if algorithm.is_empty() {
            return Err(TempoGridError::EmptyAlgorithm);
        }
        Ok(Self {
            bpm: (bpm * 100.0).round() / 100.0,
            beats_ms,
            confidence,
            algorithm,
        })
    }

    /// Tempo in beats per minute, rounded to 0.01.
    pub fn bpm(&self) -> f64 {
        self.bpm
    }

    /// Beat positions, milliseconds from the start of the audio, strictly ascending.
    pub fn beats_ms(&self) -> &[u32] {
        &self.beats_ms
    }

    /// Analyser confidence, `0.0..=1.0`.
    pub fn confidence(&self) -> f32 {
        self.confidence
    }

    /// Algorithm and version that produced the grid, e.g. `"taktus 0.1.0"`.
    pub fn algorithm(&self) -> &str {
        &self.algorithm
    }
}

/// A constant-tempo approximation of computed beats, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteadyGrid {
    /// Duration of one beat.
    pub period_ms: f64,
    /// A beat position near the beginning of the track.
    pub anchor_ms: f64,
    /// Fraction of observed beats within 30 ms of the grid.
    pub support: f64,
}

impl SteadyGrid {
    /// First nonnegative beat near the detected start and its one-based bar number.
    /// A correction specifies the phase and an absolute beat-one position, not
    /// the beginning of the track.
    pub fn start_beat(&self, first_ms: f64, correction_ms: Option<f64>) -> (f64, u8) {
        let phase = correction_ms.unwrap_or(self.anchor_ms);
        let mut start = phase + ((first_ms - phase) / self.period_ms).round() * self.period_ms;
        if start < 0.0 {
            start += self.period_ms;
        }
        let number = correction_ms.map_or(1, |t| {
            (((start - t) / self.period_ms).round().rem_euclid(4.0) as u8) + 1
        });
        (start, number)
    }
}

/// Fit a steady grid near the detector tempo, ignoring isolated stray beats.
pub fn steady_grid(grid: &TempoGrid) -> Option<SteadyGrid> {
    let beats = grid.beats_ms();
    if beats.len() < 16 || beats.last()? - beats[0] < 60_000 || grid.bpm() <= 0.0 {
        return None;
    }
    let initial = 60_000.0 / grid.bpm();
    if !initial.is_finite() || !(150.0..=6_000.0).contains(&initial) {
        return None;
    }
    let span = f64::from(beats.last()? - beats[0]);
    let step = initial * initial / span / 8.0;
    let count = (initial * 0.03 / step).ceil() as usize;
    if count > 10_000 {
        return None;
    }
    let mut best = (0.0, initial, 0.0);
    for i in 0..count {
        let period = initial * 0.985 + i as f64 * step;
        let (mut x, mut y) = (0.0, 0.0);
        for &t in beats {
            let phase = std::f64::consts::TAU * f64::from(t) / period;
            x += phase.cos();
            y += phase.sin();
        }
        let strength = x.hypot(y);
        if strength > best.0 {
            best = (
                strength,
                period,
                y.atan2(x) * period / std::f64::consts::TAU,
            );
        }
    }
    let (_, mut period, mut anchor) = best;
    for tolerance in [60.0, 40.0, 30.0] {
        let (mut n, mut si, mut st, mut sii, mut sit) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for &t in beats {
            let t = f64::from(t);
            let i = ((t - anchor) / period).round();
            if (t - anchor - i * period).abs() < tolerance {
                n += 1.0;
                si += i;
                st += t;
                sii += i * i;
                sit += i * t;
            }
        }
        if n < 8.0 || n * sii <= si * si {
            return None;
        }
        period = (n * sit - si * st) / (n * sii - si * si);
        anchor = (st - period * si) / n;
    }
    if !period.is_finite() || period <= 0.0 || !anchor.is_finite() {
        return None;
    }
    let support = beats
        .iter()
        .filter(|&&t| {
            let offset = f64::from(t) - anchor;
            (offset - (offset / period).round() * period).abs() < 30.0
        })
        .count() as f64
        / beats.len() as f64;
    (support >= 0.90).then_some(SteadyGrid {
        period_ms: period,
        anchor_ms: anchor.rem_euclid(period),
        support,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_start_uses_nearest_nonnegative_beat_or_absolute_correction() {
        let fit = SteadyGrid {
            period_ms: 500.0,
            anchor_ms: 450.0,
            support: 1.0,
        };
        assert_eq!(fit.start_beat(10.0, None), (450.0, 1));
        assert_eq!(fit.start_beat(980.0, None), (950.0, 1));
        assert_eq!(fit.start_beat(10.0, Some(1225.0)), (225.0, 3));
        assert_eq!(fit.start_beat(10.0, Some(120_225.0)), (225.0, 1));
        assert_eq!(fit.start_beat(980.0, Some(225.0)), (1225.0, 3));
        assert_eq!(fit.start_beat(10.0, Some(240_225.0)), (225.0, 1));
    }

    #[test]
    fn steady_fit_recovers_quantized_grid_with_missing_and_extra_beats() {
        let period = 60_000.0 / 127.37;
        let mut beats: Vec<u32> = (0..700)
            .filter(|i| *i != 123)
            .map(|i| ((137.0 + f64::from(i) * period) / 10.0).round() as u32 * 10)
            .collect();
        beats.push(73_123);
        beats.sort_unstable();
        let grid = TempoGrid::new(127.37, beats, 0.9, "test").unwrap();
        let fit = steady_grid(&grid).expect("quantized constant grid");
        assert!((fit.period_ms - period).abs() < 0.02);
        assert!(
            ((fit.anchor_ms - 137.0 + period / 2.0).rem_euclid(period) - period / 2.0).abs() < 3.0
        );
        assert!(fit.support > 0.99);
    }

    #[test]
    fn steady_fit_tracks_fractional_tempo_over_five_minutes_with_jitter() {
        let period = 60_000.0 / 123.47;
        let beats: Vec<u32> = (0..750)
            .map(|i| {
                let jitter = f64::from((i * 17 % 21) - 10);
                ((91.0 + f64::from(i) * period + jitter) / 10.0).round() as u32 * 10
            })
            .collect();
        let grid = TempoGrid::new(123.47, beats, 0.9, "test").unwrap();
        let fit = steady_grid(&grid).expect("jittered constant grid");
        for i in [0, 300, 749] {
            let truth = 91.0 + f64::from(i) * period;
            let nearest =
                fit.anchor_ms + ((truth - fit.anchor_ms) / fit.period_ms).round() * fit.period_ms;
            assert!((nearest - truth).abs() < 3.0);
        }
    }

    #[test]
    fn steady_fit_rejects_short_random_and_changing_tempo() {
        let short = TempoGrid::new(120.0, vec![0, 500, 1000], 0.9, "test").unwrap();
        assert_eq!(steady_grid(&short), None);
        let mut seed = 7_u32;
        let mut t = 0_u32;
        let random: Vec<u32> = (0..500)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                t += 250 + seed % 500;
                t
            })
            .collect();
        assert_eq!(
            steady_grid(&TempoGrid::new(120.0, random, 0.9, "test").unwrap()),
            None
        );
        let changed: Vec<u32> = (0..600)
            .map(|i| {
                if i < 300 {
                    i * 500
                } else {
                    150_000 + (i - 300) * 520
                }
            })
            .collect();
        assert_eq!(
            steady_grid(&TempoGrid::new(120.0, changed, 0.9, "test").unwrap()),
            None
        );
    }

    #[test]
    fn matching_tempo_allows_half_double_and_the_range_edge() {
        assert_eq!(matching_tempo_change(60.0, 120.0, 0.06), Some(0.0));
        assert_eq!(matching_tempo_change(240.0, 120.0, 0.06), Some(0.0));
        assert!(matching_tempo_change(100.0, 106.0, 0.06).is_some());
        assert!(matching_tempo_change(100.0, 106.01, 0.06).is_none());
    }

    #[test]
    fn rounds_bpm_and_validates() {
        let grid = TempoGrid::new(127.996, vec![10, 479], 0.5, "x").unwrap();
        assert_eq!(grid.bpm(), 128.0);
        assert_eq!(grid.beats_ms(), &[10, 479]);
        assert_eq!(
            TempoGrid::new(f64::NAN, vec![], 0.5, "x"),
            Err(TempoGridError::InvalidBpm)
        );
        assert_eq!(
            TempoGrid::new(0.0, vec![], 0.5, "x"),
            Err(TempoGridError::InvalidBpm)
        );
        assert_eq!(
            TempoGrid::new(120.0, vec![5, 5], 0.5, "x"),
            Err(TempoGridError::BeatsNotAscending)
        );
        assert_eq!(
            TempoGrid::new(120.0, vec![], 1.5, "x"),
            Err(TempoGridError::InvalidConfidence)
        );
        assert_eq!(
            TempoGrid::new(120.0, vec![], 0.5, ""),
            Err(TempoGridError::EmptyAlgorithm)
        );
        assert_eq!(
            TempoGrid::new(120.0, vec![0; MAX_BEATS + 1], 0.5, "x"),
            Err(TempoGridError::TooManyBeats)
        );
    }
}
