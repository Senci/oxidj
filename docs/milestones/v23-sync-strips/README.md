# v23 — SYNC playback tempo on both decks

Installed Linux build `f8083ce`, Bot Screen, 2026-12-13. A disposable copy of the [v22 synthetic set](../v22-grid-playback/README.md) uses the same click tracks and preset. The launcher opened the installed binary with the explicit scratch catalog. B follows A at +9.9%. Each strip now uses its own fitted grid and playback speed while synced, rather than extrapolating the detector estimates.

![Ready: both decks display 140.0 BPM, B has SYNC enabled](01-ready.png)

![After START: both transports advanced and both strips still display 140.0 BPM; seam difference +0.00 BPM](02-running.png)

This is silent UI playback, not evidence of physical audio latency or beat alignment on music.

## Rendered audio check

Separate ad hoc probe, not part of CI. The extracted `ed56633` CLI imported and analyzed stereo copies of the v22 clicks: A (140 BPM) only on the left, B (127.37 BPM) only on the right. In an isolated source archive of the same revision, the UI test harness loaded both decks, sought to 12.000 and 12.450 seconds, started both and clicked the follower’s SYNC button at ±16% range. The manual sink rendered 22,500 blocks of 512 stereo frames at 48 kHz per direction, without further UI frames.

An attack was the first absolute sample above 0.025 with a 250 ms holdoff. Excluding the first and last second, the probe paired each left attack with its nearest right attack. A following B produced 510 attacks per channel (505 compared); B following A produced 560 per channel (556 compared). Both peaked at 11 frames apart (0.229 ms). Releasing SYNC and seeking A forward by 75 ms of track time made the same 48-frame assertion fail as intended (3,168 frames maximum). This checks rendered synthetic PCM, not device scheduling, headphones or musical beat detection.
