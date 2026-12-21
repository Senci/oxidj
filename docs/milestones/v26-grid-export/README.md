# Exporting computed grids from the installed UI

Installed Linux `63ae19e`, isolated Bot Screen, 2026-12-13. These are crops of the actual dialog using a disposable copy of the [synthetic Windows playback catalog](../../virtual-usb-lab.md#reproducing-the-tested-xml-from-the-linux-candidate). The WAVs were deliberately not mounted for this export; the UI showed three missing files. This checks stored data, not playback.

1. [Opt in](01-opt-in.png). The checkbox started off. After enabling it, the dialog explains that imported grids are preserved and that the single tempo anchored at the first detected beat may drift.
2. [Export](02-export.png). The UI reported three tracks, two folders, four playlists, seven entries and two computed grids added. The 2,501-byte result matched the earlier Windows-tested input byte for byte. The installed CLI reopened it with both computed anchors at 0.298 s, the marker track's tempo changes, hot cue, loop and memory cue intact.

No new Windows import, USB test or musical alignment measurement was performed here.
