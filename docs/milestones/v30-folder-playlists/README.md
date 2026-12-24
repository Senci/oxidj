# v30 Folder tracks in playlists — pending independent review

Branch: `feature/folder-tracks-playlists-v30`; task: `t_5688ed1a`.
Implementation commits: `0512b93` through `ae8a389`. No push, merge or install.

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

A unique imported local `/Contents/` root, or a conventional
`/run/media/<user>/<label>/` / `/media/<user>/<label>/` root, provides a device
root using path text alone. Own files on that device export device-relative file
URIs and support `--drive`. Without a device root and without `--drive`, the URI
is native absolute (`file://localhost/home/...`). Percent encoding covers spaces,
`%`, `#`, `&` and non-ASCII names. With `--drive`, unmappable/off-device tracks and
all their playlist occurrences are omitted; CLI and UI report the count and names.
No path is invented, and an unplugged stick does not prevent path mapping.

Own grids use current eligible analysis and the user's correction even without
`--computed-grids`; ineligible grids are omitted and counted. Constant-tempo
projection can drift: check alignment near both ends. Key suggestions and saved
local hot cues are not exported. These are synthetic interoperability checks,
not a new Rekordbox, hardware or real-music accuracy qualification.

## Verification

The final-tree `cargo xtask ci-full` log is `target/v30-final-ci-full.log` (local,
not committed). Its actual exit status and gate summary are recorded in the
handoff commit body. Independent review is pending.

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

The lead supplies synthetic-audio Bot Screen captures at 1356 × 848. This worker
was instructed not to drive the screen. The required filenames are:

- `night.png` — Night playlist/library view.
- `day.png` — Day playlist/library view.
- `night-add-menu.png` — enabled folder-track playlist actions.

Capture presence and inspection are reported in the card handoff; this index is
not a claim that an image exists or that a screenshot proves an interaction.
