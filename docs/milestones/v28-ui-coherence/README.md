# v28 UI coherence

Task `t_857234ea`, branch `ui/coherence-v28`. Findings and decisions: [AUDIT.md](AUDIT.md).

## What changed

- **Library:** title, artist, BPM and key first; search covers all of them and
  shows the result count. The library and playlists share one table, filter and
  details panel. `~` marks a BPM computed by OxiDJ; imported values stay preferred.
- **Loading:** Enter or double-click loads a free deck and never replaces a
  playing one. A, B, drag and the right-click menu choose the deck. Holding a load
  key loads once. If a click and a key reach the app in the same slow frame, A or
  B after the click loads the clicked track; in any unclear case, and for the
  table keys, the key does nothing and can be pressed again.
- **Playlists:** multi-select, add, create, remove, move, rename, drop on a
  playlist name, and undo of the last edit (Ctrl+Z). Undo restores the exact
  earlier order in one step, or changes nothing and says why.
- **Import and analysis:** folder dialog, background work, progress, and Stop from
  the first moment, also while files are still being counted.
- **Table:** only whole columns are shown; the Columns button counts those that do
  not fit. Playlist positions have their own column.
- **Decks:** loop row, CUE, PLAY and pads form one aligned block, in the same place
  with or without a track. TRIM and the crossfader side use the deck's own color.
  GRID replaces that deck's pads, so the row no longer grows. Buttons
  and mixer controls are at least 24 px. Track title and imported key are shown.
- **Settings:** tabs look like every other choice, the limiter is under Audio,
  theme choices are equally wide, and the window is as tall as the open tab.
- **Everywhere:** shared sizes, radii, icons and dialogs; refusals are no longer
  green; F1 lists the shortcuts. Shortcuts wait while a dialog, menu, the XML
  editor or a text field has the keyboard.

## Captures

Real release builds on the isolated Bot Screen, synthetic tracks and covers only,
no audio device. The after frames are unscaled window pixels without a pointer.

| View | Before | After |
|---|---|---|
| Empty library, Night | [before](before-empty-1440-night.png) | [after](after-empty-1440-night.png) |
| Playlist, Night | [before](before-playlist-night.png) | [after](after-playlist-night.png) |
| Decks with GRID open, Night | [before](before-decks-grid-1440-night.png) | [after](after-decks-grid-1440-night.png) |
| Main menu | [before](before-menu-night.png) | [after](after-menu-night.png) |
| 800×600, Day (after: decks loaded) | [before](before-first-800-day.png) | [after](after-decks-800-day.png) |
| 1000×900, Day (after: mixer open) | [before](before-decks-1000-day.png) | [after](after-mixer-1000-day.png) |
| Settings | [before](before-settings-night.png) | [after](after-settings-night.png), [800×600 Day](after-settings-800-day.png) |
| Add music | none | [after](after-add-music-night.png) |
| Mixer, 1000×900 Night | none | [after](after-mixer-1000-night.png) |

## Checks

`ux_tests.rs` drives the production UI with synthetic pointer and key events. One
test sweeps 800×600, 1000×900, 1280×720, 1440×900 and 1920×1080 in Night and Day
through the decks, mixer, library, menu and three dialogs. It checks clipping,
overlap and 24 px targets in the toolbar, action bar, status bar, decks and side
panels, and 4.5:1 for painted text. A second test does the same for all five
Settings tabs. Further tests check the deck alignment, equal positions for empty
and loaded decks, whole table columns, the Settings height, the deck colors in the
mixer, and that idle frames read nothing from the catalog. In short windows the decks, side panels and Settings scroll. The
XML editor is not part of the overlap and size check. egui draws the cross in the
Settings title bar at 14 px; the Close button is its full-size equivalent.

Export ran on the live app: 10 synthetic tracks, 1 folder and 3 playlists, and the
written XML parses with the same counts.

A private density check on a disposable copy of a real library (about 4,000
tracks) showed no layout problem. Its capture stays out of the repository.

Not checked: a screen reader, a real audio device, and a double-click on the live
app (the input tool could not send one). A widget test covers double-click.

## Changed assertions

- Removed wording now uses the new text (for example `Confirm removal` → `Remove`).
- File-column gestures select those columns first; they are hidden by default.
- The CROSSFADER caption is gone. Its toggle and the A/B ends are checked instead.
- The mixer is never narrower than 160 px, room for six 24 px buttons.
- Knob tests aim at the knob inside a hit area that now includes its label.
- Below 1000 px the details panel is 264 px wide instead of 320 px.
- The limiter tests open the Audio tab instead of Layout.
- Three technical notes in the export dialog became one plain one.
- TRIM was pinned to the theme color, which was the other deck's color. It now
  has its own deck's color and differs by its square shape.
- The timer icon and the cover as tall as the row beside the mixer are gone; the
  tests check the new positions instead.
- `Nav` is now `Library`, and `NO AUDIO` is `No audio output`.
- Two Settings size tests use a tab or drag that fits the shorter window.

The catalog seed is the ignored test `seed_v28_capture_catalog`; the generated
audio itself is not committed.
