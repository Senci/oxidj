# One row per song (v33) — reviewed and approved

The library groups catalog references by **both** SHA-256 and byte length on reload. It does not delete references or change the catalog format. A group is available if any copy is available. Imported playlists retain their entries, order and counts, even when entries point to identical audio. Rekordbox metadata takes precedence over file tags and filenames. Details shows the locations and their availability for groups with multiple copies.

For loading, an available exact path wins; otherwise an available holder of conflicting preparation is preferred, then the lowest available catalog ID. Ambiguous suffix matches across different songs remain refused; identical copies count as one song. The loaded deck retains the ID of the actual copy. Missing files still use the existing unavailable-file behavior.

## Preparation and conflicts

Cues and grid corrections are separate kinds of saved preparation. When no copy holds a kind, a new value normally uses the lowest ID; one holder is shared. Equal holders are updated or cleared together in one transaction. If holders differ, each holder keeps its own values; a copy without values uses the lowest-ID holder. Details warns about conflicting cues or corrections. Clearing the last cue of a conflicted holder can make it show the other holder's cues; no visible saved cue is merged or silently discarded. Imported cues and grids remain authoritative and read-only.

Existing stale, different-digest cue slots and corrections are not readable. For a new holder the implementation prefers a copy without a stale value in the slot; if none is available, the loaded copy retains the existing replacement behavior. Computed grid, key and waveform prefer the loaded copy's current result, then the lowest-ID current peer; new analysis is stored on the analyzed copy.

## Edited tags

A qualifying v32 tag edit changes that copy's digest and makes it leave the identical-byte group. Its effective cues and correction, and applicable computed preparation, are retained by the existing same-waveform reconciliation. Other copies keep their old digest, records and preparation; they are not rewritten to match the edited file. The v32 waveform-equivalence limitations still apply: it is not proof of identical PCM.

## Verification and limits

Synthetic widget and catalog checks cover grouped selection, playlist Add/Undo, missing-copy analysis, remount selection, and conflicting cues across restart. A 4,000-song fixture with three copies per song verifies grouped row counts and stable row/group storage while catalog tables are renamed; a reload fails as a control. This does not detect silently ignored SQL attempts. Imported-position resolution builds a bulk position map on deck and Details loads, not per frame; its USB latency has not been measured. Final `cargo xtask ci-full` on `c8c7b76` exited 0: `ci=ok test=ok ui-test=ok deny=ok [all pass]`; UI **535 passed, 0 failed, 4 ignored**. An independent review by a different model repeated the full gate with the same result and approved that commit. Earlier full runs on `e393510` (7 failures) and `685d17a` (dead-code build error) failed and were fixed. A first review found that retagging one copy could lose a grid and key held by another copy; `c8c7b76` fixes it.

## Lead check in the running app

Release builds of v32 (`90af917`) and v33 (`c8c7b76`) on the Bot Screen, with the same synthetic library: 14 songs in three folders, one folder not connected, analysis stored on one copy only, Rekordbox locations as `/Contents/...`.

| Check | v32 | v33 |
|---|---|---|
| All tracks / Missing | 42 / 14 | 14 / 0 |
| Load the first track of a Rekordbox playlist | refused | loads with cues, grid and key |
| Folder with the analysed copies removed, F5, load | not run | loads the other copy with grid, BPM and key |

Timing on a private, read-only copy of a library with 3,971 references and 1,319 songs, drives not connected, on a busy machine: selecting a row used about 6 ms (v32) and 8 ms (v33) of CPU; F5 finished in 2.0–2.5 s (v32) and 3.5–5.0 s (v33), in the background with progress. USB latency and connected drives were not measured.

Known cosmetic gap: if a loaded track's file disappears and the library is reloaded, the deck still shows a raw "os error 2" text.

## Captures (lead-owned, synthetic demo metadata, no home paths)

**Before — v32:** each song appears once per folder.

![v32 lists the same song several times](before-list.png)

**After — v33:** one row per song; Details lists every location.

![v33 lists each song once and shows its locations in Details](after-list.png)

**Before — v32:** loading from a Rekordbox playlist is refused.

![v32 refuses to load a playlist track that matches several copies](before-playlist.png)

**After — v33:** the same playlist track loads on deck B.

![v33 loads the playlist track with its Rekordbox cues](after-playlist.png)
