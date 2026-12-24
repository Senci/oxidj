# v31 — Saved local key suggestions

Independently approved on `feature/saved-key-suggestions-v31`, task `t_26d26dbc`,
at `bb706c5efafcc6e8651aa05403d7361d8b2833b7`.
Protected publication: `t_2d63f77b`; installation is owner-managed, not part of
that merge-only task.

## Product contract

- Schema 14 adds `track_keys` with track ID, source SHA-256, algorithm and a
  nullable key code. Null means a completed abstention, not missing analysis.
  Migration, rollback, preflight and newer-schema refusal remain enforced.
  Older versions cannot open the library after migration to format 14.
- Single/bulk Analyze saves key and grid outcomes independently. Same source and
  algorithm reuse results without decoding; changed audio recomputes. Stop keeps
  finished results. The estimator itself is unchanged.
- Imported labels always win and remain verbatim. Otherwise table/deck display
  `~4A`; Details shows **4A, F minor** under **OxiDJ key suggestion**, with
  **Suggested by OxiDJ, not from Rekordbox** in its tooltip. Long imported deck
  labels ellipsize inside the pitch column; hover keeps the verbatim label.
  Folder playlist entries resolve the same catalog suggestion.
- Search includes the displayed text (`4A` matches imported and suggested labels).
  Sort uses the Camelot wheel, 1A, 1B, 2A … 12B, then other spellings, empty last;
  the suggestion marker does not affect order.
- Reload performs one key query, no media verification worker. Catalog-digest
  currency matches computed BPM; offline/restart display remains available.
  A real deck load reuses the saved-cue digest check and hides a suggestion on
  proven changed audio. Missing media alone is not evidence of changed content.
- Unanalyzed includes available BPM-only tracks lacking an imported key or saved
  result for the current algorithm/catalog identity. A saved abstention is done.
- XML never exports suggestions. Its bytes remain identical with/without saved
  keys, and CLI/UI report the count of recorded confident suggestions omitted.

## Verification

Focused production-widget command:

```sh
cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml saved_key_tests
cargo test -p oxidj-cli --test compare_keys
```

PASS: seven actual-egui tests cover restart/first settled frame, search, Details,
decks, imported precedence, folder-playlist lookup, offline display after files
are removed, playlist edit/reload without a key audio worker, musical sorting,
BPM-only catch-up and abstention, changed-audio deck rejection, independent save
failures, bulk Analyze/Stop persistence, and export omission notices. The
restart/Details test checks the short value and full hover attribution. A separate
real-deck-widget regression proves long imported keys stay within the pitch
column without overlapping time/fader in compact and tall layouts, mirrored
and unmirrored, while the original label remains unchanged.
PASS: CLI regression covers all relation counts, absent versus unavailable
(missing/undecodable) audio, unrecognized labels, unchanged database bytes and
sidecar listing, and byte-identical XML with/without suggestions.
Storage/application/core tests also cover migrations, source/algorithm cache
reuse and all 24 Camelot labels; these run in the full gate.

Tier 1: exit 0, `layers=ok fmt=ok clippy=ok check=ok [all pass]`.
Independent `cargo xtask ci-full` exit 0:
`ci=ok test=ok ui-test=ok deny=ok [all pass]` (UI: 498 passed, 4 ignored).
The long-key deck-widget and restart/Details regressions passed, as did
`git diff --check` against the approved base.
These are synthetic functional checks, not real-music estimator-accuracy proof.

## Read-only comparison on real music (lead)

```sh
cargo run -p oxidj-cli -- catalog compare-keys --db /absolute/path/to/closed-catalog.sqlite
```

Use a **closed, checkpointed current-schema catalog or closed SQLite backup**.
The report refuses newer/older schemas and nonempty WAL/rollback journals; it
uses immutable read-only SQLite to avoid creating even WAL/SHM sidecars. Do not
run against a live database. No migrations, reference creation, analysis storage,
media writes, titles or paths appear in the report. Failures use generic text.
It hashes readable local audio, reuses source/algorithm-matched saved suggestions,
and otherwise computes a suggestion in memory only, checking the source again.

`Compared` is the sum of Equal, Relative, Fifth, Other and Absent. Absent means
no confident estimator result. Missing/unreadable/undecodable/changing audio is
Unavailable. UnrecognizedImported counts nonempty imported labels the parser
cannot interpret, separately from Other; these are classified before audio IO.
Own-track rows and empty imported labels are excluded. Imported labels are
comparison references, not ground truth. Real-music judgement is pending and
must not be inferred from injected key results in tests.

## Captures (lead-owned, synthetic)

- [Night](night.png): synthetic demo library with imported and suggested keys,
  loaded decks, and Details showing the suggestion's Camelot key and name.
- [Day](day.png): search for `4a` finds imported `4A` and suggested `~4A` rows;
  decks and Details are empty in this capture.

Both captures were inspected for privacy: synthetic demo metadata only, no home
paths. No hardware/vendor interoperability claim is made.
