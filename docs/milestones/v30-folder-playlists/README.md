# v30 Folder tracks in playlists — independently approved

Branch: `feature/folder-tracks-playlists-v30`; task: `t_5688ed1a`.
Approved implementation head: `f4bcce001b532bd158f7da1fe123007459ff2a5c`.
Publication and installation are tracked separately in `t_71e013d1`.

## Behavior

- A folder-only library can create playlists, including nested ones. Context
  menus, drag and multi-selection accept mixed imported/folder tracks. Hidden
  selected tracks remain selected in table order. Existing occurrence ordering,
  duplicates, move, remove, guarded restore and Undo apply, including undoing the
  first creation. An unused materialized own row is not a visible library entry.
- Schema 13 adds `library_own_tracks(track_position, track_id)`. First use creates
  one reusable metadata row and membership atomically, guarded by catalog ID and
  SHA-256. Imported rows are not rewritten. Loaded tags are passed into the
  transaction without filesystem access; title uses the same tag/filename text
  as the table. Optional unknown fields stay absent. Duration uses stored audio
  facts. UI BPM/key, deck badges, loads, saved cues and grids keep catalog identity.
- Import refuses before writing while any playlist or folder exists. With an
  empty playlist tree, orphan own metadata may be reclaimed inside the import
  transaction; catalog tracks remain untouched and failure rolls cleanup back.

## XML locations and limits

Only playlist-used own tracks are exported, after imported tracks. Imported
TrackIDs remain unchanged; own IDs follow the highest imported ID. Playlist order
and duplicate occurrences are preserved. No-own-track output is byte-pinned.

Determine one export device from path text before mapping any own track:
- With device-relative imported tracks: use the single `/Contents/` root of their
  linked local audio. No links or multiple roots means unknown; never infer the
  device from own tracks in this case.
- Otherwise: use the conventional `/run/media/<user>/<label>` or
  `/media/<user>/<label>` mount if playlist-used own tracks on mounts share exactly
  one root. Multiple mounts means unknown; unused rows do not influence it.

Only own files on that one device become device-relative file URIs and support
`--drive`. Off-device files (or all own files when unknown) retain encoded native
absolute URIs without `--drive`, keeping identical relative names on two sticks
separate. With `--drive` these tracks and all their playlist occurrences are
omitted; CLI and UI report count and names, explicitly saying the drive could not
be determined when unknown. Percent encoding covers spaces, `%`, `#`, `&` and
non-ASCII names. No path is invented; no disk access is needed for mapping.

Own grids use current eligible analysis and the user's correction even without
`--computed-grids`; ineligible grids are omitted and counted. Constant-tempo
projection can drift: check alignment near both ends. Key suggestions and saved
local hot cues are not exported. These are synthetic interoperability checks,
not a new Rekordbox, hardware or real-music accuracy qualification.

## Verification

The final-tree `cargo xtask ci-full` log is `target/v30-final-ci-full.log` (local,
not committed). Its actual exit status and gate summary are recorded in the
handoff commit body. Independent review approved the implementation head above:
`target/v30-review-ci-full.log`, exit 0,
`ci=ok test=ok ui-test=ok deny=ok [all pass]`; UI: 490 passed, 4 ignored.

Regression entry points include:

- Library: `own_playlists.rs` (mixed atomic additions, stale guards/digests,
  rollback, duplicates, restart and 1,000 missing tracks); `browse.rs` (catalog
  identity); schema migration/preflight/rollback and import safety tests.
- Production-egui: `ux_tests.rs` and `library_interaction_tests.rs` (context
  actions, mixed nested drag, hidden selection, missing loaded files, creation
  Undo and export omission notice).
- Actual CLI: `library_import_export.rs`, including
  `imported_only_export_bytes_are_frozen_for_folder_playlist_work`,
  `folder_playlist_cli_export_escapes_paths_omits_unused_and_keeps_catalog_identity`
  `own_export_requires_one_unambiguous_device` (unlinked import and folder-only
  single/two-stick matrix, with/without drive and identical relative names),
  and `own_device_paths_use_shared_import_root_and_skip_other_devices`.
- Application: `own_path_mapping_covers_device_roots_mounts_native_and_other_drives`.

## Folder picker safety

Folder/place/Up navigation selects and refocuses the path. Typing a space never
arms Add; explicit Tab then Space still confirms. Enter opens a typed folder,
a second Enter adds it, and Enter after clicking a folder adds that folder.
Text-bearing dialogs no longer auto-focus confirmation after blur; text-free
confirmations retain Enter. The picker viewport reserves its final height even
in the sizing pass, so its first visible position equals the settled position.
Real-widget regressions caught both accidental import and the 33 px jump before
these fixes; navigation, keyboard flow and create/export blur checks now pass.

## Capture index

The lead supplied and approved these synthetic-audio Bot Screen captures from
build `22240f8`: 1356 × 739 window content on a 1356 × 848 screen. This worker
inspected the images without driving the screen. Included files:

- `night.png` — Night playlist/library view.
- `day.png` — Day playlist/library view.
- `night-add-menu.png` — enabled folder-track playlist actions.

The lead verified in the running synthetic app: one imported plus four folder
tracks selected → right-click New playlist → five ordered members; SQLite had
four own rows linked to catalog IDs, the playlist survived restart, All tracks
stayed at 14, and two folder tracks (one untagged) loaded with BPM. These are
lead-reported app/database checks, not conclusions inferred from the screenshots.
No vendor or physical-audio qualification is claimed.
