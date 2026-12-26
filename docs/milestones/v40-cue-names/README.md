# Pad names and colours (v40)

Candidate on `feature/cue-names-v40`, task `t_79fb4c0c`, base `4e47de9`.
Stage 1 is `6024300`; stage 2 completes display/export and the lead's dialog
polish. Independent review is pending. No new dependency or library format
change: format 15 already stores the complete saved cue/loop value.

## Use

Right-click a set **saved** pad → **Name and colour…**. The shared dialog names
the hot cue/loop, song and start time. The name field starts focused. Enter
saves, Esc/Cancel discard; all deck/pad shortcuts stay blocked while open.
Imported pads show a disabled entry with a read-only reason.

Names lose control characters, are trimmed, and are limited to 64 Unicode
characters (not bytes); empty means no name. Start/end are never changed.
Default restores that slot's default colour. Eight named colours are offered:
Red, Orange, Yellow, Green, Cyan, Blue, Purple, Pink. Nine equal square swatches
have full accessible names/tooltips; the selected one has a contrast-ink check,
a focus-colour ring and its colour name below. Default is first and shows the
slot's own default colour. Existing other RGB values display as Custom until
changed, without converting them on a name-only edit.

The full name is in pad tooltips, accessible names and waveform hover labels.
Named pads at least 30 px tall use two lines: small number at top left and
a centred 10 px name across the full width below it, with 2 px inner margins.
Shorter pads show only the number; long names ellipsize without changing geometry.
Detail waveform names require either the whole name or three characters plus
ellipsis; overview names appear only when they fit whole. Labels stop at the
next marker or right edge; neither waveform paints a lone ellipsis. Unnamed and imported pads keep
previous appearance. Both detail and overview use saved RGB, including loop
regions, with `ink_on` text. Active manual/scaled ranges remain independent.

## Persistence, stale edits and undo

The existing source-bound cue FIFO carries metadata edits too: no file reads,
SQL or new threads in the frame path. The popup compares the full opened pad
and loaded source identity before queueing. The worker repeats a full-value
compare-and-swap inside the same immediate transaction as identical-copy
writes. A changed pad is kept, with a plain refusal, never blindly overwritten.
Busy writes retain order under the existing Rekordbox-update retry policy;
accepted pending metadata edits can be cleared and restored in that queue.

Ctrl+Z uses the latest cue/playlist edit order. Metadata undo requires the full
post-edit pad and source identity, and repeats the guard in storage. A failed
newest undo consumes the key without undoing an unrelated playlist operation.
Clear/undo retains the complete name/RGB/range. There is one session-only cue
undo slot, not a history stack. Save notices are emitted only after worker
acceptance; restore notices distinguish metadata edits from cleared pads.

Existing tag-rebind and vendor-library-update paths preserve the complete
value. Imported marks still win read-only slots, without deleting local pads.

## Export

No serializer rewrite: the existing export overlay carries saved Name and
Red/Green/Blue for hot cues and Type 4 loops, preserving exact endpoints.
Imported slots win unchanged. XML escaping and Unicode are tested with
`Drop & <火> "' 🎧`; absent name/colour retain existing export semantics.

## Executed evidence (synthetic only)

- Stage 1 fast gate: exit 0,
  `layers=ok fmt=ok clippy=ok check=ok [all pass]`.
- `cargo test -p oxidj-library cue_metadata_compare -- --nocapture`: 1 passed,
  concurrent writers through an identical copy produce exactly one CAS winner.
- `cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml cue_names -- --test-threads=2`:
  8 passed. Real production widgets cover cue/loop save and metadata undo,
  clear/undo/restart, both decks, identical copies, six-second update lock/FIFO,
  same-audio tags, library update, Enter/Esc, shortcut ownership, disabled imports,
  all eight swatches/Default, accessible toggle state, Unicode length,
  stale popup, stale storage and stale undo. Painted-shape assertions cover
  pad/detail/overview colours, loop regions, labels, ellipsis and full tooltip.
  The normal-layout readability regression checks complete Drop/Break labels,
  a bounded ellipsized 64-character name, top-left numbers and no lone waveform
  ellipsis. Its first fixture attempt correctly refused editing an imported pad;
  it passes using saved slots 4–6.
- `cargo test -p oxidj-cli --test library_import_export`: 33 passed, 1 ignored.
  The actual CLI's XML is decoded independently with quick-xml, including exact
  Name/RGB, loop endpoints, unchanged imported marks and the frozen imported-only
  byte baseline.
- `cargo build --manifest-path prototypes/oxidj-library-ui/Cargo.toml --locked --features jack`:
  exit 0 (normal non-test production build).
- Final `cargo xtask ci` and background `cargo xtask ci-full`: see the stage-2
  commit body and card for exact results; no full-gate success is implied here.

The busy regression first failed when its synthetic lock omitted the active
update guard (ordinary saves retain the existing five-second ceiling); it
passes with the real update guard across six seconds. The selected-swatch
regression initially queried `is_selected`; egui exposes WidgetInfo selection
as AccessKit `toggled`, and the assertion now verifies that actual property.

## Not run / not claimed

Lead owns final pictures and real Rekordbox import/re-import. No installation,
push, real-library edit, new vendor qualification, hardware or platform claim.
The lead separately reports a stage-1 Bot Screen check of menu/key ownership,
Purple + Enter, unchanged position and Ctrl+Z; that predates stage-2 polish.
