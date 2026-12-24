# v28 UI audit

Release build of `100fed0`, isolated Bot Screen, 2026-12-23/24, at 1440×900,
1000×900 and 800×600, Tokyo Night and Day. Tasks: first launch, import, find,
read details, edit a playlist, prepare, mix, settings, export. Synthetic library:
12 generated tracks with tags and covers, 10 of them also in an imported library.
Source references are to `prototypes/oxidj-library-ui/src` at that commit.

## High impact

| # | Finding | Evidence | Decision |
|---|---|---|---|
| 1 | The library lists filename, folder and format. Title, artist, BPM and key are known but only shown inside a playlist. Search also ignores them. | [table](before-decks-1000-day.png), `view.rs:30`, `view.rs:2613` | Fix: title first (filename as fallback), artist, BPM, key; search all of them |
| 2 | There is no visible way to add music. The empty table points at "…", where a path must be typed. No folder picker. | [empty](before-empty-1440-night.png), [menu](before-menu-night.png), `view.rs:473` | Fix: Add music button, empty-state action, built-in picker |
| 3 | Import runs on the UI thread, so the window freezes; neither import nor analysis can be cancelled. | `app.rs:709`, `waveform_analysis.rs:49` | Fix: background import, progress bar, Cancel |
| 4 | Playlist actions are full-width buttons under the playlist tree, below the fold at 1440×900. | [playlist](before-playlist-night.png), `view.rs:1858` | Fix: move to a bar above the table and to the right-click menu |
| 5 | The playlist picker prints internal data such as `Target: [0, 1] ["Club nights", "Peak time"]`. | `view.rs:755`, `view.rs:905` | Fix: `Club nights / Peak time` |
| 6 | A double-click or Enter on a track does nothing. Arrow keys do not move the selection. Only one track can be selected. | `view.rs:2712` | Fix all three |
| 7 | Refused and failed actions appear in green, the colour for success. | `view.rs:1203` | Fix: one classifier for every notice |
| 8 | Decks show filenames, and `KEY —` even when the imported key is known. | [decks](before-decks-grid-1440-night.png), `decks.rs:3081` | Fix |
| 9 | Opening GRID adds a 46 px band across the window for five small buttons under one deck. | [decks](before-decks-grid-1440-night.png), `decks.rs:2150` | Fix: grid buttons take the place of that deck's pads; no height change |
| 10 | Loop, GRID, Load, SYNC and key-lock buttons are 20 px high, the range button 18 px, the tempo fader 16 px wide. | `decks.rs:1996`, `decks.rs:3126` | Fix: at least 24 px |
| 11 | At 800×600 the library keeps five rows and a 312 px table; filenames are cut. | [800×600](before-first-800-day.png) | Fix: more height for the table, narrower details |
| 12 | Tokyo Day warning, error and success text has 3.8–4.0:1 contrast. | `theme.rs:121`; [status bar](before-first-800-day.png) | Fix: text shades of at least 4.5:1 for every theme |

## Medium impact

| # | Finding | Evidence | Decision |
|---|---|---|---|
| 13 | Dialogs open top-left with different layouts, repeat unrelated notices and ignore Esc and Enter. | `view.rs:567`–`1096` | Fix: one dialog component |
| 14 | The "…" menu mixes typed paths, imports, analysis and design demos. | [menu](before-menu-night.png) | Fix: grouped menu; paths move to dialogs |
| 15 | Details starts with ID, filename and path. A playlist track gets a different, shorter panel without cues or waveform. | [playlist](before-playlist-night.png), `view.rs:2071` | Fix: music facts first, file facts last, same panel for both |
| 16 | Radii of 2, 3 and 4 px, seven text sizes, three selected-row styles, emoji as icons, blue "◀▶" emoji glyphs. | `decks.rs:3595`, `view.rs:1805`, `decks.rs:3255` | Fix: shared tokens and painted icons |
| 17 | Shortcuts are listed only in Settings. The status bar spends 200 px on three of them. | `view.rs:58` | Fix: F1 and a Shortcuts button |
| 18 | Settings tabs look unlike other choices, repeat their name as a heading, and the limiter is under Layout. | [settings](before-settings-night.png), `settings.rs:953` | Fix |
| 19 | Filters exist only for playlists, in a floating window behind an unaligned button. | `view.rs:2352` | Fix: same filter for both views |
| 20 | The playhead crosses the empty-deck text at 800 px. | [800×600](before-first-800-day.png) | Fix |
| 21 | No undo for playlist edits. | `view.rs:990` | Fix: undo the last edit (Ctrl+Z); removal still asks first |
| 22 | A dragged track shows only a cursor. Playlists are not drop targets. | `view.rs:246` | Fix: label at the pointer, drop on a playlist |

## Outcome

- High impact 1–12: fixed.
- Medium 13–22: fixed, with limits. The XML editor, custom palette and
  design previews keep their own windows. The XML editor is not part of the
  overlap and size tests. A few fixed text sizes remain where
  space is fixed, such as chip letters and 10 px mixer knob labels.
- Found while building and fixed: mixer knobs, faders and assign buttons were
  14–22 px, and muted deck text on Tokyo Day read at 4.0:1.
- Found in review of the first version and fixed: undoing the removal of an early
  track put it last; undo could change a replaced playlist that looked the same;
  some shortcuts worked behind dialogs; an import had no Stop before its first
  file was done; Details read the catalog on every frame; deck controls did not
  line up; TRIM had the other deck's color; table columns were cut off.
- Found while taking the last captures and fixed: with a folder typed but not
  confirmed with Enter, "Add this folder" added the folder listed before.
- Found in the second review and fixed: when a click and a key arrived in one slow
  frame, A, B, Enter, Delete, F2 or Alt+arrow could act on the track selected
  before the click. Now A and B load the selection made just before them. If one
  frame leaves open which track is meant, the key does nothing and has to be
  pressed again. A first fix that held input back for the next frame broke undo
  while typing and Ctrl+click; it is gone, input is never held or reordered.
- Found in the same round and fixed: a held A, B or Enter loaded again and again;
  Enter in a text field could also load a track; the Remove dialog did not name
  its track.

## Left out, with the reason

- **Playlists of tracks added from a folder.** Playlist entries point at imported
  library records (`library_members.track_position`). Folder tracks would need a
  schema change. The menu says so instead of failing.
- **Deleting a playlist.** The catalog has no such operation, so creating one
  cannot be undone. Needs a new guarded library function first.
- **Saving OxiDJ's key suggestion** or hot cues set on a deck. Both need new
  tables.
- **Opening another catalog from the app.** The path is fixed at start; switching
  touches decks, jobs and saved state. Separate card.
- **Asking before a playing deck is replaced.** A, B, Load and drag still replace
  it, as before. Double-click and Enter never pick a playing deck.
- **The Rekordbox XML editor.** Its 20 guarded forms stay as they are; only the
  way to open them changes.
