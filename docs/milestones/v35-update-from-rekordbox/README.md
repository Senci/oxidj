# v35 — Update the open library from Rekordbox

Status: built by GPT-6.1 Sol, independently reviewed and approved by GPT-6.1 Terra
at `abf025784f1cba5702343606ba54d6295d7a63b6` (task `t_9acb3dd0`). No library format change.

| Before (v34): only an import into a new library | Review: nothing has been saved yet | After: 2 new songs, new playlist |
|---|---|---|
| ![v34 menu](before.png) | ![Update review](review.png) | ![Updated library](after.png) |

Synthetic demo library and stick, release builds.

## Workflow

1. Open **More → Update from Rekordbox…** and choose the stick's
   `PIONEER/rekordbox/export.pdb`. Analysis files are read with the same PDB/ANLZ
   adapter and attachment rules as new-library import; the source is read-only.
2. **Review update…** reads in a background job without saving anything. The
   review counts new/changed songs, songs missing from Rekordbox (kept), ambiguous
   songs, new/different/unmatched playlists, and imported Rekordbox cues that
   would disappear plus the number of affected songs. Missing cues or songs show
   **This may be an older Rekordbox export.** Moved hot cues retain pad identity;
   memory cues/loops match time spans (names/colours do not count as removal).
   Ambiguous matches are described as **could not be matched clearly (left alone)**;
   all-zero lines are hidden. Cancel leaves the library unchanged
   and creates no copy.
3. Different playlists default to keeping OxiDJ's ordered version, including
   duplicates. Select **Use Rekordbox's version: folder / playlist** individually.
   New playlists and folders are added; own-only playlists/folders stay.
4. **Confirm update** runs verification, copy and apply in a worker. Progress
   labels distinguish read/comparison from safety-copy/update. Other ordinary
   writers use the same busy gate as import. The window can close while working.
   Successful completion uses F5's existing reload path, keeping loaded transport.
   New songs without linked audio are counted in the completion notice: use
   **Add music** and choose their folder; nothing is scanned automatically.
   Trying to load never-added playlist audio gives the same folder guidance as
   Details; previously added audio that is now missing keeps the missing-file error.

CLI (aggregate-only output):

```sh
oxidj-cli catalog update-library --pdb /media/USB/PIONEER/rekordbox/export.pdb --catalog library.sqlite
oxidj-cli catalog update-library --pdb /media/USB/PIONEER/rekordbox/export.pdb --catalog library.sqlite --apply
```

Preview prints counts only. CLI apply keeps all differing playlists; choose
replacements in the app. A repeated source with no chosen replacements says
`Nothing to update`, without a database write or safety copy.

## Matching and preservation

Locations decode URI escapes, unify separators and normalize dot components;
case and device prefixes are retained. Songs match by normalized location, only
if unique among the source songs and unique among the IMPORTED songs of the
library. Own folder tracks are OxiDJ data: never matched, never changed, never a
reason to skip an imported song. Ambiguity among imported songs is counted and
left alone. All imported metadata, cues,
beats and vendor waveforms take the source's values on a matched song, retaining its stored
position and persistent identity. New songs append in source order at MAX+1,
not at the count (sparse-position regression). No songs are deleted.

Playlist matching uses full folder path and name, uniquely on both sides. A
playlist with unresolved/ambiguous members is left alone and counted rather than
silently dropping entries. Ambiguous parent folders do not receive new children.

Saved hot cues, grid corrections, computed grids/waveforms, suggested keys,
catalog tracks and own folder tracks are not written by the update. Imported
cues retain today's pad precedence. Existing undo tokens survive; undo refuses
safely if the update explicitly replaced that playlist's membership.

## Staleness, copy and failure

A review binds schema version and imported tracks/beats/cues/vendor waveforms,
nodes/members, track/node identities and own-track links. Streams follow primary
keys; tests assert no `TEMP B-TREE`. The plan records independent changes to details,
cues, beats and each vendor waveform kind. Only differing components are written:
a title change touches no beat/cue/waveform rows. Serialized insert values are
staged in connection-private TEMP tables before the main write reservation;
set-based SQL applies them within the single transaction (no persistent schema
change). Local catalog/preparation tables are not part
of that binding: saving a cue, correction, key or analysis does not make a review
stale. Imported row/tree changes do. PDB and every read analysis file are bound by
content witnesses and checked fully before copying. The final in-lock check
hashes the PDB and compares every analysis file’s size/mtime (including previously
missing files); it does not reparse or reread all ANLZ bytes under the lock.
Refusal requires a new review.

Cue writes stay on the production worker's FIFO during an update. A SQLite
busy/locked result retains the front request, with no transient error or pad
rollback, and retries until the update worker finishes plus the normal five-second
grace. Closing the app drains accepted cue writes; closing retries have a bounded
120-second ceiling, longer than the measured locks, rather than silently dropping
the queue. A permanently stuck writer can still reach that ceiling; this is not
unbounded durability against a hung process or power loss. Grid edits are temporarily
disabled with a reason during apply. Playlist create/add/rename/reorder/remove/undo
and new audio-reference materialization refuse immediately with the same reason;
Undo remains available afterwards. Already-linked deck loads and F5 reads stay
available. Add music, analysis, tag checks and other imports share the existing job
admission gate; artwork/source/cache background work never blocks a UI frame on
SQLite writes. These pauses cover verification/copy/apply, not preview.

The safety copy, its one verification and publication all precede the write
reservation. Imported state is hashed in a read transaction; under IMMEDIATE,
the same connection’s `data_version` proves that checked state is still current.
If any other connection committed during the scan, compare the bound imported
state again under the lock, accepting unrelated local preparation. Then perform
the cheap source check, apply and commit. A failed copy, source/state check or SQL
operation leaves update changes unapplied (independent cue saves stay). The
existing current-schema destination opens without creation or migration; an older
version instructs the user to open it in OxiDJ once to upgrade it.

Copy: `<stem>.before-rekordbox-update.sqlite`, next to the catalog, plus an
`.oxidj-owner` receipt. Both are created with the library’s Unix file mode
(with the process umask potentially restricting it further). The SQLite online
backup uses one step from one pinned read snapshot: no 16-page sleep loop and no
restart loop under active cue saves. It is verified once against the imported
review state and SQLite integrity checks, flushed, and published before mutations.
The update-specific verifier does not clone the full copy again merely to probe
the generic backup command’s write contract. Free-space preflight reserves three times the current database and
sidecars plus 1 MiB. An existing copy must be a regular closed file with a valid
path/content ownership receipt; unrelated files, symlinks, open-sidecar paths,
or externally modified predecessors refuse. Preserve/move such files manually
rather than overwriting them. Same local, non-removable, outside-source-device
storage admission as new import applies (currently Linux). On the next non-no-op
update, stale `.oxidj-import-<pid>-<serial>` directories beside the library are
removed only when that PID is absent, ownership/mode match our private stages and
all entries are recognized regular staging files. Live/reused PIDs, unknown
contents, symlinks, nested directories or foreign owners are left alone.

For recovery, first close OxiDJ and all CLI writers. Preserve the current library
and its sidecars separately, then use the existing restore-to-NEW-path command:
`oxidj-cli catalog restore --from library.before-rekordbox-update.sqlite --db recovered.sqlite`.
Open the recovered library explicitly. Never replace a live database or mix its
sidecars with the safety copy. The copy includes local preparation committed
before its read snapshot. Cues, corrections or analysis saved after that snapshot
are kept in the updated library but are NOT in the copy. The copy is a recovery
point, not an undo of later independent preparation.

## Evidence and limits

- Library update tests: matching, ambiguity, source-order appends, gap positions,
  preserve all local tables and identity, missing tracks, playlist default/choice,
  stale imported rows/tree, concurrent preparation, rollback and undo guards.
- Application tests: preview no writes; verified copy; no-op; source/ANLZ change;
  destination/ownership refusals; injected free-space callback failure; injected
  precommit failure; missing/replaced catalog; owned predecessor replacement and
  refusal after external backup modification. Injected space failure is not a
  real ENOSPC filesystem test.
- CLI integration: preview report and byte preservation, apply admission and no-op.
- Production egui widgets: review → cancel; review → choose → confirm → restart;
  busy confirmation, stale source, blocked other import, background close,
  refreshed rows, loaded playing-transport retention and an actual pad click
  during update whose saved value is reloaded after restart. Synthetic renderer,
  not physical audio-output evidence.
- File-backed synthetic scale: 1,331 songs, 1,000 beats and a vendor waveform per
  song; indexed child deletes and no temporary sort for bound-state scans.
  All 1,331 title changes in a 52,781,056-byte fixture: write lock 440.898 ms,
  apply including staging/copy 2.656 s. Reject-on-write triggers prove **zero**
  unchanged beat/cue/waveform rows written. All 1,331 songs with actual changed
  beats/waveforms: lock 2.634 s, apply 8.100 s (library function, release).
- Production cue-worker scale: `cargo test --release --manifest-path
  prototypes/oxidj-library-ui/Cargo.toml
  update_scale_1331_changed_children_through_real_cue_worker -- --nocapture`.
  Same 1,331-song/1,331,000-beat fixture, each waveform 1,000 two-byte columns:
  mutation lock 2.485 s, 37 requests at 200 ms all saved; last value on every pad
  verified after reopening. Debug: mutation lock 6.774 s (exceeds SQLite's normal
  five-second timeout), 196 requests all saved through the real retrying worker.
  Separate six-second-lock FIFO/shutdown regression and production widget cover
  pad click → immediate close → restart and a frame during a held write lock.
- Large metadata-only release case: `OXIDJ_UPDATE_LARGE_SCALE=1 cargo test --release
  -p oxidj-library update_scale_1331_tracks_uses_indexed_child_deletes -- --nocapture`.
  1,169,481,728-byte library, **all 1,331 titles changed**, zero child rows written:
  review 6.500 s, verified copy including deliberate delay 7.695 s, apply 11.330 s,
  lock 1.218 s; raw second-connection cue writer at 200 ms: 50 saved, none failed,
  reopened values verified. Concurrent-commit state fallback exercised.
  No scale wall-clock assertions; widget hang guards distinguish a frame from a
  deliberate six-second lock. These are synthetic measurements, not real-library
  or full PDB/ANLZ CLI latency qualification. The all-child-change fixture has
  smaller waveforms than the 1.169 GB metadata fixture; it is not a measurement
  of rewriting 1.169 GB of waveforms.
- Real-size check by the lead: private copy of a 1.17 GB library (1,331 imported
  songs, 1,320,620 beats, 2,662 vendor waveforms), full CLI, release build, busy
  machine (load 40-58), a second connection saving a cue every 200 ms:

  | Changed | Preview | Apply | Cue saves | Longest wait |
  |---|---|---|---|---|
  | All titles | 4.8 s | 23.3 s | 106, 0 failed | 1.14 s |
  | All titles, beats and waveforms | 3.9 s | 31.0 s | 92, 0 failed | **10.35 s** |

  That connection had a 60-second timeout, so this measures the wait, not the app's
  retry. The wait can exceed the normal five seconds, so the app's retry is required.
  In the second case every song on the stick matched its earlier content afterwards;
  the one song missing from the stick was kept. A second run had nothing to update.
- App check by the lead (synthetic library): review, kept playlist, new playlist,
  three saved cues and both audio messages. A pad press during the locked phase was
  NOT tried by hand; the widget and cue-worker tests cover it.
- Approved code: `cargo xtask ci-full` exit 0, run by the builder and again by the
  reviewer: ci=ok test=ok ui-test=ok deny=ok [all pass]; UI 544 passed, 4 ignored.
- NOT RUN: update of the original real library (copies only), Rekordbox application validation, physical USB,
  CDJ/XDJ, physical playback, Windows/macOS. No media or installed library touched.
