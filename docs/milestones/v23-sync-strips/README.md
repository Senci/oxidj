# v23 — SYNC playback tempo on both decks

Installed Linux build `f8083ce`, Bot Screen, 2026-12-13. A disposable copy of the [v22 synthetic set](../v22-grid-playback/README.md) uses the same click tracks and preset. The launcher opened the installed binary with the explicit scratch catalog. B follows A at +9.9%. Each strip now uses its own fitted grid and playback speed while synced, rather than extrapolating the detector estimates.

![Ready: both decks display 140.0 BPM, B has SYNC enabled](01-ready.png)

![After START: both transports advanced and both strips still display 140.0 BPM; seam difference +0.00 BPM](02-running.png)

This is silent UI playback, not evidence of physical audio latency or beat alignment on music.

## Installed candidate: crossfading and replay after EOF

On `f63addb`, the installed CLI imported and analyzed two synthetic 48 kHz
mono WAVs (120 and 124 BPM) in a fresh catalog. The installed UI played both
through a dedicated PipeWire null sink. B followed A at 120.0 BPM. Both
stopped at the end; PLAY there left the output silent, as specified in
`seek_clamps_and_end_of_track_stops_exactly`. Seeking back on each overview
allowed playback and SYNC to resume.

![Both decks stopped at the end with the crossfader toward A](03-ended.png)

![After seeking back, both decks playing at 120.0 BPM with the crossfader toward B](04-resumed.png)

Ad hoc audio measurement: each track contained a short offbeat tone, 7 kHz
on A and 9.5 kHz on B (about 9.19 kHz after varispeed). In two-second
left-channel monitor captures, the Hann-windowed FFT peak near A's tone
exceeded B's by 14.0 dB with the fader toward A. After replay with the fader
toward B, B exceeded A by 11.8 dB. This checks the change in the actual mix,
not complete isolation at either endpoint. A separate centered capture
reached full scale; this is not a clipping-free or hardware qualification.

**Full scale versus clipping.** A separate ad hoc probe ran the unchanged
`f63addb` Rust `Limiter` before the safety clamp. It summed the same WAVs
from frame zero, linearly sampling B at 124/120 speed, with the sum on the
left and a quarter of it on the right. At 48 kHz, 512-frame blocks and 1 ms
look-ahead, the 3,072,000-frame input produced 127 left-channel overs with
limiting disabled (peak 1.1709371). With limiting enabled one sample reached
exactly 1.0, none exceeded it, and the 4:1 channel ratio survived the clamp
exactly. A full-scale monitor reading alone therefore does not establish
clipping. This reconstructed mix did not reproduce the live transport timing
or measure intersample peaks.

## Rendered audio check

Separate ad hoc probe, not part of CI. The extracted `ed56633` CLI imported and analyzed stereo copies of the v22 clicks: A (140 BPM) only on the left, B (127.37 BPM) only on the right. In an isolated source archive of the same revision, the UI test harness loaded both decks, sought to 12.000 and 12.450 seconds, started both and clicked the follower’s SYNC button at ±16% range. The manual sink rendered 22,500 blocks of 512 stereo frames at 48 kHz per direction, without further UI frames.

An attack was the first absolute sample above 0.025 with a 250 ms holdoff. Excluding the first and last second, the probe paired each left attack with its nearest right attack. A following B produced 510 attacks per channel (505 compared); B following A produced 560 per channel (556 compared). Both peaked at 11 frames apart (0.229 ms). Releasing SYNC and seeking A forward by 75 ms of track time made the same 48-frame assertion fail as intended (3,168 frames maximum). This checks rendered synthetic PCM, not device scheduling, headphones or musical beat detection.
