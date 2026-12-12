# Project Status

## Current snapshot — 2026-11-30

Local `master` at `cff14b8`: `cargo xtask ci-full` all pass; installed. This is the product snapshot before this documentation-only reconciliation. The [previous status](../docs/history/status-2026-11-30.md) is archived verbatim as historical, not current; earlier history is [here](../docs/history/status-2026-11-02.md). See [MVP milestones](MVP.md) for acceptance.

- M0 complete; M1–M3 complete only for the revised bounded local contract. M4 interoperability and M6 analysis remain in progress; M5 local metadata scope is complete. M7 remains in progress; M8 D0–D4 local deliverables are installed, not hardware-qualified.
- M7 includes in-app PDB import into a new catalog (independently approved `63d80e5`, task `t_169085d9`), imported-folder playlist creation (`3003929`, PR #37), nested playlist occurrence moves (`fe77935`, PR #38), and canonical-source PDB analysis (`17070bf`, PR #39). Synthetic tests do not establish device compatibility. The owner previously confirmed Rekordbox import/playback and an edit/reimport round trip; computed-grid verification remains open.
- M7 slice 5 app export adds an opt-in for eligible computed beat grids, reset on reopening, with a count of grids actually written. Synthetic egui interaction and independent XML checks cover vendor-grid preservation, playlist order, drive mapping, cancel/reset and no-clobber. Independently approved at `b48c097` (`t_72aab5db`). Real Rekordbox computed-grid and hardware verification remain open.
- Track-table columns, sorting and filters were independently reviewed at `6c5e313` (`t_764eab32`); the earlier isolated-integration pending-review text is historical. Dependency migration was approved with documented exceptions (`t_bf244c1b`); it is not an all-latest claim. See [dependency inventory](../docs/dependency-update-2026-11.md).
- UI audit after that snapshot: status-bar clipping, default startup size and computed-grid BPM display fixed (`b13ccf1`, `307210d`; `cargo xtask ci-full` all pass, installed); deck tempo wheel (`2198fb5`, `7b1c0a3`) independently reviewed. Synthetic-only captures: [v20](../docs/milestones/v20-audit-2026-11/README.md). Native display, accessibility and performance remain NOT DEMONSTRATED.
- A muted synthetic JACK run and a virtual cue check are not physical hardware evidence; USB reconnect, physical four-channel cue, Windows ASIO and macOS audio remain NOT RUN. See [audio handoff](AUDIO.md).

## M4 workstreams

| Workstream | Evidence (details in history file) | Status / next gate |
|---|---|---|
| Rekordbox XML preview and no-edit export | Read-only preview; bounded fail-closed no-edit subset export; byte-preserving retention incl. POSITION_MARK `End`/`Num`/colours; F-10 tempo tuple `(16,132,"4/4",1)` per ADR-005 §3 (`f5caa67`). | Synthetic-only. |
| Guarded XML edits (CLI + provisional UI) | Playlist: member reorder/remove/append/insert, clear, create, rename, delete, sibling reorder, cross-folder move; folders: create/delete/rename/sibling reorder/subtree move; shared-track delete; TRACK attributes (Name, Artist, Comments, Album, Genre, Label, Grouping, Composer, Remixer, Mix, Tonality, Kind, Year, Rating, Colour, DateAdded, DateModified, LastPlayed, PlayCount, AverageBpm, SampleRate, DiscNumber, …). Each: source-bound preparation, preview/cancel, stale-state refusal, new-file-only export, reopen, independent F-02 whole-tree oracle with mutation controls. Sol-reviewed per increment. Export publish is no-clobber (`61a5f71`). | Synthetic XML only; Bot Screen live interaction NOT RUN. **Frozen: no further per-field increments.** |
| F-09 provenance | 50 operation oracles bound by path/SHA-256 (incl. shared helpers) to 45 frozen inputs / 57 artifacts in `xtask/tests/fixtures/f09-operation-provenance.json`; B1/B2 logical snapshots and sentinel/manifest integrity controls are test-only. | Bounded F-09.1 provenance only; global F-09 NOT DEMONSTRATED. |
| DeviceSQL PDB | Read-only preview (`3e8d9cf`, Sol run 1628); bounded scratch-copy smoke: 1,330 tracks / 20 playlists / 901 memberships, source and scratch byte-identical. | Independent format slice; no hardware/application compatibility claim. |
| OneLibrary reader | Synthetic encrypted profile v1 (`fd93e29`) and provisional native profile (`49ed6cd`, Sol run 1653) through an isolated SQLCipher reader outside the main Cargo graph; scratch smoke: 22 tables / 4 indexes, 379 tracks / 4 playlists / 228 memberships; `playlist.attribute` uninterpreted. | Provisional structural evidence only; A3/ADR-005 remain NOT DEMONSTRATED. |
| A3 native evidence | Owner-authorized, read-only local profile-2 probe decoded aggregate structure: 379 tracks, 4 playlists, 228 ordered memberships. This establishes local decode feasibility only; private source details remain local. | Community/library sources describe OneLibrary as a Rekordbox USB/SD SQLCipher export and publish a passphrase they label verified against a real Rekordbox 7 export ([v1vendi OneLibrary spec](https://raw.githubusercontent.com/v1vendi/onelibrary/master/spec/ONELIBRARY.md), [pyrekordbox format docs](https://pyrekordbox.readthedocs.io/en/latest/formats/onelibrary.html)); these are not vendor attestations. The prior probe record does not identify its passphrase or establish that it used this public candidate: probe-to-source match NOT DEMONSTRATED. Staged-source provenance/version, independent-oracle agreement, lawful exact-record/container extraction and preservation, and vendor/hardware compatibility remain NOT DEMONSTRATED. A3/ADR-005 remains NOT DEMONSTRATED. |

## NOT DEMONSTRATED gates (none is implied by synthetic tests or bounded local smoke)

- **ADR-005 / A3:** ADR-005 Proposed; A1–A3 and C1–C6 OPEN / NOT QUALIFYING. Aggregate-only local profile-2 decode feasibility is demonstrated; staged-source provenance/version, probe-to-public-candidate match, independent-oracle agreement, lawful exact-record/container extraction and preservation, and vendor/hardware compatibility remain NOT DEMONSTRATED.
- **Vendor compatibility:** no Rekordbox/hardware/application compatibility claim; the PDB and OneLibrary previews are structural only.
- **Global F-09:** only listed synthetic operation oracles exist; global F-09 remains NOT DEMONSTRATED.
- **Production GUI/accessibility/platform (ADR-001):** the prototype is provisional; Bot Screen smoke for newer increments NOT RUN; screen-reader/platform checks NOT RUN; the normal standalone prototype production build is not claimed.
- **500k / 60fps:** representative 500k SQLite qualification is NOT READY / NO-GO and the runner NOT PASSED; no benchmark, fault campaign, fixture qualification or 500k qualification has run; 500k-row 60fps is deferred and unverified. The 10,000-track cap is a scope boundary, not capacity evidence. Process-crash/reopen/backup evidence is not OS/power-loss or representative-scale qualification.
- **Waveform:** native display, accessibility, real-library waveform quality beyond a single eyeballed track (no reference waveform), GPU upload and presented FPS, realtime/playback-synchronised rendering, Rekordbox visual parity. Vendor PWV strip is covered by a UI test only, not by a capture.
- **FAT32/exFAT:** [virtual USB lab](../docs/virtual-usb-lab.md) approved at `0f62899`. Owner verified direct export and read-only remount on both Linux image filesystems with synthetic audio (2026-12-12); read-only filesystem checks passed. Full-image ENOSPC, Windows VM and physical-device checks remain NOT RUN.

Revised local M1–M3 acceptance is complete; the named `local-catalog-alpha-v1` exception (PR #13, merge `671ae2b3df933ada97297bbba19ea1394657c14e`) covers that bounded slice only. Do not claim historical M1, 500k readiness, or qualification PASS. WAL/FULL (ADR-002) is binding. Full qualification detail: history file, "Qualification checkpoint" and "Blockers".

## Next actions

1. Owner: check the five computed-grid tracks in Rekordbox.
2. Verify Windows USB enumeration and Rekordbox XML playback from the synthetic images; this is not native device-database recognition.
3. Qualify CDJ/XDJ and physical hardware — NOT DEMONSTRATED.
4. A3: obtain applicable public source URL/revision or native container/format/version metadata with a verified read-only view; independent agreement and lawful extraction/preservation remain required.
