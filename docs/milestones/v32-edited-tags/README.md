# Edited file tags (v32)

Independently approved on `feature/edited-tags-v32`, task `t_a9f59f57`, at
`da6e9d99dcc580b9fd6b6010389c12396f8e8504`. Protected publication is authorized
by `t_1df54fb5`; installation remains owner-managed and is not part of that task.

## Accepted comparison (not exact audio identity)

A changed file at the same catalog path is eligible when its decoded waveform
has exactly the stored sample rate, sample count, samples-per-peak, waveform
format version and every peak, with a usable nonconstant signal. The stored
waveform must be bound to the catalog's OLD digest. There is no tolerance.
Mono averaging and 8-bit peak quantization can hide channel-balance or small
sample edits. This is the explicitly accepted **same-waveform heuristic**, not
proof of identical PCM. Constant/silent waveforms, missing/stale waveforms,
unsupported versions and decode failures cannot establish equivalence.

The source transition uses one IMMEDIATE transaction. Old-bound waveform,
grid, correction, hot-cue slots, key and artwork rows move to the new digest;
rows already bound to the new digest win (stores have one row per track, cues
one per slot). Operation receipts and imported Rekordbox metadata stay
unchanged. Own playlist links keep their stable catalog ID; their immutable
metadata snapshot and edit guards stay intact. The UI overlays current own-file
tags on both catalog and own-playlist rows; imported rows keep Rekordbox values.

Hashing and decoding run off the UI thread, outside SQLite's writer lock.
The final hash is bracketed by a size/mtime snapshot, rechecked inside the
transaction before and after mutations. Another change refuses the move;
transaction failure rolls it all back. This is not an adversarial filesystem
snapshot: a writer deliberately restoring both size and mtime is outside the
guarantee. Read-only and noncurrent-schema catalogs refuse reconciliation.

F5, deck load, Add music conflicts and Analyze use background checks. F5 first
stats each path and only hashes/decodes files whose byte length changed. An edit
inside existing tag padding can keep the same size: F5 does not detect it;
deck load and Analyze still hash and detect it. No mtime column or schema change
is introduced. Source batches expose progress and Stop (finish the current file,
skip remaining files), with typed kept/changed-audio/could-not-check counts.
Only actual identity moves count as kept; an unchanged run has no zero-count
summary. Deck loads and accepted cue saves take priority between batch files;
Stop never discards them, and progress counts only batch files. Application
exit abandons remaining batch files but drains accepted deck operations after
the in-flight check finishes. Analyze alone may
replace unprepared changed audio, discarding obsolete derived results and
recomputing; any saved cue or correction makes that fail closed.

Analyze sends each key/grid source check through the ordered cue worker, which
publishes its identity handoff before acknowledging the check. Estimation stays
on the independent analysis thread; deck work still gets a turn between checks.
Only the typed `SameWaveform` outcome aliases cue keys and migrates conditional
owners, session edits and Undo. `Replaced` (or an already-current catalog identity
whose transition this worker did not witness) rejects writes from old loaded
buffers. Those decks keep playing their old audio; a catalog refresh does not
silently change their identity. A fresh deck load can use current saved cues,
including when its UI list was stale, without rebinding the other deck.

Tag refresh retains previous title/artist text until the new batch arrives,
then renames loaded decks without reloading audio/cues, changing position, or
restoring an unverified key. A removed title resolves to the filename. Imported
Rekordbox display metadata remains authoritative.

## Executable evidence

`prototypes/oxidj-library-ui/src/deck_tests/edited_tags.rs` uses production egui
widgets and real FLAC/MP3 encoded nonmusical test signals in
`crates/oxidj-library/tests/fixtures/edited-tags/`. Existing six-second fixture
material was looped to 66 seconds with ffmpeg, preserving existing content,
so the production minimum-one-minute steady-grid correction guard is exercised.
No external music or recording is fetched. The edited FLAC control contains
changed sample regions; retagging code changes only container metadata.

The FLAC and MP3 tag-only and enlarged-ID3/embedded-cover checks assert exact
decoded sample counts and every peak, preparation retention, table refresh and
fresh-app restart. Widget paths cover F5, Add music, Analyze and deck load;
negative controls cover changed peaks and missing waveform. Ordered worker
checks exercise a pad pressed during checking, shared decks and clear/Undo.
A deterministic Analyze regression holds completion after the move, saves a pad
while analysis is still pending, and verifies both decks and a fresh-app restart.
Replacement and stale-list fresh-load controls ensure an old decoded buffer
cannot save a cue on newly adopted audio. A held tag-read regression checks both
deck names and unchanged positions before/after refreshed and removed titles.
Library regressions inject mid-transaction failure and same-length content/
mtime mutation after hashing, and save a cue through another connection.

Focused verification (full final-commit results are recorded on the card):

- `cargo test -p oxidj-library edited_tags`: exit 0, **8 passed**.
- `cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml --features jack edited_tags -- --test-threads=2`:
  exit 0, **16 passed**, including priority, Stop, exit/drain, the Analyze
  in-flight cue/restart regression, replacement refusal, stale-list fresh load,
  and held deck-title refresh/removal.
- Exact missing-file Analyze regression: exit 0, **1 passed** after restoring
  the plain unreadable-source message. The two reported cue races and held-title
  regression each failed before their production fix.
- The first final-commit full gate failed with four UI tests: one message
  regression and three explicit test deadlines (10/30/90 seconds). Host load
  average was 64 on 12 available CPUs; all three deadline failures pass in the
  complete edited-tags rerun above. Per lead authorization, one shared 600-second
  hang guard now replaces the cue/decode/job helper deadlines; behavioral
  assertions are unchanged, with no ignored tests or retry loops.
- `cargo xtask ci`: exit 0,
  `layers=ok fmt=ok clippy=ok check=ok [all pass]`.

Independent review in `t_a9f59f57` approved the exact commit above.
Independent `cargo xtask ci-full` exited 0:
`ci=ok test=ok ui-test=ok deny=ok [all pass]`; UI **515 passed, 4 ignored**.
The Analyze in-flight cue/restart, replacement refusal and nested import-summary
regressions passed. No real-music accuracy, playback or hardware evidence is claimed.

## Lead-supplied before/after captures

Both captures use the same synthetic FLAC, with its title changed outside the
app and then loaded on deck A: **Harbour Lights (Extended Mix) — Nadia Voss**.
They contain synthetic demo metadata only; no personal library or home paths.

**Before — v31:** the changed source refuses saved cues and the deck key;
the deck displays the cue-restore refusal, empty pads and no key.

![v31 refuses saved cues and key after the synthetic file is retagged](before.png)

**After — v32 at `95f8c86`:** cues 1–3, grid, **125 BPM** and **~4A** key
are kept, with the new title on the deck, table and Details. The notice reads
“Tags changed; cues, grid, BPM and key were kept.” These lead-supplied captures
predate the final import-summary regression fix; they are bounded visual evidence,
not an additional independent live-desktop test by the publishing reviewer.

![v32 keeps cues, grid, BPM and key and shows the new synthetic title](after.png)

## Rekordbox grid result supplied by the lead

Task `t_73bb9c0f`: installed OxiDJ `cc65ea6`, Rekordbox 7.2.19, five synthetic
tracks: steady computed grid, half-beat shift, +37 ms nudge, moved beat 1 and
imported control. After Import To Collection and re-export, every TEMPO anchor,
BPM, meter and bar position was identical: maximum difference **0.000 ms**, checked
independently from both XML files. Rekordbox wrote TotalTime one second lower
on each track. Auto-analysis BPM/Grid was **off**.

**Not tested:** playback, real music, CDJ/XDJ, analysis with BPM/Grid on. The
Rekordbox re-export contains the owner's collection and is not included here.
