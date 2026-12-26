# MVP Milestones

Condensed 2026-11-02. Full prior text (per-increment M4 evidence, pre-alpha archive index, B1/B2 and F-09 notes, sequencing): [docs/history/mvp-2026-11-02.md](../docs/history/mvp-2026-11-02.md). Current stage and gates: [plan/STATUS.md](STATUS.md). Product proof (idea.md MVP): *import a real DJ library, manage it safely in OxiDJ, export it again, and continue using compatible DJ software/hardware without unexpected metadata loss.* The MVP is library-first.

## Pad names and colours v40 — pending independent review

Saved cues and loops have a shared name/colour dialog, eight swatches plus
Default, exact guarded undo and full-value ordered writes. Metadata survives
restart, both decks, identical copies, edited tags and vendor-library update.
Saved names/colours appear on pads and both waveforms, with readable ink and
ellipsis/full tooltips. XML retains Name/RGB including special characters and
emoji; imported-only bytes stay unchanged. No dependency or format change.
Seven focused UI regressions and independent CLI XML checks pass; final gates
are on task `t_79fb4c0c`. Pictures/vendor check remain with the lead.
[Rules and evidence](../docs/milestones/v40-cue-names/README.md).

## Reliable clicks and press-time controls v39 — independently approved

Task `t_72c3ddb7`: shared unlimited click duration avoids slow-frame losses;
pads, Play and loop controls act once on primary press. No format/dependency
change. Production-widget matrices and delayed drag regressions cover the
contract; full UI suite passed (585, four ignored) and the lead reports 48/48
native Bot Screen pad presses registered once. Review rework preserves press-event
Shift independently of final frame modifiers (12 focused regressions pass);
approved at `6b7e4a5` with the full gate passed. Touch long-press
menus are a documented limitation. Name/colour editing remains deferred, not
part of this increment. [Rules and evidence](../docs/milestones/v39-pads-on-press/README.md).

## Saved loops v38 — independently approved

Empty pads save the active range; loop pads recall/toggle without changing
play state, and cue pads leave loops. Complete values persist through workers,
undo, restart, identical copies, edited tags and Rekordbox update. Imported
loops remain read-only. XML writes Type 4 with exact endpoints and separate
loop counts; imported slots win. Format 15 keeps old cue rows but **older
versions cannot open the upgraded library**. No new dependency; name/colour
editing deferred beyond v39. Three stages on `feature/saved-loops-v38`, task
`t_538a6343`; approved at `61e936b` with the full gate passed.
[Rules and evidence](../docs/milestones/v38-saved-loops/README.md). Real
Rekordbox validation follows separately.

## Tidy playlists v37 — independently approved

Guarded delete, duplicate, move, folder creation/rename and exact undo; sidebar
menus, keys, drag/reorder and safe non-empty-folder confirmation. XML reflects
saved edits and imported deletions can return as new on Rekordbox update.
No format change. Synthetic library and production-widget coverage implemented;
Approved at `44770a3` with the full gate passed (`t_bca69ce9`). [Rules and evidence](../docs/milestones/v37-tidy-playlists/README.md).

## Matching songs v36 — independently approved

The Fits deck filter suggests songs by tempo and key, not a promise that songs
mix well. Approved at `ac6f300`; the full gate passed twice.
[Rules and limits](../docs/milestones/v36-matching-songs/README.md).

## Update from Rekordbox v35 — independently approved

Review-first updates of the open library preserve OxiDJ preparation, identities,
missing songs and own-only playlists. Different playlists stay unless selected;
unique normalized locations and unique folder/name paths are required. No schema
change. UI/CLI share source guards, one transaction and a verified local safety
copy before reserving the writer; repeat updates do not write. Review warns of
imported cue removal and potentially older exports. Per-component staging avoids
unchanged child writes; the app cue FIFO retries locks and flushes on close.
Synthetic 1.169 GB all-title-change scale and all-1,331-child-change real-worker
cue coverage, locked pad→immediate close→restart and audio guidance implemented;
full gate passed for builder and reviewer. Measured on private real-size copies;
no vendor-application or hardware claim, not installed.
[Rules and limits](../docs/milestones/v35-update-from-rekordbox/README.md).

## Export saved hot cues v34 — independently approved

Every CLI/app XML export includes current saved hot cues, preserving imported
slot precedence and existing mark bytes/order. Copy selection matches the pads;
conflicts count songs. One bulk query, no media reads or catalog writes. Full
gate and independent review passed; real Rekordbox 7.2.19 kept every synthetic
pad and time exactly and updates changed cues on re-import. Hardware not run.
[Evidence and limits](../docs/milestones/v34-export-hot-cues/README.md).

## One row per song v33 — independently approved

Identical-byte catalog copies are grouped without deleting catalog references.
Conflict-preserving preparation, selection and playlist behavior have synthetic
coverage; the final full gate and independent review passed.
[Rules and limits](../docs/milestones/v33-one-row-per-song/README.md).

## Edited file tags v32 — independently approved

Same-waveform reconciliation atomically moves the file identity and old-bound
preparation without changing imported metadata or own-playlist guards. New-digest
rows win. The accepted heuristic compares every peak, format, sample rate/count
and samples-per-peak; it is not exact audio identity. Prepared tracks fail closed
without usable proof; Analyze can adopt different unprepared files. Background
F5 is size-only (same-size padding edits need deck load/Analyze); Add music has
progress/Stop and typed counts, deck requests get priority, and exit drains
accepted cues without completing the remaining batch. Eight library tests and
production-widget regressions cover FLAC/MP3 tag/cover/restart,
rollback, concurrent writes, priority and shutdown. Analyze checks share the cue
worker's ordered handoff; only SameWaveform aliases loaded edits. Replacement or
unwitnessed transitions refuse old-buffer writes; explicit fresh loads still
resolve current cues. Tag refresh keeps prior text pending and renames both
decks in place without changing transport, with removed-title fallback.
`cargo xtask ci` exit 0: `layers=ok fmt=ok clippy=ok check=ok [all pass]`.
Independent review (`t_a9f59f57`) approved
`da6e9d99dcc580b9fd6b6010389c12396f8e8504`; independent `cargo xtask ci-full`
exit 0: `ci=ok test=ok ui-test=ok deny=ok [all pass]` (UI: 515 passed, 4 ignored).
Lead synthetic before/after captures show the retagged file loaded on deck A:
v31 refuses cues/key; v32 keeps cues, grid, BPM, key and the new title.
Protected publication: `t_1df54fb5`; installation remains owner-managed.
[Evidence and limits](../docs/milestones/v32-edited-tags/README.md).

Lead-supplied v29 result (`t_73bb9c0f`): Rekordbox 7.2.19 retained all five
synthetic grids with 0.000 ms maximum anchor difference, BPM/Grid auto-analysis
off; TotalTime one second lower. Playback, real music, CDJ/XDJ and analysis
with BPM/Grid on remain untested.

## Saved key suggestions v31 — independently approved

Schema 14 persists source/algorithm-bound keys and no-confident-key results.
Single/bulk Analyze saves grids and keys independently; Stop keeps completed
work and unchanged sources reuse results. Imported keys take precedence without
mutation. `~Camelot` suggestions appear in library, folder playlists and decks;
Details gives the short key/name and hover retains attribution. Long imported
deck labels ellipsize without changing stored values or overlapping controls.
Musical sorting and search
include suggestions. Reload uses one catalog-only query (same currency rule as
computed BPM); offline/restart display needs no audio hash worker. The existing
real deck-load digest check hides proven changed-audio suggestions; Analyze
recomputes them. BPM-only libraries catch up through Unanalyzed. Suggestions
remain local: XML bytes are unchanged and omissions counted. The aggregate-only
no-write `catalog compare-keys --db PATH` uses a closed checkpointed catalog.
Seven focused production-widget tests and the CLI byte/no-write regression pass;
Independent review approved `bb706c5efafcc6e8651aa05403d7361d8b2833b7`;
`cargo xtask ci-full` exit 0, `ci=ok test=ok ui-test=ok deny=ok [all pass]`
(UI: 498 passed, 4 ignored). Lead synthetic day/night captures are included.
Real-music accuracy judgement remains pending. Library format 14 cannot be
opened by older versions after migration.
[Evidence and report instructions](../docs/milestones/v31-saved-keys/README.md).
No estimator tuning or new vendor/hardware qualification. Protected publication:
`t_2d63f77b`; installation is owner-managed and not part of that task.

## Folder playlists v30 — independently approved

Folder-only libraries can now create root/nested playlists and mix folder and
imported tracks through context menus, multi-select and drag, with guarded edits,
duplicate order and Undo. Schema 13 adds an identity-bound own-track mapping;
All tracks remains deduplicated and decks keep the catalog's cues/grids/analysis.
A later library import refuses while any playlist/folder exists; with an empty
tree only orphan own metadata is reclaimed transactionally, not catalog tracks.
Export includes only playlist-used own tracks after imported rows and preserves
imported-only bytes. Own grids use current eligible analysis/corrections without
the computed-grids opt-in. One export device must be established first: a single
linked imported `/Contents/` root, or (without device-relative imports) a single
mount among used own tracks. Unlinked/multi-root imports and multi-mount own
libraries leave it unknown. Only on-device paths support `--drive`; others keep
absolute native URIs without it, or are omitted with their memberships and named
with it. CLI/UI explicitly explain when the drive could not be determined. Optional
unknown metadata stays absent; the title uses the displayed tag/filename fallback.
Synthetic real-widget/library/CLI evidence and capture index:
[docs/milestones/v30-folder-playlists/](../docs/milestones/v30-folder-playlists/README.md).
Independent review approved `f4bcce001b532bd158f7da1fe123007459ff2a5c`;
`cargo xtask ci-full` exit 0, `ci=ok test=ok ui-test=ok deny=ok [all pass]`
(UI: 490 passed, 4 ignored). Publication/install: `t_71e013d1`.
No new vendor/hardware qualification is claimed.

## Milestones

| Milestone | Acceptance | Status | Evidence pointer |
|---|---|---|---|
| M0 Bootstrap/research/tooling | Workspace, tiered gate (`cargo xtask ci`/`ci-full`), layers guard, licence gate, accepted ADRs. | Complete | history STATUS "M0-09 Verification Summary" |
| M1 Library core | Revised local contract below. | Complete for revised local contract; 500k qualification NOT READY | `oxidj-library` + CLI tests; closeout below |
| M2 Filesystem import | Revised local contract below (WAV/MP3/FLAC). | Complete for revised local contract | closeout below; `docs/layers-policy.md` |
| M3 Usable library UI | Revised local contract below. | Complete (provisional prototype); production GUI/accessibility/500k/60fps NOT DEMONSTRATED | `prototypes/oxidj-library-ui/REPORT.md` |
| M4 OneLibrary/Rekordbox interoperability | Reviewed synthetic fixtures, read-only PDB/OneLibrary previews, guarded XML edit/export with independent F-02/F-07 oracles; native/vendor compatibility and ADR-005 qualification. | In progress; synthetic only | `xtask/tests/f02_*`, `f07_*`, `f09-operation-provenance.json`; `docs/milestones/pre-alpha-NN/` |
| M5 DJ metadata | Cues, loops, beat grids, key. | Complete for this listed local UI scope: read-only imported cue/loop Details (`91d8417`), verbatim imported-key Details (`8be1dac`), and imported beat-grid display in reviewed W6 waveform UI. Focused actual-egui regressions and unchanged-catalog checks pass. Vendor/hardware qualification is separate and NOT DEMONSTRATED. | idea.md |
| M6 Analysis | Musical/technical analysis workflows. | In progress: waveform peaks + view reviewed (`7e8968d`..`107f656`); smooth vector envelopes and bar/beat lines from the imported beat grid (W5b/W6, provisional UI); BPM/beat-grid/key analysis reviewed and installed on local master (`cd6a8fe`): synthetic PDB-imported catalog → `catalog analyze-tempo`, computed grid persisted on matched audio-reference identity, key suggestion displayed; injected storage failure is surfaced. Imported-reference UI background waveform analysis reviewed and audited (`3b7423c`, `c4b4ad9`, `16f3765`, `e8dd936`): only `Imported` report rows queue; synthetic report-selector coverage excludes conflict/unreadable/unchanged/unsupported outcomes; held-worker frame progress, failure counts, completion reload and repeat-import receiver retention are covered. Bounded inspection-only step-tempo feature (`7cb9bfe`, `fc117c5`, audit fix `9065518`): explicit-file `inspect-step-tempo`, separate constant/variable/refusal result, synthetic 100–160 BPM / 8–180 s / at most two changes; Sol audit/fix-all and independent final review approved, `cargo xtask ci-full` passed, and installed after approval. Not routed to persistence/export/SYNC. Zoomed deck-detail peaks increased to 1,200/s (`078816a`); synthetic scrolling one-bar transient regression and storage/timing comparison passed; legacy low-resolution peaks can be upgraded with `catalog analyze-waveform --db DB --refresh [--track-id ID]` (`413a548`, `0cb829d`, `7136836`); omitting `--track-id` refreshes the full catalog, and refresh rereads audio and increases derived storage. Synthetic targeted/bulk upgrade and failure-preservation tests passed; UI callers preserve non-refresh behavior. End-to-end vendor accuracy, native display, a11y and GPU/presented FPS NOT DEMONSTRATED | idea.md, ADR-004 |
| M7 MVP interoperability proof | Real-library import, safe management, export, continued use in compatible DJ software/hardware without unexpected metadata loss. | In progress: slices 1-3 reviewed (`40b0631`, `219dcb7`, `eac045c`); slice 4 `--drive`; slice 5 opt-in computed-grid export (`d295fc4`); slice 6 catalog root-playlist creation reviewed and installed (`0bbdc96`); slice 7 append members to an existing root playlist reviewed and installed (`ca518c5`); slice 8 root-playlist member reorder reviewed, Sol-audited and installed (`a5af0e0`, `a5f73f1`; details in `docs/history/status-2026-11-30.md`). Further merged slices: imported-folder playlist creation (`3003929`, PR #37), nested imported-playlist occurrence moves (`fe77935`, PR #38), PDB analysis from canonical source (`17070bf`, PR #39), and in-app PDB import to a new catalog (`25d41f8`, `63d80e5`; independently reviewed). Owner verified Rekordbox (Windows) loads exported tracks/BPM/key/cues; beat grid and cues (incl. a tempo change and a manual grid edit) confirmed by owner 2026-11-04; playlist import, playback and the edit-then-reimport round trip confirmed by owner 2026-11-04; five computed-grid targets loaded and played in Rekordbox (phase accuracy open); mounted FAT32/exFAT synthetic export passed; hardware NOT DEMONSTRATED | idea.md MVP |
| M8 Decks and playback (owner-authorized 2026-11-05) | Two playable decks in the library UI: one merged waveform (deck A above the seam, deck B below, one time axis), settings window (Ctrl+,), club-standard transport/hot cues/loops/sync/mixer. Stages D0 settings, D1 merged deck view (no audio), D2 audio engine (CPAL; play/pause/cue/seek), D3 tempo + sync (stretch dependency admission by ADR), D4 mixer. Each stage: one card, one Sol review, installed after acceptance. | D0-D4 local deliverables complete and installed: D0, D1, D2 accepted (`oxidj-audio`, CPAL + rtrb; ADR-008 D2 addendum: 600 s PipeWire run, 512-frame blocks, 1 xrun, RT-safety review); D3 key lock (Signalsmith Stretch admitted by ADR-008 D3 addendum) + SYNC accepted; D4 mixer (in-house DSP, ADR-008 D4 addendum; hidden = bit-identical bypass) accepted (`8b6087b`, `d92932f`); D0-D4 installed (`d92932f`); owner listening check on the installed build 2026-11-05: "it works" (owner report, no measurements). Broader playback qualification remains NOT DEMONSTRATED: monitoring latency, RT priority, device-loss on real hardware and stretch qualification; no hardware/club-gear claim | ADR-008; plan/STATUS.md |

M6 steady computed-grid candidate: deck/SYNC and computed-grid XML export use a constant fit when available; imported grids retain precedence. Read-only comparison: 571 accepted, 494 within 35 ms, 46 half-beat off; held-out 300 accepted, 258 within 35 ms, 26 half-beat off (precision 0.860). Imported grids are comparison, not ground truth; check computed beats by ear. Reviewed and approved at `111adc3`; `cargo xtask ci-full` passed.

UI coherence candidate v28 (`t_857234ea`): one library/playlist table, playlist undo, folder import with progress and Stop, full-size controls. Independently approved at `d7d32e6430677831c659f2ea1a35d804ae1014f9` with `cargo xtask ci-full` passed; evidence in `docs/milestones/v28-ui-coherence/`.

Saved hot cues v29: independently approved at `f9c04e2ff5cade7765e1e37f15ccc1b35c159b46` on `feature/saved-hot-cues-v29`; `cargo xtask ci-full` passed (UI: 480 passed, 4 ignored). Release and installation are tracked separately in `t_eb19abf1`. Schema 12 stores source-bound cues; imported cues take precedence and remain read-only. Same-track decks share edits, clear supports undo, and failed saves remain usable for the session. Saved-cue XML export is included in v34 above. Real load/F5 restores only after that load's audio check; pending sets cannot overwrite undiscovered saved cues. Inspected synthetic Night, Day and pad-menu captures are included. See [status](STATUS.md#saved-local-hot-cues-v29--independently-approved) for test evidence and qualification limits.

M6 manual computed-grid correction candidate (`t_2435fb79`): per-deck GRID row provides ±5 ms nudge, half-beat shift, nearest-beat set beat 1 and Reset. Schema 11 stores a separate source-bound absolute beat-one anchor, preserved across re-analysis and inactive on source mismatch. Drawn beats/bars, seam phase, live SYNC (edited follower or master) and opt-in CLI/app computed XML export share the correction, including borrowed-grid ownership and re-anchor beat numbers. Imported grids remain read-only and take precedence; confidence eligibility is unchanged. Actual-egui controls, reload, failed save, disabled reasons, Tab, running SYNC and analyzer-made 90 s steady-grid tests pass; corrected CLI XML is checked against known synthetic clicks. Independent review/release pending; no new native/vendor accuracy claim. Capture evidence: `docs/milestones/v27-grid-correction/`.

December local candidate: M6 selected-track BPM, grid and named key suggestion (`3087f09`, `fd7a7a3`); M7 opt-in UI export (`b48c097`), device-relative playlist audio and analysis (`e204bf1`), and export-only recovery of a proven same-content grid (`7ec1c75`). Reviewed and installed. See [current evidence and limits](STATUS.md) for the five-track Rekordbox playback check, outstanding grid accuracy and the M8 synthetic playback results.

M7 virtual USB lab: [owner-terminal helper and runbook](../docs/virtual-usb-lab.md), task `t_ef4f2419`. Independently approved. Owner verified synthetic exports on mounted FAT32 and exFAT images, including read-only remount (2026-12-12). On 2026-12-13 both images passed full-volume failure recovery over virtio and read-only emulated USB enumeration in Linux. Windows 11 Rekordbox playback and collection re-export used separate files, not these images. Windows enumeration and playback of the synthetic images and physical-device qualification remain NOT RUN. This does not close M7.

M4 synthetic scope (all NOT vendor evidence; Bot Screen NOT RUN; ADR-005/A3, vendor compatibility, global F-09, production GUI/accessibility and performance remain NOT DEMONSTRATED):
- XML: preview; fail-closed no-edit subset export (byte-preserving, incl. POSITION_MARK `End` absent vs raw `0`, `Num` incl. `-1`, colours); guarded single-field TRACK attribute edits, playlist/folder create/rename/delete/reorder/move, member edits and shared-track deletion, each with source-bound preview/cancel, stale-state refusal, new-file-only no-clobber export and an independent whole-tree oracle with mutation controls. The per-field increment series is closed.
- F-09: 50 operation oracles bound to 45 frozen inputs / 57 artifacts by path and SHA-256 (`xtask/tests/f09_operation_provenance.rs`); bounded F-09.1 provenance only.
- OneLibrary preview (synthetic-only provisional): read-only reader through a layer-2 DTO/protocol crate and a separately built SQLCipher sibling reader outside the main Cargo graph; title/artist/album for unambiguous joined rows plus playlist hierarchy, sibling order and ordered memberships (duplicates retained, source-scoped IDs). BPM, duration, path, cues, history and all other fields excluded; source unchanged. Exact v1 table/column profile, fixed SELECTs, read-only/immutable/query_only, `trusted_schema` off, WAL/SHM/journal rejected, key bytes only over explicit non-terminal stdin. Vendor compatibility, native-source smoke, A3, ADR-005 and production qualification remain NOT DEMONSTRATED.
- PDB: read-only preview with bounded scratch-copy smoke; no hardware/application compatibility claim.

## Revised local M1–M3 acceptance contract v1 (2026-10-23)

This dated, scoped amendment supersedes the historical M1–M3 acceptance criteria only for delivery of the bounded local-library product slice. It does not change `idea.md`'s wider vision or mark any historical test, scale target, qualification, or GUI gate as passed. The chosen path remains SQLite/WAL/FULL and egui/eframe, with existing ADR-001 qualification before production GUI admission. At amendment time, Hound `=3.5.1`, Claxon `=0.4.3`, and nanomp3 `=0.2.0` were conditional planning choices, not dependency admission. The coordinated M2 decoder policy has since been reviewed and integrated in `docs/adr/004-crate-boundaries.md` and `docs/layers-policy.md`; the executable layer gate enforces it. See the M2 closeout below. Production GUI admission, vendor interoperability, and representative-scale qualification remain separate gates.

The local catalog is versioned, reference-only, single-process, local-filesystem and capped at 10,000 tracks. This is a scope boundary, not measured capacity or evidence of performance, crash durability, or scale. It imports no personal media into the repository or attachments. Only owner-authorized samples may be used in private local smoke tests; originals must remain unchanged.

### Criterion / disposition / required evidence ledger

| Criterion and source | Revised disposition | Required acceptance evidence |
|---|---|---|
| M1 neutral core, durable identity, repository operations, persistence and restart | Retained and made explicit for local catalog v1. Stable, nonzero, never-reused local IDs; versioned schema; repository operations; technical-fact provenance and units; transactional operation identity, commit-success acknowledgement, explicit error and retry/reconciliation behavior; migrations; backup/restore; fresh-process restart. Bounded local acceptance is complete per the closeout below; separate representative-scale qualification remains open. | Real application tests for create/read/update/query; transaction rollback and uncertain-commit handling; idempotent retry; refusal of newer schema; migration success/failure; isolated verified backup restore; fresh-process reopen with exact expected IDs/facts. Preserve ADR-002 WAL/FULL settings and conditional durability language. |
| M1 historical synthetic Mixxx semantic round-trip and vendor-schema fixtures (STATUS, ADR-003/005) | Reassigned to the interoperability/schema workstream, not deleted and not PASS. Preserve original criteria, artifacts, and evidence. ADR-005 remains Proposed; A1–A3 and C1–C6 remain OPEN/NOT QUALIFYING. Local v1 does not accept or implement ADR-005. | Later independently reviewed vendor fixtures and semantic oracle under the interoperability/schema workstream. No local catalog result substitutes for these. |
| M1 historical 100k–500k workload and representative 500k SQLite protocol/runner/P0/P1/B1/B2/WAL/recovery qualification (ADR-002 and admission protocol) | Preserved as distinct, unpassed readiness and qualification gates. The 10k limit neither satisfies nor supersedes their evidence. No benchmark, fault campaign, admission, readiness transition, or qualification PASS is claimed. Keep the representative gate before raising the product boundary or making representative-scale claims. | Complete and independently reviewed protocol, schema/oracle, runner, WAL bound, harness and all specified workload/recovery evidence; each required run/cell must pass separately. P1 OS/power-loss remains distinct from process-crash testing. |
| M2 directory import and file support | Revised local acceptance: recursively scan regular files without following symlinks; probe and decode file bytes, report per-file outcomes, and explicitly test WAV/MP3/FLAC encodings (no blanket promise for every encoding/container). Use filename plus technical facts only. Same path+digest is idempotent; changed bytes at one path conflict without silent replacement; distinct paths remain distinct. Mark missing only after a complete scan. No silent mutation. | Private, authorized sample smoke and lawful synthetic fixtures for each declared encoding, malformed/unsupported input, unreadable paths, symlinks, duplicates, changed bytes, unstable inputs, cancellation and incomplete scans. Record expected vs actual per-file result, IDs, digest and facts; compare originals' before/after hashes. Do not copy personal audio into Git or attachments. |
| Embedded DJ tags/artwork, editing, managed media and playback | Explicitly excluded from revised local M2/M3 acceptance. Filename is labelled as filename; absent metadata is not fabricated. Originals stay untouched. | UI/import notices disclose exclusions. Vendor metadata/tag ingestion belongs to reviewed interoperability/schema work. |
| M3 usable integrated UI | Revised local acceptance: usable persistent library UI over shared application command/query handlers (no SQL in UI/CLI), displaying imported filename/path/technical facts/availability with search, stable sort, selection, details and empty/error/missing states. Fresh GUI process opens persisted catalog without rescanning. | Actual application import, exit/restart, GUI reopen, interaction and error-state smoke; exact expected-vs-actual IDs/counts/facts; independently checked source immutability. ADR-001 accessibility, interaction and supported-platform gates remain binding. Owner decision 2026-10-24 defers the 500k-row 60fps qualification to a later final-framework stage; it remains unverified, not passed. |
| Local SQLite admission versus blanket 500k stop | Only a named `local-catalog-alpha-v1` early dependency exception is authorized for the bounded local slice. Effective only after exact-diff independent Sol review and lead integration. Preserve WAL/FULL and commit-success acknowledgement. This is not a 500k gate PASS or general readiness transition. | Review exact final amendment diff; lead integration; then implement only bounded alpha. Process-crash/reopen/backup checks do not prove OS/power-loss or 500k qualification. |
| Terminal objective and release | Revised M1–M3 delivery requires all preceding local criteria, real application import/restart/UI smoke, independent acceptance, `cargo xtask ci` after final edits, `cargo xtask ci-full`, and commits on local `master`. Under the owner's local-only workflow, no PR, merge, GitHub CI wait, or push is required; push is optional backup. | Record local gate outputs, independent review dispositions, and commit heads. Report only revised local M1–M3 delivery; never claim historical M1, M4, 500k readiness, or qualification PASS. |

### MVP-first verification scope (2026-10-31)

Keep the existing bounded M1–M3 acceptance and its required application smoke/review gates. Do not make extra per-widget geometry harnesses, broad viewport matrices, performance benchmarks, or 500k-item stress runs prerequisites for a running MVP. Defer those fine-grained and scale validations until an MVP product is running; retain 500k/60fps as an unpassed later qualification gate. Add narrow verification only when it proves a user-visible MVP defect, and prefer the smallest fix over surrogate evidence that does not exercise the app.

Owner deferral (2026-10-31): feature-specific synthetic regression tests and fresh Bot Screen smoke for the provisional read-only XML preview are deferred to later UI validation. The smoke is NOT RUN because Bot Screen launch failed with `XOpenDisplayFailed`; existing UI tests and `cargo xtask ci` do not prove the new preview path. Do not treat the preview as verified or claim the deferred checks passed.


### Bounded local M1–M3 acceptance closeout (2026-10-26)

The bounded local acceptance rows are complete on local `master`; this does not pass any deferred gate above.

- **M1 — complete:** catalog identity, facts, operation replay/conflict, rollback and retry, uncertain-commit reconciliation, schema refusal, migration rollback/retry, 10,000-track cap, backup/restore and fresh-process reopen are covered by library and CLI tests. The fresh-process audio-fact regression was independently approved by `oxidj-codex` on commit `aab88fc`.
- **M2 — complete:** WAV/MP3/FLAC declared encoding and per-file outcomes, malformed/unsupported inputs, symlink handling, duplicate/conflict rules, cancellation/retry, unstable input, disappearance/incomplete scans, exact identities/facts, and source immutability are covered. An owner-authorized local MP3 smoke passed with its identifying evidence retained only in a mode-0600 local manifest outside the repository. Independent review approved the test matrix and smoke.
- **M3 — provisional local smoke complete:** standalone UI prototype uses shared `oxidj_library::Catalog` handlers, imports synthetic references, persists and reopens in a fresh GUI process without rescan, and demonstrates search, stable sort, selection/details, missing, empty and error states. Exact synthetic IDs/facts and unchanged source hashes are in `prototypes/oxidj-library-ui/REPORT.md`. Independent review approved the corrected report on commit `0bcd683`. This is not production framework admission or cross-platform accessibility approval.
- **Independent acceptance:** `oxidj-codex` approved M1, M2, and M3. The reviews and their scoped evidence are recorded in the corresponding Kanban tasks and commits.
- **Release checks:** `cargo xtask ci-full` passes on local `master` after the closeout and documentation updates; it includes `cargo xtask ci`. GitHub CI passed on previously pushed product head `113210821d4dca1a95a69c7cec29d29bf4faa443`. A later docs-only commit is local; push attempts failed with GitHub server errors, but remote publication is optional under the owner's local-only workflow. The separate Pages deployment job requires GitHub Pages to use Actions as its source.
- **Deferred:** production GUI framework admission and ADR-001 accessibility/platform checks, 500k/60fps qualification, OneLibrary/Rekordbox interoperability, and ADR-005 remain unpassed and outside this bounded closeout.
