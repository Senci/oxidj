# v35 — Update the open library from Rekordbox

Status: implemented on `feature/update-from-rekordbox-v35`; independent review pending.
No schema change. No installation or publication is part of this task.

## Workflow

1. Open **More → Update from Rekordbox…** and choose the stick's
   `PIONEER/rekordbox/export.pdb`. Analysis files are read with the same PDB/ANLZ
   adapter and attachment rules as new-library import; the source is read-only.
2. **Review update…** reads in a background job without saving anything. The
   review counts new/changed songs, songs missing from Rekordbox (kept), ambiguous
   songs, new/different/ambiguous playlists. Cancel leaves the library unchanged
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
case and device prefixes are retained. Only unique matches on both imported
sides update. Ambiguity is counted and left alone. All imported metadata, cues,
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
content witnesses and checked again before commit. Refusal requires a new review.

One IMMEDIATE transaction reserves the write before a safety copy, checks the
review, applies changes and checks the source again before commit. A failed copy,
source check or SQL operation rolls back all library changes. The existing
current-schema destination is opened without creation or migration.

Copy: `<stem>.before-rekordbox-update.sqlite`, next to the catalog, plus an
`.oxidj-owner` receipt. The SQLite online backup is verified once against the
imported review state and SQLite integrity checks, flushed, and published before
mutations. Free-space preflight reserves three times the current database and
sidecars plus 1 MiB. An existing copy must be a regular closed file with a valid
path/content ownership receipt; unrelated files, symlinks, open-sidecar paths,
or externally modified predecessors refuse. Preserve/move such files manually
rather than overwriting them. Same local, non-removable, outside-source-device
storage admission as new import applies (currently Linux).

For recovery, first close OxiDJ and all CLI writers. Preserve the current library
and its sidecars separately, then use the existing restore-to-NEW-path command:
`oxidj-cli catalog restore --from library.before-rekordbox-update.sqlite --db recovered.sqlite`.
Open the recovered library explicitly. Never replace a live database or mix its
sidecars with the safety copy. A copy includes the state immediately before the
update, including local preparation committed since review.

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
  refreshed rows and loaded playing-transport retention. Synthetic renderer,
  not physical audio-output evidence.
- File-backed synthetic scale: 1,331 songs, 1,000 beats and a vendor waveform per
  song. Debug review 7.835 s; verified copy 35.024 s; apply including staging and
  copy 64.045 s. Reports times, no wall-clock assertion. Indexed child deletes;
  no per-song full scans. This is not a real-library memory/latency qualification.
- `cargo xtask ci` and final background `cargo xtask ci-full` results are on task
  `t_9acb3dd0`; review is pending until the independent reviewer approves.
- NOT RUN: user's real library, Rekordbox application validation, physical USB,
  CDJ/XDJ, physical playback, Windows/macOS. No media or installed library touched.
