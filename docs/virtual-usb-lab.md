# Virtual USB lab (M7, synthetic only)

## Run

From the repository, as your ordinary user in an **owner terminal**:

```sh
bash scripts/virtual-usb-lab.sh --images
```

This single command creates and tests **both FAT32 and exFAT**, then removes
its scratch directory. Requires Linux, Cargo/the repository toolchain, Python 3
(stdlib only), `dosfstools` (`mkfs.fat`), `exfatprogs` (`mkfs.exfat`), util-linux
(`mount`, `umount`, `findmnt`, `losetup`), and sudo permission for mount/unmount.
Do not sudo the whole script: formatting and all OxiDJ commands run as your
ordinary user; only mount/unmount are elevated. Hermes must **not** run this
mode: formatting and privileged mounting are owner-only operations.

No existing image, device, destination, input library or mountpoint argument is
accepted. There is no physical-device mode and no VM configuration is changed.

Unprivileged smoke (also the default):

```sh
bash scripts/virtual-usb-lab.sh --directory
python3 -m unittest discover -s scripts/tests -p test_virtual_usb_lab.py -v
```

Keep the two **unmounted** images on successful completion for optional guest use:

```sh
bash scripts/virtual-usb-lab.sh --keep-images
```

The command prints the unique private scratch path. Retained files are synthetic
only; copy them somewhere persistent before temporary-directory pruning if
needed. No reuse/remount-existing-image option is provided.

## What the helper exercises

- Creates a fresh mode-0700 directory under Python's temporary root (`TMPDIR`
  when set); exclusively creates new regular 96 MiB image files there. Maximum
  logical image allocation is 192 MiB, plus small host build/catalog artifacts.
  Sparse files are used; the script never fills the host disk as a fault test.
- Uses a test-only Rust emitter sharing the synthetic DeviceSQL fixture builder.
  Three one-second 8 kHz PCM sine-wave WAV files, synthetic metadata, shuffled
  playlist rows, ordered duplicate members, nested and empty nodes; no private
  library or copyrighted audio is read. PDB/SQLite remain on the host filesystem
  because new-catalog publication requires hard links.
- Runs the real `catalog import-library` and **directly** invokes
  `catalog export-library-xml` with the mounted filesystem as output. It does
  not stage XML on the host and copy it across, so FAT's no-hard-link publication
  fallback is actually reached when the owner runs the image mode.
- Before writes, requires an exact mountpoint, expected `vfat`/`exfat`,
  `rw,nodev,nosuid,noexec`, exactly one loop mapping, and that loop's backing file
  equal to the new image. A missing mount cannot silently become a directory
  smoke. Mount options map ownership to the ordinary user.
- Independently decodes the CLI's actual XML using Python ElementTree and WAV
  headers using `wave`; checks track metadata, decoded relative audio paths,
  playlist hierarchy/member order (including duplicates), and exact audio bytes.
  Repeated export must give **`refusing to overwrite existing output`** and leave
  all exported bytes unchanged.
- Corrupts host-only copies of title metadata, audio bytes, and playlist order;
  requires the respective exact verification refusal, not an unrelated failure.
- Bounds a failing CLI child to a 128-byte file limit (`RLIMIT_FSIZE`), requires
  `File too large` and no final/temporary export residue. WAL shared memory is
  materialised by a host read transaction first so this targets export writing,
  not SQLite setup. This is **injected EFBIG, not a full-image ENOSPC test**.
- Unmounts, mounts read-only afresh, revalidates the backing and `ro` option,
  reopens every exported file, and compares exact bytes against the first pass.
  Checks the host synthetic PDB remained byte-identical.

## Cleanup and failure handling

Normal failures, Ctrl+C and SIGTERM unwind through mount identity validation
and unmount. The mount helper's automatic loop allocation/detach is checked
with `losetup --associated` after unmount. Cleanup never detaches arbitrary loops
or lazily/forcibly unmounts. Before recursive deletion it checks **all** mount
entries below the scratch path and both image associations. Failed unmount,
wrong backing, unreadable topology or any remaining loop means **preserve the
scratch tree and report failure**, not remove files through a live mount.

SIGKILL, power loss or a second interruption during cleanup cannot guarantee
unmount. If scratch is preserved, inspect `findmnt` and `losetup --associated`
in the same host namespace before manually releasing the exact owned mount.
Never remove the tree while anything under it is mounted. A retained image
must have no loop association and no host/guest open writer before guest use.

The Python tests simulate only external format/mount commands for lifecycle,
missing/wrong-backing refusal, injected export failure, failed unmount, exclusive
creation and cleanup tests. They **do not** format or mount anything. Their
passing results are not mounted-filesystem evidence.

## Optional Windows/QEMU handoff (cold attach NOT RUN; see the 2026-12-21 hot-plug result below)

With the VM stopped, after the helper reports both images unmounted and loop
associations empty, an owner may attach **one** regular raw image to a QEMU
USB bus. Illustrative additional QEMU arguments (use the actual bus from the
VM configuration; do not add a competing controller blindly):

```text
-drive if=none,id=oxidj_lab,format=raw,file=/ABSOLUTE/SCRATCH/fat32.img,readonly=on
-device usb-storage,drive=oxidj_lab,bus=EXISTING_USB_BUS
```

For a standalone VM with no USB controller, `-device qemu-xhci,id=lab_xhci`
provides `lab_xhci.0` as that bus. Substitute `exfat.img` to test the other
filesystem. These are whole-volume/superfloppy images, not partitioned native
vendor devices; Windows recognition of this exact setup is **NOT RUN**.
Use exclusive access: never mount the host image while QEMU owns it; never
attach one image to two guests. Start read-only; guest writes require a separate
owner decision. Release the guest before any host access.

Windows assigns a drive letter dynamically. Confirm it in Explorer; XML inside
the image uses `file://localhost/Contents/...`, **not** an assumed Windows drive.
For example, if it is `E:`, export a separate drive-qualified file from the
retained synthetic host catalog (replace paths with the printed scratch path):

```sh
target/debug/oxidj-cli catalog export-library-xml \
  --catalog /ABSOLUTE/SCRATCH/catalog.sqlite \
  --output /ABSOLUTE/SCRATCH/windows-E.xml --drive E
```

Transfer this XML to a local Windows folder before choosing it in Rekordbox;
a UNC/network-share XML can fail to open independently of its content. Verify
that all three tracks resolve to the attached drive and play; inspect `Top`
with order B, A, A and the nested playlists. A letter change needs a fresh
new-file export. XML import is **not native Rekordbox USB-device recognition**:
these images contain XML/audio, not a native PIONEER export database. This lab
cannot qualify CDJ/XDJ gear, physical USB behavior or vendor metadata accuracy.

## Recorded evidence

Implementation run: real CLI **directory** import/export, independent reopen,
PCM/audio byte comparison, metadata/path/playlist checks, specific no-clobber
refusal, three corruption controls, bounded EFBIG and cleanup passed. The Python
OS-boundary tests passed with simulated commands only. See the task/commit for
exact test and repository gate output. Sol approved `0f62899` on `t_ef4f2419`.

**2026-12-12 — mounted images PASS.** The owner ran `--keep-images` on Linux.
Both FAT32 and exFAT passed direct CLI export, no-clobber, corruption controls,
bounded EFBIG and byte verification after read-only remount. The lead found no
associated loop devices afterward; `fsck.fat -n` and `fsck.exfat -n` each exited 0.

Follow-up with installed `e204bf1`: independent read-only FAT32 extraction
with 7z and exFAT extraction using the single contiguous extents reported by
`dump.exfat -s / -r -c` yielded identical XML and three PCM files. Both passed
the lab verifier. Separate D: and E: exports changed only the URI drive prefix;
neither synthetic image was attached to a guest for that check.

**2026-12-13 — Linux candidate `63ae19e`.** The extracted CLI imported the
synthetic PDB into a fresh catalog. Its default XML matched the file on both
retained images byte for byte. Read-only checks of separate copies passed
both filesystem checkers, the independent playlist and WAV verifier on FAT32,
and comparison of all four files with the exFAT extents. A separate `E:`
export differed only in the three URI drive prefixes. After unpacking the
handoff bundle, the retained catalog reproduced that export exactly. `E:` is
an example, not an observed Windows assignment. No live VM was modified.

**Windows handoff (2026-12-13):** Windows 11 Explorer showed an existing D:
volume and the shared folder over RDP. The two real-library exports in the
share were byte-identical. Their 1,331 track locations used D:, not a drive
letter assigned to either lab image. The computed-grid check XML was copied
to the guest Desktop and its icon verified. This verifies transfer only, not
audio availability, Rekordbox parsing or grid alignment. Use the local copy,
not the network share, when selecting the XML in Rekordbox.

A separate 16 KiB private tmpfs with zero free blocks produced real ENOSPC
(CLI exit 1, OS error 28). No partial or temporary file remained. The sentinel
and catalog stayed unchanged, and retry after freeing space matched the FAT32
XML. This exercised staging failure, not a full FAT/exFAT copy fallback.

**2026-12-13 — full-image copy failure PASS.** A separate networkless Linux
QEMU/KVM guest used disposable snapshot overlays on copies of the retained
96 MiB lab images. The installed CLI ran as UID 1000. After creating a fresh
output directory, a filler left just enough space for the 1,523-byte XML
staging file: three 512-byte FAT32 clusters or one 4,096-byte exFAT cluster.
On both filesystems `strace` showed successful staging `fsync`, `linkat`
returning EPERM, exclusive destination creation, `copy_file_range` returning
ENOSPC and both files successfully unlinked. CLI exit 1 reported OS error 28.
The directory was empty and free space recovered. After removing the filler,
retry matched the reference XML on read-only remount. The original XML, three
WAVs, catalog and backing images stayed unchanged. This ad hoc test used
virtio block devices, not USB passthrough.

**2026-12-13 — Linux emulated USB, read-only PASS.** Separate networkless
QEMU/KVM boots attached one disposable image copy at a time through
`qemu-xhci` and `usb-storage` with `readonly=on`. Both `/sys/block/sda`
paths traversed USB, the kernel reported `ro=1`, and the guest mounted
each volume as `vfat` or `exfat` with `ro,nosuid,nodev,noexec`. The XML
matched the reference and all three WAV checksums matched on each volume.
The guest unmounted each volume before shutdown. Backing hashes did not change.

Ad hoc negative controls changed only the guest's expected data. An extra
byte in the reference XML caused `cmp` to report EOF on the FAT32 copy.
An incorrect expected checksum for Lab A failed on both filesystems while
Lab B and Lab C still matched. Each negative check exited 1 without a pass
marker. These checks exercise Linux USB storage, not Windows or Pioneer gear.

**Windows USB enumeration (2026-12-21): PASS for both images.** The owner
started the Windows 11 guest normally. Each retained `63ae19e` lab image was
attached alone and read-only through the running QEMU monitor (`drive_add ...
readonly=on`, then `device_add usb-storage` on the existing xHCI bus); the VM
configuration was not changed. For each image PowerShell `Get-Volume` listed a
removable `D:` volume (FAT32, then exFAT) and `Get-Disk` listed a 100,663,296
byte USB disk with `IsReadOnly True`. `Get-FileHash` of `D:\library.xml` and
the three `D:\Contents\Lab *.wav` files gave the same four SHA-256 values on
both images, equal to the files extracted from the FAT32 image on the host.
A superfloppy image on an emulated USB bus is not a partitioned physical stick.

**Rekordbox from the exFAT image (2026-12-21), Rekordbox 7.2.19:** with the
image attached read-only as `D:`, a `--drive D` export of the lab catalog was
selected as the imported rekordbox xml from the guest Desktop. The XML tree
listed Lab A, B and C; `Top` showed B, A, A. Lab A loaded from `D:` to deck 2
(00:01.0) and the deck entered the playing state. Not checked: Lab B and C on a
deck, the nested folder, audible output, the FAT32 image in Rekordbox.

**Multi-anchor computed grid in Rekordbox: playback PASS, grid retention FAIL
in this setup.** A 300 s 123.456 BPM synthetic click track with its 20-anchor
XML from the `55efe2e` CLI (guest copies hash-identical to the host files) was
listed in the XML tree at 123.46 BPM, loaded to deck 1 and played. Grid marks
sat on the click attacks at 00:09 and at 04:54 in the deck view; that view is
not a millisecond measurement. Three collection re-exports (`Export BeatGrid
information: BPM change points`) then showed that the grid in the collection
was not the imported one:

| Imported as | How it entered the collection | Re-exported TEMPO entries |
| --- | --- | --- |
| 20 anchors, first 0.298 s | deck load from the XML tree | 3: 0.299, 28.488, 198.589 s |
| same grid, second copy of the WAV | `Import To Collection`, no deck load | the same 3 |
| same grid shifted +100 ms, third copy | `Import To Collection`, no deck load | the same 3 |

The +100 ms control is decisive: Rekordbox's grid starts 1 ms before the first
generated click, not 99 ms after it, so it came from Rekordbox's own analysis.
That grid has the same 617 beats and bar phase as the unshifted export, lies
within 4.4 ms of it and within 5.7 ms of the generated clicks. The 2026-12-13
re-export reported computed grids preserved for other tracks. Physical
USB/CDJ/XDJ checks remain NOT RUN. Detaching the image without ejecting it made
Rekordbox warn that the device was removed; the image was read-only.

**2026-12-21 — distinct-audio import experiment, Rekordbox 7.2.19.** Three
new 120-second synthetic click tracks each had nine XML TEMPO anchors, first
at 0.400 s (100 ms after the first click). No track was loaded to a deck.
Auto Analysis was enabled, high-precision analysis disabled, mode Normal,
range 70–180; the BPM/Grid, Key, Phrase and Vocal analysis boxes appeared
unchecked. Export BeatGrid information was set to BPM change points.

| Track | Import | XML file metadata | Auto Analysis | Exported TEMPO count / first Inizio | Verdict |
| --- | --- | --- | --- | --- | --- |
| G1 | Import To Collection | TotalTime 0; size, bitrate and sample rate omitted | enabled | 5 / 0.299 s | replaced: first anchor follows the click, not the shifted input |
| G2 | Import To Collection | TotalTime 120; size, bitrate and sample rate present | enabled | 1 / 0.400 s | shifted start kept; other anchors omitted |
| G3 | Import Playlist | TotalTime 120; size, bitrate and sample rate present | enabled | 6 / 0.400 s | shifted start and five later input anchors kept; other anchors omitted |

G2 and G3 retain the shifted start, not all nine serialized entries. This is
not proof that the full timing grid is equivalent: re-export may normalize
anchors, and no beat-by-beat equivalence or deck playback was checked. The
replacement cause is **not isolated**: G1 and G2 differ in the metadata bundle
and in audio/BPM, while G2 and G3 differ in route and audio/BPM. Thus neither
pair varies only one condition. The result does not support a claim that
Import Playlist is necessary to retain a shifted starting anchor, and identical
audio reuse is not necessary for replacement in G1. Auto-analysis-off repeat
was not triggered because not all three lost the shifted start. A controlled
follow-up should hold audio and route fixed while varying only the metadata
bundle, then isolate TotalTime from the remaining fields; use fresh identities
and test auto-analysis separately. No exporter defect is established here.
The synthetic re-export track blocks and settings screenshot are retained in
the private Windows lab backup, not the repository.

M7 remains in progress.

## Real-library XML browser check

### Reproducing the set with the installed CLI

On 2026-12-13, the installed `f8083ce` CLI prepared the same five-track set
on a disposable SQLite backup of the private catalog (source opened read-only;
backup `quick_check` passed). Starting with three tracks, the CLI appended the
other two and a repeat of the first, removed the first occurrence using the
expected order and ID, restored the intended five-track order, then renamed
the playlist and exported with `--drive D --computed-grids`.

The new playlist block matched the Windows preview below byte for byte.
The CLI appended it while the preview placed it first. Removing that block
from both files left identical bytes, including the collection and all original
playlists. A separate guarded XML rating edit on a rated collection track changed
only the selected attribute. Replaying the stale expectation failed with a
rating-change error and created no file. OxiDJ preview reopened the edited XML.
Neither new file was tested in Rekordbox; the Windows results concern the
earlier preview, not this CLI run.

### Windows preview

Separate from the synthetic images: Rekordbox 7.2.19.0342 (Help → About)
opened a guest-local copy of the real export with one added test playlist.
Reversing just that insertion and the root count change reproduced the original
bytes. The XML browser showed all five target rows with the expected displayed
BPM and durations. For each row, **Show in Explorer** selected a file under
`D:\Contents`. This includes two rows with identical BPM and duration but
different file sizes. Device sync was declined.

Three XML `Size` values differed from the catalog's recorded audio lengths.
For the third row, Windows Properties confirmed the catalog length, not XML
`Size`. The exporter carries forward the imported library size rather than
restatting audio. This is not evidence of failed path resolution or corruption.
Four displayed BPM values differ from the computed `TEMPO` values; the browser
shows the track metadata, not proof of grid timing. Across all 1,331 rows,
decoded drive-relative paths in order, sizes, average BPM and durations
matched the imported library fields.

### Windows collection playback

After **Import Playlist**, all five rows appeared in the collection playlist
in the expected order. No manual BPM/grid reanalysis was requested. The first
RDP connection disabled audio and Rekordbox reported no device; reconnecting
with Remote Audio routed to a dedicated PipeWire null sink enabled playback.
On deck 1, all five BPM readouts matched the respective XML `TEMPO` values.
Each playhead advanced near the start and after seeking past 70% of the track.
Two-second stereo monitor samples (44.1 kHz, signed 16-bit PCM, RMS relative
to full scale) ranged from −44.25 to −29.12 dBFS across those ten checks,
versus below −95 dBFS before and after. This is decoded remote audio, not a
physical-output or continuous-playback test.

**Phase accuracy remains open.** In particular, row four's early waveform
attacks were close to the grid, but later attacks appeared offset after the
seek. Stored waveform repetition also suggested a slightly different tempo
on some rows. Neither visual sampling nor waveform correlation establishes
ground truth, and a matching deck BPM alone cannot prove preserved phase.
Test against known synthetic beat times before changing the estimator.

### Corrected synthetic grids in Rekordbox

2026-12-13, same Windows guest and Rekordbox 7.2.19.0342, **guest Desktop,
not USB**. The installed CLI at `730693a` exported a prepared synthetic
catalog with `--computed-grids`. The XML was copied unchanged with three WAVs.
The XML browser showed the two inner playlists in order (127.37 alone, then
markers → 140), the empty folder and empty playlist. Importing only `Top`
into the collection retained all four positions: 140 → markers → markers →
127.37, including the duplicate. Both marker rows showed five stars and 11B.
The collection displayed 04:59 and 01:29 rather than the browser's 05:00 and
01:30; both click tracks reached 05:00.0 on deck 1.

| Click BPM (XML and deck) | Early / late remote RMS (dBFS) | Late position |
| --- | --- | --- |
| 140.00 | −28.85 / −28.86 | 04:50.1 |
| 127.37 | −29.46 / −29.45 | 04:50.5 |

Grid lines visually coincided with click attacks early and after seeking on
both five-minute waveforms. The XML anchors were 0.298 s for generated 0.300 s
clicks; the deck view is not a millisecond measurement. On the marker track,
green hot cue A displayed `Drop & <go>` and started playback (−32.34 dBFS);
the deck changed from 128.00 to 130.50 BPM. Pink hot loop C showed 01:04,
highlighted the loop and wrapped from 01:12.1 to 01:05.1 between samples
(XML 64.000–72.250 s). Selecting MEMORY CUE displayed `00:30:001` and
recalling it moved the stopped deck to `00:30.0` at 130.50 BPM.

### Reproducing the tested XML from the Linux candidate

The extracted `f63addb` CLI reproduced the exact XML used in the Windows
check above. The three retained synthetic WAVs and XML matched the transfer
copies byte for byte. On a disposable backup of the prepared catalog, remove
the two cached computed grids, bind the WAV directory read-only at the
catalog's guest-style path in an isolated Linux namespace, then run
`catalog analyze-tempo` and `catalog export-library-xml --computed-grids`.
Three tracks were analyzed without error, two computed grids were written,
and the complete XML matched, including marker fields and playlist order.

Changing `Top` to 3, 1, 2, 1 and editing the exported raw rating from 255 to
204 changed only those bytes. Restoring the original order in the catalog
reproduced the original export. A stale expected rating produced no file;
replacing a duplicate with a different member was refused and a fresh export
still matched. This was not a second Windows import or a USB test.

### Computed-grid re-measurement after re-anchors

On 2026-12-21, a CLI built from `826655b` re-ran the earlier
`long_computed_grid_export_tracks_known_clicks` synthetic procedure in an
isolated source archive. It generated 300 s mono 44.1 kHz PCM16 kick/click
tracks, with clicks at `0.300 + n × 60 / BPM` before 300 s, imported the
synthetic PDB and WAV, analyzed tempo, and exported `--computed-grids`.
For each click, project from the latest serialized TEMPO anchor, aligning each
anchor to its nearest generated beat index. Maximum is absolute error over all
generated clicks; final error is signed exported time minus generated time.

| Generated BPM | TEMPO entries | Final error | Maximum absolute error | Earlier final error |
| ---: | ---: | ---: | ---: | ---: |
| 140 | 1 | −2.000 ms | 2.000 ms | −2.0 ms |
| 127.37 | 1 | −2.000 ms | 2.000 ms | −2.0 ms |
| 123.456 | 20 | −2.257 ms | 2.858 ms | −11.7 ms |

Each analysis reported one analyzed track and each export reported one computed
grid written. Two other synthetic PDB references had no local audio. This
measures serialized grid projection, not real-track phase or Rekordbox playback
of multiple anchors. Real-track phase remains NOT RUN; for Rekordbox see the
2026-12-21 result under Recorded evidence.

### Same-audio metadata isolation

On 2026-12-21, Rekordbox 7.2.19 imported five copies of one new 120 s
synthetic 129.876 BPM click WAV (first click 0.300 s) by right-click → Import
To Collection, without loading a deck; auto-analysis was left as found. Each
XML track had the same nine TEMPO anchors, starting 0.400 s at 129.88 BPM.
H1 was imported and the collection re-exported before H2–H5 were imported;
the other four were then imported and the collection re-exported again. The
copies have identical audio, so analysis reuse between H1 and later tracks
cannot be excluded; H1's first re-export predates the other imports.

| Track | XML metadata variant | Returned TEMPO count | First Inizio (s) | Maximum beat difference | Verdict |
| --- | --- | ---: | ---: | ---: | --- |
| H1 | Full metadata, duration 120 | 4 | 0.400 | 0.177 ms | Kept |
| H2 | Full metadata except duration 0 | 1 | 0.299 | — | Replaced |
| H3 | Duration 120; Kind, Size, BitRate and SampleRate omitted | 4 | 0.400 | 0.177 ms | Kept |
| H4 | Full metadata except duration omitted | 1 | 0.299 | — | Replaced |
| H5 | Duration 120, Size, BitRate, SampleRate; Kind omitted (healthy exporter shape) | 4 | 0.400 | 0.177 ms | Kept |

In this setup a positive `TotalTime` is the deciding tested attribute: zero
or omitted was replaced, while omission of the other listed attributes was
not. For kept rows, the maximum compares all 259 projected beats before 120 s,
using the latest anchor aligned to its nearest input beat index and each anchor's
serialized BPM; this is projection equivalence within 0.177 ms, not identical
anchor lists or a real-audio playback measurement. The replacement finding is
limited to this analysis configuration, track and import route. Auto-analysis
off, different audio and real-track qualification remain NOT RUN. Synthetic
input, extracted re-export track blocks and screenshots are retained privately
in the `windows-usb-20261221` backup; no private collection XML is committed.

**2026-12-22 — installed CLI zero-duration fix, synthetic Song C.** The
installed CLI exported the previously zero-duration track with decoded
`TotalTime=120` and one computed TEMPO; its report included
`ComputedGridWritten: 1` and `TotalTime 0: 0`. Rekordbox 7.2.19 imported it
to Collection without a deck load and re-exported one TEMPO, first
`Inizio=0.308` s. All 274 projected beats matched, maximum difference
0.000 s, with bar phase 1/1: **KEPT**. The pre-fix zero-duration H2 control
above was replaced. This is one synthetic 137 BPM click track with
auto-analysis as found; auto-analysis off and real tracks remain NOT RUN.
The saved input and re-export are in the private `windows-usb-20261221/fe31`
backup. Rekordbox re-exported the track duration as 119 s.

### Rekordbox collection re-export

On the same guest, **File → Export Collection in xml format** produced a
fresh private XML. Compare only the two test playlists: match collection
tracks by unique percent-decoded, case-insensitive location, then resolve
playlist keys through each file's own track IDs. Results on 2026-12-13:

- Synthetic `Top` returned in order 2, 1, 1, 3 after mapping. Both computed
  `TEMPO` elements retained every attribute. Cue A (1.500 s, `Drop & <go>`),
  loop C (64.000–72.250 s) and memory cue (30.001 s) kept their times, types
  and slots. Loop RGB changed from (255, 0, 128) to (255, 18, 123).
- The marker grid retained 0.025 s at 128 BPM and 0.963 s at 130.50 BPM,
  omitting the intermediate 0.494 s beat at unchanged tempo. For all three
  WAVs, returned `TotalTime` was one second shorter than PCM frame count / rate
  (89 instead of 90, 299 instead of 300); `BitRate` was 705 instead of 706
  for 705.6 kb/s PCM. File sizes matched.
- All five real tracks returned in order with every supplied track attribute
  matching except identifiers and locations excluded from literal comparison.
  All five `TEMPO` attribute sets matched. All seven markers retained name,
  type, slot and exact start/end fields, but **all seven RGB values changed**.

These are field comparisons, not a lossless collection claim. Do not adjust
source colors or durations to compensate. XML times do not measure sample-level
playback, musical phase or physical device behavior. No private XML is committed.
