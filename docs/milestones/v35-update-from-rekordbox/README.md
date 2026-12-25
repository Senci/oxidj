# v35 — Update the open library from Rekordbox

Status: implemented on `feature/update-from-rekordbox-v35`; independent review pending.
No schema change. No installation or publication is part of this task.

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
beats and vendor waveforms are replaced on a matched song, retaining its stored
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
keys; tests assert no `TEMP B-TREE`. Local catalog/preparation tables are not part
of that binding: saving a cue, correction, key or analysis does not make a review
stale. Imported row/tree changes do. PDB and every read analysis file are bound by
content witnesses and checked fully before copying. The final in-lock check
hashes the PDB and compares every analysis file’s size/mtime (including previously
missing files); it does not reparse or reread all ANLZ bytes under the lock.
Refusal requires a new review.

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
  Optional large release case: `OXIDJ_UPDATE_LARGE_SCALE=1 cargo test --release
  -p oxidj-library update_scale_1331 -- --nocapture`. 1,169,485,824-byte library,
  7 changed songs: idle review 4.386 s, verified copy 5.476 s, apply including
  staging/copy 7.074 s, write lock 95.650 ms. With a deliberately slowed copy and
  second connection saving every 200 ms: review 4.123 s, verified copy 6.400 s,
  apply 9.523 s, write lock 1.489 s; 40 saves succeeded, none failed, current
  values verified after reopening. Concurrent-commit state fallback exercised.
  No wall-clock assertions. These are synthetic library-function measurements,
  not real-library or complete PDB/ANLZ CLI latency qualification.
- `cargo xtask ci` and final background `cargo xtask ci-full` results are on task
  `t_9acb3dd0`; review is pending until the independent reviewer approves.
- NOT RUN: user's real library, Rekordbox application validation, physical USB,
  CDJ/XDJ, physical playback, Windows/macOS. No media or installed library touched.
