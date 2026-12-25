# v34 — Export saved hot cues

Implementation: `feature/export-saved-cues-v34`, task `t_d181ec40`.
Independent review is pending. No schema or dependency change.

## Behavior

Both **Export catalog XML** and `catalog export-library-xml` always include
current saved hot cues, with no switch. This applies to imported tracks and
playlist-used own folder tracks; it does not add unused catalog tracks.

- A saved slot 1–8 becomes `POSITION_MARK` Type `0`, Num `slot - 1`, an exact
  millisecond Start, an empty Name, no End and no colour.
- Imported hot cues **and loops** occupy their slot first. Their bytes and order
  are preserved; saved cues in those slots are counted as held back, not written.
  Memory cues stay untouched. Added saved marks follow imported marks, by slot.
- Own tracks use their own cues first, else the lowest-ID identical holder.
  Imported rows prefer the lowest linked ID with its own cues, else the
  lowest-ID holder among their identical-content groups. A whole cue set is
  selected, not a per-slot merge.
- Identical means catalog SHA-256 **and byte length**. Only cue rows bound to the
  current catalog digest participate. Older differing holder sets are preserved;
  conflicts count distinct exported `(digest, length)` songs, not XML rows.
- The library resolves effective sets in one bulk SQL read, with group conflicts
  computed once in memory. Export does not read audio, rehash files or change the
  catalog. Currency means current **catalog** identity, not proof about an
  unexamined file on disk.
- `--drive`-omitted own tracks contribute no cue/track/held-back/conflict counts.
  With no current saved cues, the existing XML writer's output is byte-identical.
- Saved marks are added to the export snapshot **before** serialization and
  `verify_export`, not patched into the produced XML afterwards.

The CLI always prints:

```text
SavedHotCues: 12 on 4 tracks; 2 held back by imported marks; 1 songs with differing copies
```

The app reports only nonzero parts, with singular/plural forms:

> 12 hot cues on 4 tracks exported. 2 kept back: Rekordbox already uses that pad.
> 1 song has different cues in its copies; the first copy's were used.

With no saved cues there is no extra cue sentence. Tracks counts refer to rows
receiving at least one saved mark; a row whose saved cues are all occupied only
contributes to the held-back count (and any song conflict).

## Reproducible synthetic evidence

- `cargo test -p oxidj-library bulk_effective_hot_cues`: table of own, fallback,
  identical/differing holders, stale digest and equal-digest/different-length
  groups; fixture uses the library test connection, not a system SQLite binary.
- `cargo test -p oxidj-application cue`: imported fallback, own peer fallback,
  cue/loop collisions, unchanged ordered imported mark bytes and memory cue,
  exact saved times/slots, drive omission, baseline writer byte equality and
  unchanged catalog bytes/snapshot.
- `cargo test -p oxidj-cli --test library_import_export saved_hot_cues_cli_report`:
  real CLI report, imported and own tracks, drive omission, independent quick-xml
  decoder compares every ordered mark attribute, including absent colour/End.
- `cargo test -p oxidj-cli --test library_import_export imported_only_export_bytes`:
  frozen no-cue XML fixture.
- `cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml saved_cue_`:
  actual pad widget save, await persistence, actual Export button, exact XML mark;
  linked-copy priority, own holder, stale digest, distinct-song conflict count,
  singular/plural/nonzero-only notices and occupied-slot notice.
- Existing `catalog_export_ui_action_writes_imported_library` proves the no-saved-
  cue notice stays silent while the independent whole-tree XML oracle is unchanged.

Library policy was RED with a missing bulk method (exit 101), then GREEN.
Two widget notice regressions were RED before the wording fix (exit 101), then
GREEN. A disabled-overlay mutation made the three application regressions and
CLI regression fail (exit 101); restored implementation passed. These mutation
checks are regression sensitivity evidence, not a reconstructed pre-feature run.
Focused commands above passed, exit 0. `cargo xtask ci` passed with
`layers=ok fmt=ok clippy=ok check=ok [all pass]`.
The final clean-commit background `cargo xtask ci-full` result and exact commit
are recorded in the card handoff, followed by independent review.

## Not demonstrated / out of scope

Real Rekordbox import is a separate lead step and has **not** been run for this
change. XML structure/round-trip tests do not establish vendor acceptance.
No real library, media device or hardware was accessed. No push, merge, install,
new saved loops, cue naming/colour editor or imported-mark editing is included.
