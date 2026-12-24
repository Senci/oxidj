//! Neutral musical key labels; no estimator or vendor metadata.

/// A twelve-tone equal-tempered tonic; C = 0 through B = 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Major tonality, tonic pitch class C=0..B=11.
    Major(u8),
    /// Minor tonality, tonic pitch class C=0..B=11.
    Minor(u8),
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (tonic, mode) = match self {
            Self::Major(tonic) => (*tonic, "major"),
            Self::Minor(tonic) => (*tonic, "minor"),
        };
        let names = [
            "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
        ];
        match names.get(tonic as usize) {
            Some(name) => write!(f, "{name} {mode}"),
            None => write!(f, "unknown {mode} tonic ({tonic})"),
        }
    }
}

impl Key {
    /// Camelot wheel label. Invalid pitch classes are refused, not wrapped.
    pub fn camelot(self) -> Option<&'static str> {
        let (tonic, labels) = match self {
            Self::Major(t) => (
                t,
                [
                    "8B", "3B", "10B", "5B", "12B", "7B", "2B", "9B", "4B", "11B", "6B", "1B",
                ],
            ),
            Self::Minor(t) => (
                t,
                [
                    "5A", "12A", "7A", "2A", "9A", "4A", "11A", "6A", "1A", "8A", "3A", "10A",
                ],
            ),
        };
        labels.get(usize::from(tonic)).copied()
    }
}
