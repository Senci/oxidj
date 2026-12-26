# Project Status

## Paused by the owner on 2026-12-26 after v40

v35–v40 are finished; nothing is half-built. Pick up here, in this order:
1. Real Rekordbox check on the Windows VM (synthetic tracks): saved loops (v38),
   names and colours (v40), first import and re-import. Needs the VM running.
2. Play history that can be saved as a playlist. Not started; first confirm the gap.
3. Restore a library backup inside the app. Must accept older formats:
   `validate_database` refuses every backup that is not the current format, and the
   backups made before v30–v40 are format 10.
4. Open question: UI frames of about 1 s on the busy test screen. Cause unknown;
   clicks survive them since v39.

## Pad names and colours (v40) — independently approved

Task `t_79fb4c0c`, branch `feature/cue-names-v40`, format 15 unchanged.
Stage 1 `6024300`: normalized names, ordered full-value CAS and guarded undo.
Stage 2: shared dialog with song/time, nine square accessible swatches and
selected check/ring; precise saved/restored/refused notices. Saved colours and
names appear on pads and both waveforms; named loops keep range colours.
Eight focused UI tests pass, including normal-width two-line pad names, useful
waveform labels (no lone ellipsis), both decks, identical copies, restart,
stale popup/storage/undo, six-second update lock, tag rebind and vendor update.
The library concurrent CAS test passes. CLI XML suite: 33 passed, 1 ignored,
including independent decoded Unicode/XML-special names, RGB and frozen
imported-only bytes. Production build with JACK passes. Stage 1 fast gate
passed. Approved at `947911b`; builder's and reviewer's full gates passed (UI 594,
4 ignored). The real Rekordbox check is open.
[Rules and evidence](../docs/milestones/v40-cue-names/README.md).

## Press-time controls (v39) — independently approved

Task `t_72c3ddb7`, branch `feature/pads-on-press-v39`, base `43135b1`.
Stage 1 characterization stayed below egui's 0.8 s click-duration limit. The
lead then proved slow UI frames can exceed it and discard native clicks. A 1 s
production-widget regression failed on Load before the shared context fix,
then passed. Pads/Play/loop controls now act on primary press once; pad identity
is stable across value changes. Delayed row/slider/scrub/resize drags pass.
Touch long-press menus are unavailable with the unlimited duration; mouse and
keyboard menus remain. Full UI suite: 585 passed, 4 ignored, exit 0. Lead
reports 48/48 native simulated-mouse pad presses registered once at `42fad40`
(release build, synthetic library, both decks, paused/playing, 250 ms/1 s holds).
Review rework preserves press-event Shift after it is released before a frame;
its regression failed before the fix, then all 12 press-activation tests passed.
Approved at `6b7e4a5`; builder's and reviewer's full gates passed (UI 586, 4 ignored).
[Evidence and limits](../docs/milestones/v39-pads-on-press/README.md).

## Saved loops (v38) — independently approved

Task `t_538a6343`, branch `feature/saved-loops-v38`, based on `d9601b7`.
Format 15 preserves v14 cue rows and adds optional end/name/colour, with range
and RGB constraints. `SavedHotCue` carries full values through library reads,
conditional writes, identical-copy selection/conflicts, edited-tag rebinding
and export overlay. Backup/restore and migration refusal/rollback are covered.
The audio callback accepts one atomic `RecallLoop` command, retains play state,
tempo and key lock, and refuses invalid ranges without changing transport.
Focused audio recall tests: 3 passed; RT probe: 1,500 renders, zero Rust
alloc/free events and zero heap changes. Library tests: 234 passed.
Stage 2 replaces the worker/session/undo/pad values with full saved marks.
Empty pads capture active loops; loop pads recall/toggle, cue pads leave loops,
and manual scaling/OUT never edit saved ranges. Imported loops stay read-only.
Five production-widget regressions pass, including restart, both decks, identical
copies, full metadata undo and accessible names/length/labels. Loop regions use
the shared detail/overview painter. FIFO busy retry/shutdown passes with complete
loop metadata. Full UI run: 568 passed, one stale accessible-name assertion failed,
four ignored; corrected layout assertion passes focused revalidation. Stage 3's
final full gate must revalidate the whole tree.
Stage 2 checkpoint `25befb5` adds idempotent LeaveLoop and invalid imported
range jump fallback; seven focused saved-loop regressions pass, including
OUT→pad before a new snapshot. Stage 3 adds separate written/track/held-back
loop counts, exact CLI Type 4/range/name/RGB verification and app export notice.
CLI export suite: 32 passed, one ignored. Update/backup retains complete loops;
RT probe including LeaveLoop: 1,500 renders, zero alloc/free/heap changes.
CLI counts and app loop notice each failed before implementation, then passed.
Final full gate and independent review remain. Review found floating-point
rejection of exactly-minimum 3–13 ms loops at 44.1 kHz. A bounded rounding
allowance fixes recall without rounding the endpoints; regression reproduced
failure before the fix. Final focused checks: audio 86 unit + 5 cue + 1 RT tests
passed; saved-loop production widgets 9 passed, including actual engine boundary
state. Approved at `61e936b`; builder's and reviewer's full gates passed. Older OxiDJ versions cannot open format 15 after upgrade.
[Rules and evidence](../docs/milestones/v38-saved-loops/README.md). Real
Rekordbox validation follows separately.

## Tidy playlists (v37) — independently approved

Task `t_bca69ce9`, branch `feature/tidy-playlists-v37`: guarded tree edits and
exact single-slot undo, sidebar playlist/folder menus, keyboard shortcuts,
drag-into-folder and insertion-edge ordering, confirmation and identity-based
fold/open state. No schema/dependency change; non-tree catalog data is untouched.
Nine library and fifteen production-widget regressions cover stale/rollback, restart,
write-pause and XML export after move/delete. Approved at `44770a3`, reviewer's
full gate passed. Initial broad UI run
exposed input/hit-target/error-message regressions; each is fixed and focused
revalidation passes. Lead app-check rework aligns the heading, names notices,
indents insertion lines and inserts first inside open folders; same-position drops
preserve notices/Undo with zero SQL updates, including sparse stored orders.
Review rework keeps another playlist and its selection open on rename cancel/confirm;
a shared press-origin drag helper makes batched and separate-frame gestures choose
the same sidebar/song source, and empty-space presses never acquire a row.
[Rules and limits](../docs/milestones/v37-tidy-playlists/README.md).

## Matching songs (v36) — independently approved

The current-list Fits deck filter suggests songs by tempo and key, not a promise
that songs mix well. Approved at `ac6f300`, full gate passed twice; see
[rules and limits](../docs/milestones/v36-matching-songs/README.md).

## Update from Rekordbox (v35) — independently approved

`feature/update-from-rekordbox-v35`, task `t_9acb3dd0`: library merge, CLI preview
and apply, and background app review with per-playlist replacement choices.
No deletion or schema change; imported identities/positions and all OxiDJ
preparation are kept. Stale imported state/source refuses; ordinary cue/grid/key/
analysis work does not invalidate review. Verified owned safety copy precedes
the atomic transaction. Repeat source is a no-op.
Lead-requested rework removes all update-path backup sleep loops and long write
reservations; review now warns about imported cues that disappear and older
exports. Copy/receipt retain private mode; dead owned stages are reclaimed.
Rework writes only changed details/cues/beats and individual waveform kinds,
staging values before the writer lock. All 1,331 changed titles in a 1.169 GB
synthetic library: zero child writes, lock 1.218 s, apply including copy 11.330 s;
50 concurrent raw cue saves succeed. All 1,331 songs with changed beats/waveforms
(52.78 MB fixture) through the real app cue FIFO: release mutation lock 2.485 s,
37 saves succeed; debug lock 6.774 s, 196 saves succeed despite the normal five-second
SQLite timeout. FIFO retries during update and flushes accepted saves at shutdown
(120 s closing ceiling). Grid/playlist writes pause with a reason, never waiting
for the lock on the frame thread. Widgets prove locked pad→immediate close→restart,
nonblocking frame, new-unlinked-only audio notice and never-added folder guidance.
Focused library 19, application 8 and update widgets 5; final gates on the card.
These are synthetic measurements, not full CLI latency, real-library proof or an SLA.
Preparation saved after the copy snapshot stays in the library, not in the copy.
Lead check on a private real-size copy, everything changed: apply 31.0 s, 92 cue saves,
0 failed, longest wait 10.35 s on a busy machine, so the app's retry is required.
Original real library, Rekordbox app, physical output, USB and other platforms NOT RUN.
Approved at `abf0257`; not installed. [Rules and evidence](../docs/milestones/v35-update-from-rekordbox/README.md).

## Export saved hot cues (v34) — independently approved

`feature/export-saved-cues-v34`, task `t_d181ec40`: CLI and app now always add
current saved cues to imported and own exported tracks. Imported cue/loop slots
win unchanged; memory marks and order are preserved. Own/linked holders precede
identical-content fallback (digest + length); differing sets count once per song.
One bulk cue query, no audio reads, no catalog writes; omitted tracks count
nothing. CLI has fixed counts; app uses plain, nonzero-only cue sentences.
`cargo xtask ci-full` on `569aa01` passed for builder and reviewer (UI 537
passed, 4 ignored). Rekordbox 7.2.19 kept all 15 synthetic marks exactly and
updated changed cues on a second import (`t_f16bbb38`); it alters imported
colours slightly. Cues created in Rekordbox after the import into OxiDJ, hardware
and real music are not tested. Not yet installed.
[Rules, commands and limits](../docs/milestones/v34-export-hot-cues/README.md).

## One row per song (v33) — independently approved

Task `t_80d40577` groups identical catalog copies without deleting records or
changing the format. `cargo xtask ci-full` on `c8c7b76` passed for the builder and
for the independent reviewer (UI 535 passed, four ignored). The lead checked v32
and v33 side by side in the running app. The 4,000-song frame test uses renamed
tables but does not detect silently ignored SQL attempts. Not yet installed.
[Rules and limits](../docs/milestones/v33-one-row-per-song/README.md).

## Edited file tags (v32) — independently approved

`feature/edited-tags-v32`, task `t_a9f59f57`: changed file identities can retain
cues, grid corrections, BPM, grid, key, waveform and artwork in one transaction
when their usable decoded waveforms match exactly. This is the explicitly
accepted same-waveform heuristic, not identical-PCM proof; mono averaging and
peak quantization can hide small/channel edits. Missing, stale, unsupported or
unusable waveforms fail closed for prepared tracks. Analyze may replace different
unprepared audio and recompute. Already-new derived rows win, imported records
stay unchanged, and own playlist IDs/snapshots/guards survive with current tags
shown in the UI. No schema change.

All hashing/decoding is background work. F5 only checks changed file sizes;
same-size padded tag edits require deck load or Analyze. Add music handles
conflicts as a stoppable batch with typed counts, while deck operations take
priority. Exit drops pending batch files but drains accepted cue writes. New tag
caches invalidate stale batches. Unanalyzed uses the rebound catalog identity.
Eight library tests and production-widget edited-tags regressions cover
FLAC/MP3 tags, embedded cover, restart, refusal, rollback, concurrent cue writes,
priority, Stop and shutdown. Analyze source moves now use the cue worker's
ordered identity handoff; only typed SameWaveform moves alias loaded edits.
Replaced/unwitnessed identities refuse old-buffer writes until a fresh load.
Tag batches retain previous text while pending and rename both decks in place,
including filename fallback for removed titles. Focused race/title regressions
pass. `cargo xtask ci` exit 0:
`layers=ok fmt=ok clippy=ok check=ok [all pass]`. Independent review approved
`da6e9d99dcc580b9fd6b6010389c12396f8e8504`; independent `cargo xtask ci-full`
exit 0: `ci=ok test=ok ui-test=ok deny=ok [all pass]` (UI: 515 passed, 4 ignored).
Lead-supplied synthetic before/after captures show the retagged file on deck A,
with cues, grid, BPM, key and new title retained in v32. Protected publication:
`t_1df54fb5`; installation is owner-managed, not part of that task.
[Evidence and limits](../docs/milestones/v32-edited-tags/README.md).

Lead-supplied v29 grid round trip (`t_73bb9c0f`): Rekordbox 7.2.19 retained all
five synthetic grids, maximum TEMPO-anchor difference 0.000 ms, with BPM/Grid
auto-analysis off. TotalTime was one second lower on each track. Playback,
real music, CDJ/XDJ and analysis with BPM/Grid on were not tested.

## Saved key suggestions (v31) — independently approved

Schema 14 adds source-bound `track_keys`, including completed no-confident-key
results. Analyze saves keys independently from grids for single/bulk selections;
Stop keeps finished tracks. Same audio and algorithm reuse recorded results.
Imported keys remain verbatim and take precedence. Table and decks use `~4A`;
Details shows “4A, F minor” under OxiDJ key suggestion; hover retains full
attribution. Long imported deck labels ellipsize within the pitch column,
without changing the original label or overlapping time/controls.
Folder playlist rows share the catalog suggestion. Search finds the displayed
text; key sorting follows 1A, 1B through 12B, other spellings, then empty.

Library reload reads all keys in one catalog query, with the same catalog-digest
currency rule as computed BPM and no key-related media reads. Suggestions remain
available offline and immediately after restart. Deck loads share the existing
source check: proven changed audio hides the deck suggestion; Analyze recomputes
changed audio. Unanalyzed includes BPM-only tracks without an imported key or
stored result for this algorithm/catalog identity; abstentions count as done.
XML never includes suggestions and keeps unchanged bytes; export reports their
omission. `catalog compare-keys --db PATH` reports aggregate equal/relative/fifth/
other/absent/unavailable/unrecognized-imported counts without catalog writes or
identifying text. It requires a closed current-schema checkpointed catalog.

Focused actual-egui evidence: 7 passed; comparison CLI and byte-identical XML:
1 passed; `cargo xtask ci` exit 0, `layers=ok fmt=ok clippy=ok check=ok [all pass]`.
Independent review in `t_26d26dbc` approved
`bb706c5efafcc6e8651aa05403d7361d8b2833b7`; `cargo xtask ci-full` exit 0,
`ci=ok test=ok ui-test=ok deny=ok [all pass]` (UI: 498 passed, 4 ignored).
[Evidence/runbook](../docs/milestones/v31-saved-keys/README.md).
Lead synthetic captures (`night.png`, `day.png`) are included; real-music accuracy
remains unmeasured. Library format 14 cannot be opened by older versions after
migration. Protected publication: `t_2d63f77b`; installation is owner-managed.
No estimator tuning, real-library access or new vendor/hardware qualification
is claimed.

## Folder tracks in playlists (v30) — independently approved

`feature/folder-tracks-playlists-v30`, task `t_5688ed1a`: folder-only catalogs
can create root or nested playlists and add mixed imported/folder selections by
context menu or drag. Order, duplicate occurrences, move, remove and Undo use
the existing guarded playlist operations. Hidden selections stay selected in
table order. The first addition materializes one reusable metadata row in the
same transaction as membership; catalog ID and SHA-256 bind the operation.
Schema 13 adds `library_own_tracks`, with migration/preflight/rollback coverage.
Imported records remain unchanged. All tracks keeps one row per catalog track;
playlist loading, deck badges, saved cues, analysis and grids retain that identity.
Missing files remain visible and keep their loaded metadata snapshot.

Add music now returns focus and selects the path after folder/place/Up clicks;
typing spaces cannot accidentally start an import. Enter opens a typed folder,
a second Enter adds it, and Enter after choosing a folder adds that folder.
Explicit Tab then Space still confirms. Dialogs with text fields no longer
implicitly focus their confirm button on blur; text-free confirmations retain
Enter. A fixed-height picker viewport removes the first-visible-frame position
jump. Real-widget regressions cover navigation, typing, confirmation and geometry.

The title is the loaded tag title or displayed filename; optional unknown tags
stay absent. Materialization reads no files in its write transaction. BPM/key in
the UI remain catalog facts, not frozen analysis copies. Export includes only
own rows used by playlists, after imported tracks, preserving member order and
duplicates. Imported-only XML has a frozen byte-for-byte regression. Own tracks
export current eligible computed grids and user corrections without requiring
`--computed-grids`; ineligible grids are omitted and counted, and key suggestions
are not exported. Export determines one device first, using path text only.
When device-relative imported tracks exist, only a single linked `/Contents/`
root establishes it; unlinked or multi-root imports never fall back to own tracks.
Otherwise a single conventional media mount among playlist-used own tracks
establishes it. Multiple mounts leave the device unknown. Only own files on that
one device become device-relative and support `--drive`; all other own files keep
encoded absolute native URIs without a drive. With a drive they and their playlist
occurrences are omitted and named in CLI/UI. An unknown device explicitly reports
that the drive could not be determined; two sticks can never collapse to one path.
Real-CLI regressions cover unknown imports, two sticks with identical relative
names, a single-stick control, off-device omission and unchanged imported bytes.

Import refuses before writing while any playlist or folder exists. An empty tree
may reclaim unused own metadata rows in the import transaction, never catalog
tracks. Synthetic library, actual-egui and CLI export regressions cover rollback,
stale identity, 1,000 missing files, hidden selection, Undo and escaped paths.
Independent review approved `f4bcce001b532bd158f7da1fe123007459ff2a5c`:
`cargo xtask ci-full` exit 0, `ci=ok test=ok ui-test=ok deny=ok [all pass]`;
UI: 490 passed, 4 ignored. Publication and installation are tracked separately in
`t_71e013d1`. [Milestone evidence and capture index](../docs/milestones/v30-folder-playlists/README.md).
No push, merge, install, new vendor/hardware qualification or real-music accuracy
claim is part of this milestone. Saved local hot-cue XML export is included in v34 above.

## Saved local hot cues (v29) — independently approved

`feature/saved-hot-cues-v29`: local pads restore and save through an ordered,
source-bound background worker; verified same-track decks share accepted edits.
Conditional edits remain deck-local until accepted; refused ones stay session-only
on their originating deck. A stopped worker releases outstanding load checks.
Imported cues retain precedence and stay read-only. Failed saves remain visible
as session-only edits; capture-mode catalogs never receive cue writes. Ctrl+Z
restores the latest local cue clear without consuming playlist undo; newer
playlist edits undo first. Schema 12 adds the source-bound hot-cue table; the
audio callback is unchanged.
Independently approved at `f9c04e2ff5cade7765e1e37f15ccc1b35c159b46`;
`cargo xtask ci-full` passed (UI: 480 passed, 4 ignored). Release and installation
are tracked separately in `t_eb19abf1`.
Schema 12 adds `track_hot_cues`. Shift-click or Shift+1–8 clears your cue;
imported cues stay read-only and take precedence. Saved-cue XML export is included in v34 above.
Each real load and F5 hides cached cues until its own audio check completes;
ordinary refresh preserves playing-deck cues even if the file disappears.
Pads set during verification remain usable and use conditional background writes:
a previously saved cue wins its slot, and a pending clear cannot delete it.
The FIFO worker drains accepted changes on shutdown.

Synthetic production-egui checks: 14 held-verification/order regressions and
18 existing saved-cue tests passed; the conditional-insert storage test also
passed with concurrent catalog connections. The final-tree gate is recorded in
the handoff commit; independent review also passed a cross-deck retry fault-injection
probe preserving the cue and subsequent retry. Inspected Night, Day and
pad-menu captures are [included here](../docs/milestones/v29-saved-hot-cues/README.md).
No private catalog access, push, install or vendor/hardware qualification.

## UI coherence pass (v28) — independently approved, 2026-12-24

Independently approved at `d7d32e6430677831c659f2ea1a35d804ae1014f9`;
`cargo xtask ci-full` passed.

Branch `ui/coherence-v28`, task `t_857234ea`; not merged or installed. One table
for library and playlists with title, artist, BPM and key; multi-select, exact undo,
aligned deck controls, folder dialog, background import and analysis with Stop, shortcut overview and
shared control styles. No schema, file-format, dependency or audio-callback
change. Open: playlists of folder tracks, deleting playlists. [Audit](../docs/milestones/v28-ui-coherence/AUDIT.md),
[evidence](../docs/milestones/v28-ui-coherence/README.md).

## Local release candidate — 2026-12-13

**Installed locally and [packaged for Linux x86-64](../docs/release-engineering.md#local-linux-candidate): `63ae19e`.** CLI help and
the export dialog warn that computed XML grids use one constant tempo and
can drift. Check alignment near both ends. This does not change vendor-grid
precedence, export eligibility or XML serialization.

Guarded XML timing edits used to panic before writing when stdout was closed;
other edits could panic after saving. The CLI now completes the edit before
reporting. A closed pipe exits 0; a full report device exits 1 with a diagnostic
that the edit succeeded. This is **not** a full XML destination test. The
installed CLI saved identical synthetic XML under all three output conditions
for loop start/end, tempo anchor and BPM. Reopening in OxiDJ confirmed the
changes. A separate debug-build edit/reversal check restored the Windows-tested
synthetic XML byte for byte; stale retries produced no file. No new vendor run.

Both installed binaries matched the local release build. The installed launcher
opened a verified OxiDJ window on the Bot Screen with a fresh scratch database;
the 15-second timeout exited 124 as expected and SQLite `quick_check` returned
`ok`. Focused CLI tests (100 preview, 2 report) and `cargo xtask ci` passed.

Two same-host builds produced identical binaries and unsigned archives (glibc 2.44).
`cargo xtask ci-full` passed on a clean `63ae19e` archive (ci, test, ui-test, deny).
The packaged CLI also reproduced the [FAT32 and exFAT lab XML](../docs/virtual-usb-lab.md#recorded-evidence)
from a fresh synthetic PDB import. Windows USB enumeration remains untested.
The [installed UI](../docs/milestones/v26-grid-export/README.md) and extracted CLI
both reproduced the earlier Windows-tested synthetic XML byte for byte.
The UI distinguishes stale or unreadable grids from missing analysis, uses valid
grids without waveform peaks and no longer implies an analysis job is running.
[Synthetic captures and audio measurements](../docs/milestones/v25-tempo-only-sync/README.md)
cover paused SYNC on `835f8df` and running SYNC on `1d761a8`.

The preceding `f63addb` key estimator fix (`t_cebf5c55`) passed `cargo xtask ci-full` in a clean archive. The release CLI identified all 24 synthetic major/minor progressions at each of 8, 44.1, 48 and 96 kHz, up from 24, 18, 15 and 0 respectively. These are synthetic results, not a real-music accuracy estimate.

### Real audio checks on the installed candidate

On two authorized 48 kHz stereo AIFF files, fresh scratch analysis with `f63addb` reproduced the stored waveform bytes, grid timestamps and BPM. Source digests matched before and after. An independent FFmpeg mono decode and SciPy second-order Butterworth split at 200/2,500 Hz checked the three bands in 40-sample columns, including partial tails. Of 5,902,212 quantized extrema, 3,251 differed by one level and none by more. Shifting the reference by one column produced 3,590,633 errors above one level. This ad hoc check covers stored envelopes, not screen rendering.

The installed CLI returned one key and one `NoKey`, with no analysis error. Mono PCM16 copies at 44.1, 48 and 96 kHz kept the same key or abstention and identical reported BPM per track; one track's beat count varied by one. There were no independent key labels. For a beat-phase diagnostic, compare 35–145 Hz RMS rises over 25 ms (5 ms bins, peaks above the 95th percentile, 250 ms spacing) to the nearest tracked beat within 70 ms. The two tracks scored 218/976 and 455/508, versus 275/976 and 19/508 after shifting hits by half a beat. Bass attacks can be offbeat. The mixed result does not establish musical phase or justify changing the estimator.

### Stored grid comparison — private library, aggregate only

Read-only diagnostic, not musical ground truth. Match decoded `/Contents/`
locations to a unique stored grid by path suffix, equal recorded length and
SHA-256, and matching grid source digest. No audio reread or catalog changes.
Among 1,310 pairs with imported beats, 1,272 computed tempos were within 1%
of the imported track BPM. Chronological one-to-one beat matching within
70 ms gave mean per-track F1 0.679; 542 reached 0.90. Moving imported beats
forward half their median interval gave mean F1 0.226 and improved 302 scores.
A second implementation using sorted interval searches agreed. Two imported
grids contained intervals at most 140 ms, so matching must not reuse beats.

Fit time against beat index by least squares over each full stored sequence.
1,296 imported grids met the 3 ms maximum residual bound. No computed grid
in these pairs met 10 ms (best 11.21 ms), even though 1,145 scored at least
0.5 confidence. These are stored timestamp diagnostics, not actual deck
admission counts: the UI prefers imported grids. BPM agreement alone does
not establish usable phase. No threshold or source precedence changed.

### Steady computed grid comparison

A read-only comparison through the Rust fit against imported grids (comparison,
not ground truth) paired 1,310 sequences; 1,296 imported grids were constant
within 3 ms. The fit accepted 571: 494 stayed within 35 ms at every imported
beat, and 46 were approximately half a beat away. The held-out half accepted
300: 258 within 35 ms (0.860 precision) and 26 half-beat away. Check computed
beats by ear; these aggregates do not establish musical correctness.

### Manual computed-grid correction candidate

Task `t_2435fb79`, implementation through `a11003f`, pending independent review
and protected release. GRID opens a compact, initially closed deck row: nudge
±5 ms, shift half a beat, make the fitted beat nearest the playhead beat 1,
or reset. A correction is separate from analysis/vendor data (schema 11), bound
to the catalog/grid source digest, and survives same-source re-analysis. Negative
anchors wrap by a whole bar; setting beat 1 late does not truncate earlier beats.
Imported grids stay read-only and retain precedence. Failed saves preserve the
visible grid. Drawn beats/bars and seam update immediately; active SYNC receives
a new existing command for either an edited follower or master, with no callback
changes. CLI/app opt-in computed XML export carries the grid owner's correction
and the correct Battito at re-anchors; confidence gating is unchanged.

Synthetic actual-egui controls, reload/reset, refusal, Tab and running-SYNC
regressions passed. The analyzer-made 90 s case asserts a steady fit and SYNC in
both directions. CLI long-click XML checks include borrowed corrected grids and
byte-identical uncorrected/reset output; the frozen full-XML baseline passes.
Bot Screen evidence and exact final gate are recorded in
`docs/milestones/v27-grid-correction/README.md`. No owner-catalog writes, new
Rekordbox run, automatic downbeat detection or real-music accuracy claim.

### Installed XML grid projection — aggregate only

`1d761a8` passed clean-archive `cargo xtask ci-full` (ci, test, ui-test, deny).
On a disposable SQLite backup, the installed `--computed-grids` export kept
1,323 vendor grids and filled five gaps. To test what would happen without
vendor data, hold out the imported beats and remove only `library_beats` on
the backup. The second export wrote 1,150 grids; both previews verified.
All 1,331 track locations stayed in order and their XML `POSITION_MARK`
attributes were identical. The private backup and XML were removed.

For 1,145 tracks with both references and computed output, project serialized
`TEMPO` start and BPM through the last imported beat plus 70 ms. Chronological
one-to-one F1 within 70 ms averaged 0.499 (0.242 shifting references forward
half their median interval). 364 reached 0.90. Mean F1 fell from 0.583 in the
first minute to 0.421 from 60 s before the last reference beat to the cutoff;
297 went from at least 0.90 to below 0.50. This tests the constant XML
projection, not the tracked beat sequence or Rekordbox playback. Imported
beats are a comparison, not ground truth. Preview verification does not
establish musical alignment; check computed grids near both ends of a track.

### External beat and key references — GuitarSet

Ad hoc evaluation, not a CI gate. [GuitarSet 1.1.0](https://doi.org/10.5281/zenodo.3371780) by Qingyang Xi, Rachel M. Bittner, Johan Pauwels, Xuzhou Ye and Juan P. Bello ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). Verified the published checksums of `audio_mono-mic.zip` and `annotation.zip`. Used all 72 Rock and Funk `_comp_mic.wav` performances across six players and their matching JAMS files. Neither [reported timing issue](https://github.com/marl/GuitarSet/issues/5) names these recordings. No dataset files shipped.

- Installed `f63addb` imported all 72 and produced 68 grids. Against JAMS `tempo`, 54 were within 4% at the annotated tempo and seven more within 4% at half or double tempo. Match tracked beats to `beat_position` chronologically, one-to-one within 70 ms. Mean per-track F1 was 0.792 across the 68 grids (0.748 counting missing grids as zero), versus 0.173 on the 68 after moving labels forward by half the annotated period.
- On a backup populated via `Catalog::import_library` with one gridless entry per local file, installed `export-library-xml --computed-grids` wrote one `TEMPO` across 72 tracks, consistent with the confidence gate. Projecting its serialized start and 117 BPM through the annotated duration scored 0.984 F1 versus 0.000 for shifted labels. This was an XML check, not a vendor import.
- Compare exact tonic and mode against `key_mode`, folding enharmonic spellings. Recomputing on a separate catalog copy with `ed56633` gave 12 correct out of 45 suggestions; `f63addb` gave 23 out of 58, with 14 abstentions. Key suggestions remain unreliable on these recordings. These are short guitar accompaniments, not a representative DJ set or ground truth for the private Windows targets.

### Earlier candidate checks

The previous candidate `ed56633` passed extracted CLI grid and no-overwrite checks and UI startup. Subsequent changes through `8ee783f` were documentation and test fixtures only. The independently reviewed fixture fix passed both previously failing tests and the new long-URL regression in a long checkout without a scratch override.

`cargo xtask ci-full` passed on a clean archive of `8ee783f` with the default long scratch path (no override). A separate [rendered SYNC check](../docs/milestones/v23-sync-strips/README.md#rendered-audio-check) measured at most 11 frames between synthetic attacks in either direction over four minutes per run.

Installed `f8083ce` after independent Sol approval (`t_c33c03fc`), ten filtered UI tests and `cargo xtask ci`. Both installed binaries matched the release outputs. [Fresh synthetic captures](../docs/milestones/v23-sync-strips/README.md) show both strips at 140.0 BPM in active SYNC. The earlier `2ddb80e` archive below predates this display fix and its UI requires glibc 2.44, not stock Ubuntu 22.04.

Installed `730693a` on Linux after independent Sol approval (`t_347adee0`) and `cargo xtask ci`. Both binaries matched the release builds; the installed launcher opened a new scratch catalog on the Bot Screen and SQLite `quick_check` passed. `cargo xtask ci-full` passed on `2e99782` (UI: 405 passed, two ignored). The [unsigned Linux candidate](../docs/release-engineering.md#local-linux-candidate) at `2ddb80e` reproduced byte-for-byte, including both binaries, and passed extracted CLI and UI smokes. [Installed deck captures and waveform checks](../docs/milestones/v22-grid-playback/README.md) use synthetic clicks. No public release. See [MVP milestones](MVP.md) and [earlier status](../docs/history/status-2026-11-30.md).

GitHub readback: PRs #36–40 merged; each merge tree matched its PR head and each merge's push CI succeeded. The blocked publication cards for #36–39 reflect an unauthenticated completion hook, not missing merges. The December candidate (61 commits through `55efe2e`) was published through protected PR #41, merge `826655b`; PR-head CI run `50716135634` and merge-head CI run `50717939683` succeeded. At that publication readback, local `master` and `origin/master` both pointed to `826655b`. The subsequent close-out documentation is local until separately published.

- M0 complete; M1–M3 complete only for the revised bounded local contract. M4 interoperability and M6 analysis remain in progress; M5 local metadata scope is complete. M7 remains in progress; M8 D0–D4 local deliverables are installed, not hardware-qualified.
- M7 includes in-app PDB import into a new catalog (independently approved `63d80e5`, task `t_169085d9`), imported-folder playlist creation (`3003929`, PR #37), nested playlist occurrence moves (`fe77935`, PR #38), and canonical-source PDB analysis (`17070bf`, PR #39). Synthetic tests do not establish device compatibility. The owner previously confirmed Rekordbox import/playback and an edit/reimport round trip.
- M7 opt-in computed XML export fits long, near-constant tracked beats (at most one 10 ms onset frame residual) rather than the detector BPM, retaining the first beat; short or irregular grids use the original BPM. Synthetic 300-second integer and fractional click tracks exercise the actual CLI and independently decoded XML; real-track alignment remains unqualified. Vendor grids, matching and confidence rules are unchanged.
- M7 slice 5 app export adds an opt-in for eligible computed beat grids, reset on reopening, with a count of grids actually written. Synthetic egui interaction and independent XML checks cover vendor-grid preservation, playlist order, drive mapping, cancel/reset and no-clobber. Independently approved at `b48c097` (`t_72aab5db`). See the Windows check below for playback scope.
- Computed-grid export (`7ec1c75`, `t_fc582ecc`, independently approved and installed): an exact `/Contents/` reference without a grid can borrow one from a unique longer suffix only when both recorded lengths and digests agree and the grid digest matches. No audio reads or identity changes; ambiguous matches still refuse. On a disposable catalog copy, the installed CLI restored five grids, kept 1,323 vendor grids and skipped two low-confidence and one unanalyzed track. XML matched both prior exports byte-for-byte. Independent comparison found no differences in 1,320,620 vendor beat entries, 494 cue points, four loops or 935 ordered members across 21 playlists. This checks stored data, not current audio freshness or Rekordbox playback.
- [v21 synthetic captures](../docs/milestones/v21-analysis-sync/README.md) show both decks moving after silent start. Separately, the four-channel virtual PipeWire monitor test at `4c97172` measured 880 Hz main and 440 Hz cue with leakage below −60 dB, zero errors and zero xruns in 942 callbacks. The temporary sink was removed and the system default stayed unchanged.
- M7 device-relative playlist audio: independently reviewed and installed `e204bf1` (`t_03deb9c0`). Unique local `/Contents/` matches work with encoded spaces; ambiguous or missing audio leaves the loaded deck unchanged in egui tests. The installed CLI reanalyzed the synthetic lab catalog with three references, no unavailable files or duplicates, and byte-identical XML after export. The one-second tones yielded no grid or key; this does not qualify musical accuracy or vendor devices.
- M6 selected-track background analysis (`3087f09`) stores computed grids separately from vendor data and suggests a named key. Synthetic UI tests cover conflicting jobs and missing-audio preservation. Independently reviewed and installed `fd7a7a3` (`t_a9de47c8`): the live 800×600 Bot Screen showed “No reliable beat grid; Key suggestion: A minor” for a sustained synthetic chord alongside JACK status and metrics. Painted bounds also passed at 1440×600 in egui. This does not qualify hardware playback.
- Track-table columns, sorting and filters were independently reviewed at `6c5e313` (`t_764eab32`); the earlier isolated-integration pending-review text is historical. Dependency migration was approved with documented exceptions (`t_bf244c1b`); it is not an all-latest claim. See [dependency inventory](../docs/dependency-update-2026-11.md).
- UI audit after that snapshot: status-bar clipping, default startup size and computed-grid BPM display fixed (`b13ccf1`, `307210d`; `cargo xtask ci-full` all pass, installed); deck tempo wheel (`2198fb5`, `7b1c0a3`) independently reviewed. Synthetic-only captures: [v20](../docs/milestones/v20-audit-2026-11/README.md). Native display, accessibility and performance remain NOT DEMONSTRATED.
- Two muted, synthetic, 600.2-second JACK runs at 48 kHz on `4c97172` (audio crate unchanged through `d43da09`) reported both decks playing at every minute, zero xruns and zero errors. The host delivered 512 frames despite a 256-frame request: 56,269 callbacks, 15.96 ms reported latency, 4.3% mean / 17.2% peak load. An isolated PipeWire null sink delivered 256 frames: 112,530 callbacks, 5.33 ms, 4.7% mean / 41.3% peak. Builds ran concurrently. Neither proves idle-host performance or physical output. USB reconnect, physical four-channel cue, Windows ASIO and macOS audio remain NOT RUN. See [audio handoff](AUDIO.md).

## M4 workstreams

| Workstream | Evidence (details in history file) | Status / next gate |
|---|---|---|
| Rekordbox XML preview and no-edit export | Read-only preview; bounded fail-closed no-edit subset export; byte-preserving retention incl. POSITION_MARK `End`/`Num`/colours; F-10 tempo tuple `(16,132,"4/4",1)` per ADR-005 §3 (`f5caa67`). | Synthetic-only. |
| Guarded XML edits (CLI + provisional UI) | Playlist: member reorder/remove/append/insert, clear, create, rename, delete, sibling reorder, cross-folder move; folders: create/delete/rename/sibling reorder/subtree move; shared-track delete; TRACK attributes (Name, Artist, Comments, Album, Genre, Label, Grouping, Composer, Remixer, Mix, Tonality, Kind, Year, Rating, Colour, DateAdded, DateModified, LastPlayed, PlayCount, AverageBpm, SampleRate, DiscNumber, …). Each: source-bound preparation, preview/cancel, stale-state refusal, new-file-only export, reopen, independent F-02 whole-tree oracle with mutation controls. Sol-reviewed per increment. Export publish is no-clobber (`61a5f71`). | Synthetic XML only; Bot Screen live interaction NOT RUN. **Frozen: no further per-field increments.** |
| F-09 provenance | 50 operation oracles bound by path/SHA-256 (incl. shared helpers) to 45 frozen inputs / 57 artifacts in `xtask/tests/fixtures/f09-operation-provenance.json`; B1/B2 logical snapshots and sentinel/manifest integrity controls are test-only. | Bounded F-09.1 provenance only; global F-09 NOT DEMONSTRATED. |
| DeviceSQL PDB | Read-only preview (`3e8d9cf`, Sol run 1628); bounded scratch-copy smoke: 1,330 tracks / 20 playlists / 901 memberships, source and scratch byte-identical. | Independent format slice; no hardware/application compatibility claim. |
| OneLibrary reader | Synthetic encrypted profile v1 (`fd93e29`) and provisional native profile (`49ed6cd`, Sol run 1653) through an isolated SQLCipher reader outside the main Cargo graph; scratch smoke: 22 tables / 4 indexes, 379 tracks / 4 playlists / 228 memberships; `playlist.attribute` uninterpreted. | Provisional structural evidence only; A3/ADR-005 remain NOT DEMONSTRATED. |
| A3 native evidence | Owner-authorized, read-only local profile-2 probe decoded aggregate structure: 379 tracks, 4 playlists, 228 ordered memberships. This establishes local decode feasibility only; private source details remain local. | Community/library sources describe OneLibrary as a Rekordbox USB/SD SQLCipher export and publish a passphrase they label verified against a real Rekordbox 7 export ([v1vendi OneLibrary spec](https://raw.githubusercontent.com/v1vendi/onelibrary/master/spec/ONELIBRARY.md), [pyrekordbox format docs](https://pyrekordbox.readthedocs.io/en/latest/formats/onelibrary.html)); these are not vendor attestations. The prior probe record does not identify its passphrase or establish that it used this public candidate: probe-to-source match NOT DEMONSTRATED. Staged-source provenance/version, independent-oracle agreement, lawful exact-record/container extraction and preservation, and vendor/hardware compatibility remain NOT DEMONSTRATED. A3/ADR-005 remains NOT DEMONSTRATED. |

### OneLibrary schema comparison (2026-12-13)

Compared the [public DDL from rekordcrate PR 269](https://github.com/RobinMcCorkell/rekordcrate/blob/9df8ea016fc55bcb28abdb18645200997b97a313/src/device_library_plus/schema.sql) with the [provisional reader schema](../adapters/onelibrary-reader/reader/src/native-schema.sql) in separate in-memory SQLite databases. All 22 tables and four indexes agreed on names and `table_xinfo` / `index_xinfo` rows. The reader also compares SQL text: eight table definitions differed after case folding and whitespace collapsing, solely in spacing inside parentheses. An ad hoc test of `matches_native_schema` rejected the public script as written, accepted it after removing those spaces, and rejected a local `property.dbVersion` type change. Both native-preview and drift-refusal integration tests passed.

This compares schema scripts, **not** the SQL stored in a native export. It does not show that an actual export was rejected or justify widening the pinned profile. No third-party database, credentials or private library were used for this comparison. The staged source version and independent record-level agreement remain unknown.

## NOT DEMONSTRATED gates (none is implied by synthetic tests or bounded local smoke)

- **ADR-005 / A3:** ADR-005 Proposed; A1–A3 and C1–C6 OPEN / NOT QUALIFYING. Aggregate-only local profile-2 decode feasibility is demonstrated; staged-source provenance/version, probe-to-public-candidate match, independent-oracle agreement, lawful exact-record/container extraction and preservation, and vendor/hardware compatibility remain NOT DEMONSTRATED.
- **Vendor compatibility:** no Rekordbox/hardware/application compatibility claim; the PDB and OneLibrary previews are structural only.
- **Global F-09:** only listed synthetic operation oracles exist; global F-09 remains NOT DEMONSTRATED.
- **Production GUI/accessibility/platform (ADR-001):** the prototype is provisional; Bot Screen smoke for newer increments NOT RUN; screen-reader/platform checks NOT RUN; the normal standalone prototype production build is not claimed.
- **500k / 60fps:** representative 500k SQLite qualification is NOT READY / NO-GO and the runner NOT PASSED; no benchmark, fault campaign, fixture qualification or 500k qualification has run; 500k-row 60fps is deferred and unverified. The 10,000-track cap is a scope boundary, not capacity evidence. Process-crash/reopen/backup evidence is not OS/power-loss or representative-scale qualification.
- **Waveform:** the independent PCM comparison above covers stored envelopes on two tracks. [Installed UI captures](../docs/milestones/v24-waveform-provenance/README.md) show that switching the computed waveform style leaves the synthetic PWV5 strip unchanged. Native display, accessibility, representative real-library quality, GPU upload, presented FPS, playback-to-display timing and Rekordbox visual parity remain unqualified.
- **FAT32/exFAT:** [virtual USB lab](../docs/virtual-usb-lab.md) approved at `0f62899`. Owner verified direct export and read-only remount on both Linux image filesystems with synthetic audio (2026-12-12); read-only filesystem checks passed. Both full-image copy failures, cleanup and retry passed separately in Linux KVM. Windows enumeration of the images and physical-device checks remain NOT RUN.

Revised local M1–M3 acceptance is complete; the named `local-catalog-alpha-v1` exception (PR #13, merge `671ae2b3df933ada97297bbba19ea1394657c14e`) covers that bounded slice only. Do not claim historical M1, 500k readiness, or qualification PASS. WAL/FULL (ADR-002) is binding. Full qualification detail: history file, "Qualification checkpoint" and "Blockers".

## Next actions

1. Computed XML tempo re-anchors bound centi-BPM quantization drift; analyser phase accuracy on real tracks remains NOT RUN and Rekordbox replaced the imported grid with its own analysis in the 2026-12-21 check (next action 2). Qualify real-track phase separately: none of the five [Windows playback targets](../docs/virtual-usb-lab.md#windows-collection-playback) met the 10 ms constant-fit guard. The [synthetic re-measurement](../docs/virtual-usb-lab.md#computed-grid-re-measurement-after-re-anchors) at 140, 127.37 and 123.456 BPM found 1, 1 and 20 TEMPO entries, final errors −2.000, −2.000 and −2.257 ms, and maximum absolute errors 2.000, 2.000 and 2.858 ms. Rekordbox 7.2.19.0342 played the first two earlier synthetic tempos and recalled hot cue A, loop C and the memory cue; this did not test multi-anchor playback. [Collection re-export](../docs/virtual-usb-lab.md#rekordbox-collection-re-export) preserved tested playlist order, computed grids and marker times, but changed marker colors, WAV duration and bitrate fields and omitted a redundant beat.
2. The [same-audio metadata experiment](../docs/virtual-usb-lab.md#same-audio-metadata-isolation) found zero or omitted `TotalTime` caused replacement in its synthetic setup; H2 is the pre-fix control. On 2026-12-22 the installed CLI's zero-duration fix wrote `TotalTime=120` for a decoded synthetic track, and Rekordbox kept its computed grid over 274 projected beats (maximum difference 0.000 s). Auto-analysis off and real-track qualification remain NOT RUN; the earlier 20-anchor replacement remains a failure in its setup. Windows USB enumeration passed for both synthetic images and Rekordbox listed the lab XML, showed `Top` as B, A, A and played Lab A from the exFAT image as `D:`; native device-database recognition and physical-stick behavior remain NOT DEMONSTRATED. Start the VM only via `omarchy-windows-vm`; attach images read-only to the running guest.
3. Qualify CDJ/XDJ and physical hardware — NOT DEMONSTRATED.
4. A3 — NOT DEMONSTRATED: obtain applicable public source URL/revision or native container/format/version metadata with a verified read-only view; independent agreement and lawful extraction/preservation remain required.
