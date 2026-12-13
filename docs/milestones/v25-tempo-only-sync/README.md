# SYNC without waveform analysis

Extracted Linux `835f8df` on the isolated Bot Screen, 2026-12-13. These are deck-area crops of synthetic tracks from the [Windows XML exercise](../../virtual-usb-lab.md). The WAVs were bound read-only at their guest-style locations on Linux. On a disposable copy of the prepared fixture, two missing audio-facts rows were filled from a fresh CLI import matched by path, digest and length. No waveform rows were present before or after SYNC.

- [Before](01-before.png): A 139.9 BPM, B 127.4 BPM; the seam reads −27 ms and +12.63 BPM.
- [A following B](02-sync.png): both strips read 127.4 BPM; the seam reads +0 ms and +0.00 BPM. The time rulers remain available. The placeholder says “analysing” even though no waveform job was active.

Both decks were paused. These are UI readings, not an audio-phase measurement. The extracted CLI's `catalog export-library-xml --computed-grids` wrote two computed grids and retained one imported grid. XML matched the earlier Windows-tested input byte for byte both before and after SYNC. This was not a new guest import or physical-device test.

## Installed `1d761a8` — both decks playing

On a fresh copy of the same catalog, both detail halves and both overviews now say “Waveform not available”. The time rulers remain visible. Start both decks separately, **then** press A SYNC: phase alignment happens on press, not continuously on subsequent transport changes.

- [Playing independently](03-playing.png): 139.9 and 127.4 BPM, +200 ms and +12.63 BPM at capture.
- [Playing with A following B](04-playing-sync.png): 127.4 BPM on both, +0 ms and +0.00 BPM. The same readout persisted as B advanced from 0:14 to 0:45. No waveform rows were added. The installed CLI export still matched the Windows input byte for byte.

The isolated PipeWire null sink had one input. In 718,560 left-channel samples at 48 kHz, grouping absolute amplitudes above 0.05 after gaps over 2,400 samples gave 32 attacks spaced 471.063–471.083 ms apart. To estimate the offset within each attack, linearly interpolate each 44.1 kHz WAV's first pulse (origin sample 13,230) at A speed 127.37/140 and B speed 1. Compare samples −24 through +399 relative to each crossing with the equal-weight sum, independently varying both starts by ±120 output samples and maximizing cosine similarity. The weakest two-pulse fit was 0.9997 versus at most 0.9908 for either pulse alone. A led by an estimated 5–7 samples (median 0.125 ms), consistent with the rounded display, not proof of exact coincidence. This measures synthetic attacks on a software monitor, not musical phase accuracy, hardware latency or clipping safety.
