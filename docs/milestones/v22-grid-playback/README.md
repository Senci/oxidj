# v22 — Five-minute click tracks on the installed decks

2026-12-13, installed Linux build `730693a`, isolated Bot Screen. The installed
CLI imported and analyzed disposable copies of the same synthetic 44.1 kHz
mono WAVs used in the [Rekordbox check](../../virtual-usb-lab.md#corrected-synthetic-grids-in-rekordbox).
These are OxiDJ window captures, not vendor screenshots.

1. [Ready](01-ready.png): A at 140 BPM and B at 127.37 BPM (generator values),
   both requested at 12 s. Warm/cool palette, ±16% range, B synced to A.
2. [Running](02-running.png): after one START, A reads 3:56 and B reads 4:18.
   B runs at +9.9%; its source clock advances faster. The two rows of attacks
   still line up visually and the seam reports zero at displayed precision.

The strips show speed-adjusted analyzer estimates (139.9 and 140.1), not the
constant fits used by SYNC and the seam. This silent preset locks interaction
apart from START. Neither image measures audio output or proves continuous lock.

## Independent waveform spot check

An ad hoc check matched each stored waveform's source digest to the WAV and
checked the column count against the frame count with 37 samples per column.
For each column take the largest absolute deviation from 128 across the three
bands' min/max bytes. Detect rising edges at 10 units and, separately, at 256
absolute units in the signed 16-bit PCM. Group successive crossings less than
150 ms apart into a single burst, retaining its first edge. Compare in order
against clicks at `0.300 + n × 60 / BPM` seconds, stopping before 300 s.

All 700 and 637 bursts matched respectively. Maximum absolute column-start to
PCM onset difference was under 0.794 ms; PCM to generator was under 0.034 ms.
This checks stored onset timing, not band fidelity, pixel timing or real music.
