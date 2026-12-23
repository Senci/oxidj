# M6 computed-grid correction — synthetic evidence

Task `t_2435fb79`; production UI code `a11003f`. Release build from that tree
(the only subsequent Rust change is an ignored synthetic capture seed helper).
Independent review and protected PR release remain pending.

## Bot Screen captures

Fresh native `computer_use` captures on the isolated 1920×1080 Bot Screen.
The app client is 1440×900 (normal) or 1000×900 (narrow). All tracks, audio and
catalog entries are synthetic. `/mnt/audio/` is the scratch-only bind mount.
These are real application captures, not mockups; no owner library was opened.

| Theme | Width | Row closed | Row open |
|---|---|---|---|
| Tokyo Night | 1440 | [closed](night-normal-closed.png) | [open](night-normal-open.png) |
| Tokyo Night | 1000 | [closed](night-narrow-closed.png) | [open](night-narrow-open.png) |
| Tokyo Day | 1440 | [closed](day-normal-closed.png) | [open](day-normal-open.png) |
| Tokyo Day | 1000 | [closed](day-narrow-closed.png) | [open](day-narrow-open.png) |

Controls and captions were inspected for overlap/clipping in both widths/themes.
Review found a mixed-caption repaint artifact in the original Night/normal/open
frame. That frame was replaced on 2026-12-23 with a fresh native composited
Bot Screen capture of the same running release process and synthetic catalog,
after selecting Tokyo Night, closing Settings, clicking empty space to repaint
and waiting for the pointer badge to disappear. A full-resolution caption crop
was inspected: “computed, adjusted by you” is clean and complete. The stale
contact sheet was removed; the linked PNGs are the evidence of record.
A live native half-beat click saved `beat_one_ms=253.0` for synthetic track 1;
the seam changed from 0 to −250 ms, the drawn grid shifted and the caption became
“computed, adjusted by you”. Captures are paused; the NO AUDIO label reflects a
nonexistent synthetic output device and silent fallback, not hardware playback.
Some composited frames retain the native cursor overlay; it is not app UI.

To regenerate scratch inputs (choose a new empty destination):

```sh
OXIDJ_GRID_CAPTURE_DIR=/absolute/scratch/capture \
  cargo test --manifest-path prototypes/oxidj-library-ui/Cargo.toml \
  seed_grid_correction_capture_catalog -- --ignored --nocapture
```

Bind that directory at `/mnt` and launch the release UI with `--db /mnt/library.sqlite`
on the isolated screen. Select synthetic a.wav then A; b.wav then B. Open GRID,
click half-beat, and use Settings → Appearance for the two themes.

## Executable evidence

- `grid_correction_real_controls_persist_wrap_reset_and_refuse_failed_save`:
  every real button, negative-anchor bar wrap, late beat-one coverage/bar,
  reload/reset and injected write refusal preserving the old model.
- `grid_correction_disabled_reasons_and_tab_traversal`: imported/no-fit/no-grid/
  stale-source disabled controls, one keyboard traversal through the row.
- `grid_correction_realigns_running_sync_when_follower_or_master_is_edited`:
  actual UI shift/reset while playing, engine command acknowledgement and
  phase error below 1 ms; seam readout agrees.
- `sync_accepts_analyzed_constant_tempos_in_both_directions`: 90 s analyzer-made
  124/128 BPM grids must reach `steady_grid=Some` and synchronize both ways.
- `grid_correction_exports_through_real_app_button`: UI correction then actual
  app XML Export; independent ElementTree decode of those exact bytes.
- CLI `long_computed_grid_export_tracks_known_clicks`: 140/127.37 BPM 300 s
  synthetic audio; corrected donor borrowed by an exact reference, every XML
  anchor and Battito checked against known clicks, reset and uncorrected donor
  output byte-identical. Existing full-XML baseline test remains green.
- Store/core tests cover shared start/beat numbering, source binding,
  re-analysis preservation, schema-10 migration/rollback and unchanged refusal
  of newer/unrelated databases.

Focused tests and `cargo xtask ci` passed during implementation. Final-tree
`cargo xtask ci-full` exited 0: `ci=ok test=ok ui-test=ok deny=ok [all pass]`;
the UI suite reported 414 passed, 0 failed, 3 ignored (including this evidence
seed helper). The handoff commit and Kanban review metadata record the gate;
a successful focused test is not a substitute for it.
No new Rekordbox/hardware run, automatic downbeat detection or real-music
accuracy claim is made. Imported grids remain read-only and take precedence;
computed export's confidence gate is unchanged.
