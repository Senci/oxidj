# Tidy playlists (v37)

Status: built by GPT-6.1 Sol, independently reviewed and approved by GPT-6.1 Terra
at `44770a367ae571131e792c876fb5012780e4707c` (task `t_bca69ce9`). No library format change.

| Before (v36) | After (v37) |
|---|---|
| ![v36 playlist menu](before.png) | ![v37 menu, new folder, moved playlist](after.png) |

Synthetic demo library, release builds.

## What the library UI does

- Right-click a playlist: **Open**, **Rename…**, **Duplicate**, **Move to…**, **Delete**.
- Right-click a folder: **New playlist folder inside**, **Rename…**, **Move to…**, **Delete**.
- The small **+** beside **Playlists** makes a folder, including in an empty tree.
- A duplicate is named **Name copy**, **Name copy 2**, etc., inserted immediately
  below its source, and opened. Ordered membership and repeated songs are kept.
- Drag a sidebar row onto the middle of a folder to put it inside. Drag onto
  the top/bottom edge of a row to insert before/after it; the insertion line
  starts at the destination level's indent. The lower edge of an expanded folder
  with children inserts first inside it. Dropping where the row already is makes
  no writes, notice or new Undo entry. **Move to…** also lists folders and **No folder**.
- A folder cannot move into itself or its descendants. A same-named sibling
  is refused instead of being overwritten or silently renamed.
- **Delete** and **F2** act on the focused sidebar row. The context-menu key
  or **Shift+F10** opens its menu. Home/End, arrows, Page keys and Ctrl+A retain
  the existing track-table navigation/selection behavior; simultaneous click
  and edit keys do not edit an unintended row.

Playlist deletion is immediate, with a notice and **Undo**. A non-empty folder
asks for confirmation with its recursive playlist count and states that songs
stay in the library. An empty folder deletes immediately. Folder expansion is
keyed by node id and identity token, so moving/renaming it does not transfer its
fold state to another folder at the old path.

The existing single **Undo** button and **Ctrl+Z** take back the latest playlist
edit. They share the existing ordering with cue-clear undo; this is not a new
undo history. The slot is session-only, not persisted across restart. The edited
tree itself is persisted. Undo restores names, order, duplicate memberships,
node ids and identity tokens exactly, but refuses without writes if any tree row
has changed since the edit. The open playlist follows its identity after edits
and undo; if it no longer exists, the view becomes All tracks. A tree-only
refresh does not reload decks or change matching settings.

## Data and interoperability boundary

`crates/oxidj-library/src/playlist_tree.rs` owns the five tree operations and
restore. Each mutation takes one IMMEDIATE transaction, compares the full
observed `library_nodes`, `library_members` and `library_node_identity` snapshot,
then writes only changed tree rows. Foreign-key deferral permits atomic parent
moves/restoration; transient NULL parents avoid sibling-order collisions. New
insert-trigger identity tokens are replaced with the captured originals during
restore in that transaction. Errors roll back the transaction.

No schema change, new dependency, audio access, catalog-row deletion, cue/grid
change or own-track deletion is involved. Editing and undo refuse with the
existing reason while Update from Rekordbox is saving. **Deleting an imported
Rekordbox playlist is not a tombstone: the next Update from Rekordbox offers it
again as new if it is still in that source.** Moves/renames similarly change the
path used for comparison. XML export reads the current saved tree, so moves and
deletions are reflected in it without removing songs from the collection.

## Verification

Synthetic only; original media and the owner's library were not accessed.

- Library tests cover every edit and exact undo, empty trees, duplicate member
  occurrences, copy numbering/adjacency, cycles, name clashes, invalid input,
  stale node/member/token states, injected write/undo rollback, unchanged
  non-tree rows and a deleted source playlist offered as new on update review.
- Production-widget tests drive real menus, dialogs, confirmation/cancel,
  duplicate/open, Delete/F2/context-menu keys, the empty-tree + button,
  drag-into-folder and insertion-edge moves, identity-based fold state, undo
  button/Ctrl+Z, restart persistence, stale refusal and update write-pause.
  The write-pause test holds a deterministic update-state channel; it is not
  evidence of vendor software or an actual concurrent Rekordbox writer.
- Two XML exports after a production-widget move and deletion are independently
  parsed with Python ElementTree to check hierarchy, duplicate memberships,
  removed nodes and retained collection.

Commands:

```sh
cargo test -p oxidj-library playlist_tree
cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml playlist_tree_tests
cargo xtask ci
cargo xtask ci-full
```

Focused evidence: 9 library tests and 15 production-widget tests pass (exit 0).
The widgets also check heading left-edge alignment, named notices and undo text,
indented insertion lines, first-inside drops, preserved Undo on a redundant drop,
and zero SQL updates even when stored sibling orders have gaps. Rename cancel and
confirmation on a different root/nested playlist preserve the open playlist and
selection. Both lists use the primary press event position (not the final pointer
position) to capture their drag source. Widget gestures cover separate frames,
batched press/moves, and a complete press/moves/release in one frame, including
empty-space presses moving over rows; the song source and selection agree.
Approved code: `cargo xtask ci-full` exit 0, run by the reviewer: ci=ok test=ok
ui-test=ok deny=ok [all pass]; UI 565 passed, 4 ignored. The builder's parallel run
on the same commit failed one v36 test, which assumed fewer than 250 ms between two
frames; only that test was corrected afterwards (no app change).

App check by the lead (Bot Screen, machine load about 32): 6 of 6 playlist drags and
7 of 7 song drags took the pressed row, from slow moves down to no pause and 1 ms
steps; every undo was exact. Duplicate, new folder, delete and restore of a full
folder were checked on earlier commits of this branch. Rename with another playlist
open and the keyboard menu are covered by widget tests only.

Known limit: a row cannot be dragged behind an open last folder; use **Move to…**.
Rekordbox application import, hardware,
other platforms, real-library and scale qualification are NOT RUN here.
