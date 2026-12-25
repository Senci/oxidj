# v38 — Saved loops on pads

Status: built by GPT-6.1 Sol, independently reviewed and approved by GPT-6.1 Terra
at `61e936b48b682e65f24e1d64cb141eb6feed86fd` (task `t_538a6343`). Not vendor-qualified.

| Before (v37): the pad keeps only a point | After (v38): the pad keeps the loop |
|---|---|
| ![v37 pad during a loop](before.png) | ![v38 saved loop on pad 1](after.png) |

Synthetic demo library, release builds.

## Use

- Set IN and OUT to run a loop, then press an empty pad (or its `1`–`8` key)
  to save that range. With no active loop, an empty pad still saves a cue.
- Press a loop pad once to jump to its start and repeat. Press the same pad
  again while its loop runs to leave it without pausing. A cue pad leaves any
  loop before jumping. Playback/paused state, key lock, tempo and SYNC are kept.
- Halve, double and OUT change only the running loop, never the saved range.
- Imported loop pads behave the same but remain read-only. If a range is under
  10 ms or ends beyond the decoded audio, pressing it falls back to jumping to
  its start and leaves any running loop; it does not activate an invalid loop.
- Loop pads have a small loop mark and “Loop” plus seconds in their tooltip and
  accessible name. Saved ranges appear in both detail and overview waveforms.
- Shift-click/right-click clears a local pad; Ctrl+Z restores its whole value.
  The existing background FIFO, busy retry, shared song/copy handling and close
  flush persist complete loop values. Both decks see saved edits. Restart
  restores the range, not just its start. Rekordbox update and retagging keep it.

## Library upgrade — format 15

Opening a writable older OxiDJ library upgrades it. **Older versions cannot open
this library afterwards.** Make a library backup before upgrading; to return to
an older binary, restore a pre-upgrade backup while OxiDJ is closed. Do not copy
only the main file of a live WAL database. The library backup/restore workflow
supports format 15 and the migration preserves every existing saved cue row.

`track_hot_cues` stores nullable `end_ms`, `name` and RGB alongside start and
source identity. End must exceed start; RGB is either wholly absent or three
bytes. Names and colours are preserved, not editable in this milestone (v39).
Identical-copy conflicts compare complete values, including end/name/colour.
No dependency was added. Audio recall uses one bounded, allocation-free command;
explicit loop exit is idempotent and cannot accidentally close a new range.

## Export

App **Export catalog XML** and CLI `catalog export-library-xml` include saved
loops automatically. A loop is `POSITION_MARK Type="4"` with exact millisecond
Start/End and Num `slot - 1`; name/colour survive when present. Imported slots
win, and imported marks retain their order and bytes. Memory marks are unchanged.
Own/linked holders and identical-content fallback use the existing whole-set
selection; differing-copy conflicts count songs, not individual ranges. Export
reads no audio and changes no catalog data. Omitted own tracks count nothing.

Point cues and loops have separate written/track/held-back counts. The CLI adds:

```text
SavedLoops: 1 on 1 tracks; 1 held back by imported marks
```

The app reports only nonzero parts, e.g. “1 loop on 1 track exported.” or
“1 loop kept back: Rekordbox already uses that pad.” A track with both kinds
counts in each relevant track subtotal. The existing differing-copy song count
covers both cues and loops. Imported-only XML bytes remain unchanged.

## Reproducible synthetic checks

- `cargo test -p oxidj-library`: migration from 14 with real cue rows,
  constraints/rollback/older schemas, backup/restore/preflight, full-value reads,
  conditional writes, identical-copy end conflicts, retagging and Rekordbox update.
- `cargo test -p oxidj-audio`: atomic recall at exact block/wrap edges, paused
  recall, invalid ranges, key lock, SYNC/tempo and repeated idempotent exit.
- `cargo test -p oxidj-audio --test rt_alloc -- --nocapture`: 1,500 renders,
  zero Rust alloc/free events and zero heap changes, including RecallLoop and
  LeaveLoop, key lock and SYNC. Not physical-output evidence.
- `cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml saved_loops_`:
  production pad save/recall/toggle/cue exit, scaling, imported read-only/fallback,
  clear/undo/restart/shared decks and identical copies, complete metadata,
  accessible length/tooltip, both waveform labels, and app XML export/notice.
  A production deck/flush test queues OUT then a pad with no snapshot between.
- `cargo test -p oxidj-cli --test library_import_export`: independent XML decoder
  checks exact Type/Start/End/Num/name/RGB, slot precedence, separate counts,
  unchanged catalog and frozen imported-only XML. 32 passed, one ignored.
- CLI count and app loop-notice tests each reproduced an assertion-level failure
  before their reporting implementation and then passed (exit 0).

Approved code: `cargo xtask ci-full` exit 0, run separately by builder and reviewer:
ci=ok test=ok ui-test=ok deny=ok [all pass]; UI 574 passed, 4 ignored.

App check by the lead on the approved code (Bot Screen, keyboard pads): save a
running loop, recall it, leave it by pressing the same pad again. On the earlier
`25befb5`: halving leaves the saved loop unchanged, clear and undo, restart, second
deck, and quick OUT + pad presses.

Known issue, older than v38: in the Bot Screen test some simulated mouse clicks on
pads and other buttons were lost, in v37 as well. The keys `1`-`8` registered 10 of
10 presses. Follow-up planned for v39.

Real Rekordbox saved-loop round trip, physical audio, hardware and other-platform
checks are **NOT RUN** for v38. The earlier
v34 real-Rekordbox cue check does not qualify this new loop behavior.
