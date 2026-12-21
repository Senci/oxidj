# Release engineering notes

OxiDJ publishes experimental archives, not installers or qualified builds. The library UI is a separate Cargo workspace with its own lockfile; build it with `--manifest-path prototypes/oxidj-library-ui/Cargo.toml --locked` as well as `cargo build -p oxidj-cli --locked`. The repo's `rust-toolchain.toml` controls both. The UI defaults to a catalog in its current directory; the archives document `--db` to avoid accidentally using an unrelated catalog. `import_destination.rs` deliberately rejects destination admission outside Linux, so native builds do not mean feature parity.

Archives are reproducible for identical input bytes and the same Python/compression toolchain, regardless of source paths, modes, mtimes or packaging time. Tar/gzip uses timestamp zero, numeric owner/group zero without names, and no gzip filename; ZIP uses the 1980-01-01 timestamp and explicit Unix attributes. Both record executables as 0755 and documents as 0644. This covers packaging, not reproducible compilation or differences between compression toolchain versions.

## Local Linux candidate

**2026-12-13 — `63ae19e`** includes the computed-grid warning and CLI report
fixes. Two clean targets from the same Git archive, built offline with locked
dependencies and the remaps below, produced byte-identical CLI binaries, JACK
UI binaries and unsigned Linux x86-64 archives. SHA-256:
`2d6dc3878335aaa9d5297e67999739e59884ac5e7f3046117b25862dfa516c4a`.
The extracted binaries and README matched their inputs. The UI created a
scratch catalog and stayed open for 15 seconds. The extracted CLI preserved
playlist order `1,2,3,1` and identical XML with normal stdout, a closed pipe
and a full report device. These tests did not fill the destination disk.
Same host only; the UI still requires GLIBC_2.44 for `cosh` and `sinh`.

With a backup of the [installed UI's synthetic catalog](milestones/v26-grid-export/README.md),
the extracted CLI reproduced both the UI export and the earlier Windows-tested
XML byte for byte. Compared with default export, opting in added two `TEMPO`
elements anchored at 0.298 s and filled their zero `AverageBpm` values with
140.00 and 127.37. The rest of the parsed XML matched, including the imported
tempo changes, markers and playlists. This was not a new Windows run.

**2026-12-13 — `1d761a8`** supersedes `835f8df` with a neutral missing-waveform
label and a PDB test race fix. Two clean builds of the matching tracked tree
using the remaps below produced identical CLI and JACK UI binaries and identical
unsigned archives (SHA-256 `d7d741860353472560ca928f14708835b7e86ff22de75b2ab07b483dbd812a3a`).
Extracted binaries matched their build outputs; CLI help and the 15-second UI
scratch-catalog smoke passed. The UI imports `cosh` and `sinh` at GLIBC_2.44.
See [installed playback](milestones/v25-tempo-only-sync/README.md) for the
separate running SYNC and XML comparison. Same host only; not published.

**2026-12-13 — `835f8df`** includes the SYNC refusal and tempo-only deck fixes.
The build snapshot matched every tracked file at this commit. Two clean targets
using the remap order below produced byte-identical CLI and JACK UI binaries
and identical Linux x86-64 tarballs. Unsigned archive SHA-256:
`2a90e6e3d0c7a00bc9d2ba29b77fa6db234fdd2bef21bd50910a5e1241d5fd60`.
Both extracted binaries matched their build outputs. The extracted UI created
a scratch catalog and stayed alive for 15 seconds (system Python smoke runner).
It still requires glibc 2.44. [Paused deck and XML checks](milestones/v25-tempo-only-sync/README.md)
used the extracted binaries. This is same-host evidence, not publication.

**2026-12-13 — `f63addb`** adds the sample-rate correction for key suggestions.
Two clean targets on the same host produced byte-identical CLI and JACK UI
binaries and unsigned Linux x86-64 archives. Archive SHA-256:
`b215fd88b174e793499f694cc7759ffa3fccebf73437d4d5e7d9a6ba8f0b176f`.
Both extracted binaries and the README matched their inputs. The extracted
CLI and the installed CLI each identified all 24 synthetic 96 kHz PCM16 keys.
The extracted UI created a scratch catalog and stayed alive for 15 seconds.
It still imports `cosh` and `sinh` from glibc 2.44. This is a local build,
not a published release or a cross-host reproducibility claim.

**2026-12-13 — `ed56633`** includes the `f8083ce` SYNC display fix and
corrected packaging notes. Two clean targets from the same source archive
produced identical CLI and JACK UI binaries and identical unsigned tarballs
using the remap order below. Linux x86-64 archive SHA-256:
`ee9c83fec72ae0f175c426ae42ea7a8187cf7630d0bb8c35ef168c1def68f78c`.
The extracted UI requires glibc 2.44 (`cosh` and `sinh` in libm), opened a
scratch catalog and stayed alive for 15 seconds. The extracted CLI exported
three synthetic five-minute grids with final click errors of −2.0, −2.0 and
−11.7 ms at 140, 127.37 and 123.456 BPM. All three overwrite attempts failed
with the expected refusal and preserved the files. This is a local build,
not an Ubuntu compatibility test, hosted release or cross-host comparison.

### Previous candidate

**2026-12-13 — `2ddb80e`** (includes `730693a`). Using the commands below
with `2ddb80e` for both source and packaging, two clean targets produced
byte-identical CLI binaries, JACK UI binaries and unsigned Linux archives
(Rust/Cargo 1.100.0, Python 3.14.9). Archive SHA-256:
`3ecd694f59b4a56d6490288b2f4bd46d7bc6df9f7fcc4fb894526c9e08891245`.
Both extracted binaries matched their build outputs. The extracted CLI exported
the computed grid for `Contents/Lab A.wav` in three isolated catalogs: terminal
errors −2.0, −2.0 and −11.7 ms at 140, 127.37 and 123.456 BPM. All three
retries refused to overwrite and preserved the XML bytes. The extracted UI
stayed alive for 15 seconds and created a disposable catalog. The [deck
captures](milestones/v22-grid-playback/README.md) use the installed build,
not the remapped binaries. No public release or cross-host claim.

**Compatibility correction:** the `2ddb80e` archive's README incorrectly
described the local build as built on Ubuntu 22.04. That is the GitHub runner,
not the local build host. `readelf -Ws` on the extracted UI shows required
`cosh@GLIBC_2.44` and `sinh@GLIBC_2.44` symbols in `libm.so.6`. This archive
requires glibc 2.44 or later and will not run on stock Ubuntu 22.04.

### Earlier comparison and reproduction commands

Two clean targets from one `git archive d80658f` extraction produced identical CLI and JACK UI binaries on x86-64 Linux, Rust/Cargo 1.100.0. In the extracted tree, set `root` to its absolute path and use a different empty target directory for each run:

```sh
root=$PWD
for run in first second; do
    export CARGO_TARGET_DIR="$root/$run"
    export RUSTFLAGS="--remap-path-prefix=$root=/build/src --remap-path-prefix=$root/$run=/build/target"
    cargo build --offline --locked --release -p oxidj-cli || exit 1
    cargo build --offline --locked --release --manifest-path prototypes/oxidj-library-ui/Cargo.toml --features jack || exit 1
done
cmp first/release/oxidj-cli second/release/oxidj-cli &&
cmp first/release/oxidj-library-ui second/release/oxidj-library-ui
```

Use a subshell or fresh shell so these settings do not affect installation. Dependencies must already be cached. The more specific remap must come **last**: reversing the order left different `jack-sys` generated source paths in the UI binaries. This is a same-environment comparison, not a cross-host guarantee or the hosted release workflow.

For each run, stage its two binaries at the paths expected by `scripts/package-release.py` in a fresh `d43da09` extraction (`target/release/oxidj-cli` and `prototypes/oxidj-library-ui/target/release/oxidj-library-ui`). Run `python -B scripts/package-release.py linux-x86_64 dist`. With Python 3.14.9 the archives matched byte-for-byte, SHA-256 `b2547f8690147903eeb883bd8f3a35ac963ce82f404a35017aa1d8ef2583ad1f`. The extracted CLI passed the grid export controls; the extracted UI stayed alive for 15 seconds and created a disposable catalog on the Bot Screen. No native Windows or macOS build was tested in this comparison.

## Sources and decisions

- [ripgrep release workflow](https://github.com/BurntSushi/ripgrep/blob/master/.github/workflows/release.yml): target-specific builds and archives, tag/version checks, checksums and provenance. OxiDJ uses native runners, staged workflow artifacts, and a single publication job after all builds; its checksum is integrity-only, not a signature.
- [bat CI workflow](https://github.com/sharkdp/bat/blob/master/.github/workflows/CICD.yml): matrix builds, locked Cargo dependencies, executable smoke commands and archive artifacts. OxiDJ compiles the separate UI as well as the CLI.
- [GitHub secure use](https://docs.github.com/en/actions/reference/security/secure-use): minimize token permissions, pin actions to full commit SHA, avoid untrusted interpolation. Build jobs receive read only; the release job gets contents write only. Tag names are passed through an environment variable and validated.
- [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners): Linux/Windows x86-64 and macOS arm64 labels; native runner builds avoid unverified cross-linking assumptions.

## Trust boundary and operation

Release publication is **manual**, not tag-triggered: `gh workflow run release.yml --ref master -f tag=v0.1.0-alpha.1` (choose a new alpha version). Do not push a release tag yourself. Only the reviewed workflow on the protected default branch `master` can publish. It verifies the current branch SHA and a successful exact-SHA **push** run of `.github/workflows/ci.yml`, including its `cargo xtask ci-full` job; a same-named unrelated check does not satisfy it. Tags are never checked out or executed. PR runs build and smoke only with read-only tokens. This design does not depend on unconfigured tag protections or change repository security settings.

Merge through the protected PR/check path after independent review and all three native PR builds succeed. After exact-head post-merge CI succeeds, dispatch the release. Each native runner builds both executables, packages them, and starts the **extracted** CLI/UI with a scratch catalog. All three builds must succeed before the publisher runs. The publisher rechecks that protected `master` has not advanced, atomically creates a fresh lightweight tag (never moves or deletes one), creates a draft prerelease, uploads three archives plus `SHA256SUMS`, downloads all draft assets, checks checksums and byte equality against the built files, and verifies tag identity and complete asset names before making it public. No repository code is executed with the write token.

A failed run can leave an unused tag or draft needing deliberate recovery; do not force-update tags or automatically delete drafts. Inspect the run and draft first; choose a fresh alpha version for a new attempt. Public partial releases are not the recovery mechanism. The Pages Download button links to the GitHub **Releases listing** (not `/latest`, which can omit prereleases). Verify the new release appears first and the deployed button targets that listing.

No signing, notarization, vendor compatibility, native UI interaction on Windows/macOS, device behavior, or performance qualification is implied by native builds/startup smokes. Never publish before independent review and required checks pass. Installers are deferred: unsigned portable archives are the supported experimental distribution, not an installer or OS trust solution.
