# v39 — reliable clicks and press-time deck controls

Task `t_72c3ddb7`, branch `feature/pads-on-press-v39`, base `43135b1` (v38).
No dependency or library format change. Built by GPT-6.1 Sol, independently reviewed
and approved by GPT-6.1 Terra at `6b7e4a5f35fbf3698715d196090e198dd0b0478a`.
No visible layout change, so there are no before/after captures.

## Stage 1 — cause investigation

Commit `03ab97b` added production-widget characterization through the raw-input
hook and `LibraryApp::ui`, using the real engine with a manual audio sink.
Both decks retained their IDs across 100/400/3000 ms stationary hover, split
press/release, a 600 ms held repaint crossing the tooltip deadline, and focus
arrival. Row/Load/Play also survived. Those two tests passed on unchanged code
(CHARACTERIZATION_GREEN_NOT_TDD). They did **not** reproduce the reported losses.

The lead then reproduced the cause in the real Bot Screen app at `43135b1`:
egui 0.37 limits a click to `InputOptions::max_click_duration` (default 0.8 s).
It measures UI-frame times, not native event timestamps. A 250 ms native hold
can therefore look like 0.98–1.10 s across a slow frame and be discarded.
Instrumented runs lost exactly the over-limit clicks (2, 1, 1 of 8); setting
the limit to infinity retained all 16 of 16 in two runs. IDs remained stable;
tooltips and focus were not the demonstrated cause. This is lead-reported
Bot Screen evidence, not an owner-desktop measurement.

## Stage 2 — shared fix and press-time actions

One shared context configuration, called by native startup and the test shell,
sets `max_click_duration = f64::INFINITY`. All ordinary release-click buttons
and rows share it, not just pads. A regression with a 1 s stationary held
repaint failed before this change (`slow Load click lost`, None vs Some(2),
exit 101), then passed after it, including both decks' row/Load/pad/Play paths
and an export-dialog Cancel button.

Pads, Play, loop IN, OUT/exit, half and double use primary-press activation.
Release/repaint does not repeat the action. egui owns the hit target; raw press
position rejects a gesture begun outside even if movement/release is batched.
Pad IDs use deck and slot, not the changing empty/set/loop accessible label,
so setting a pad preserves keyboard focus and accessibility identity.

Shift clears on press using the press event modifiers, not the final frame state.
The review regression first failed (exit 101), then passed with both decks, cue/loop
pads, paused/playing and split/batched release while final frame Shift is empty.
All 12 press-activation tests pass (exit 0). Keyboard/accessibility activation
continues to use frame modifiers. Right-click menus, CUE's hold/release preview, deck
keyboard shortcuts, focused Enter/Space and accessibility Click remain intact.
Disabled controls and imported/read-only pad values retain their guards.
Tooltips remain available. No timing promise is made while the UI thread is
blocked: press-time means the frame that receives the press, not release.
The slow frame's performance cause is outside this increment.

### Drag and touch consequences

Movement beyond `max_click_dist` still initiates a drag after a 1 s hold;
time alone no longer turns a stationary click-and-drag row into a drag.
Production-widget regressions cover song/sidebar drag origin and destinations,
both decks' volume sliders and waveform scrubs, and table-column resizing.
A pure drag-only control can still acquire the pointer immediately, as before.

**Touch limitation:** egui uses this same duration for its synthesized touch
long-press context menu. With infinity that gesture no longer opens a menu.
Mouse right-click and keyboard context menus remain available. Preserving a
separate touch timer would need additional gesture handling; it is not added
speculatively here. No touchscreen/hardware qualification is claimed.

## Verification

- PASS: initial nine press-activation regressions, exit 0; delayed slider/scrub/
  resize regression, exit 0; two expanded song/sidebar drag regressions, exit 0.
- Coverage includes both decks, paused/playing, batched and split frames for
  transport and cue/loop-pad actions, Shift clear, alternate activation, stable
  identity, outside-origin gestures, disabled/read-only controls, menus and CUE.
- Approved code: `cargo xtask ci-full` exit 0, run separately by builder and
  reviewer: ci=ok test=ok ui-test=ok deny=ok [all pass]; UI 586 passed, 4 ignored.
- Lead-reported native app check at `42fad40`: release build, synthetic library,
  Bot Screen, load 70–92. Both decks: 16/16 pads at 250 ms paused, 16/16 at
  1 s paused, 16/16 at 1 s playing: **48/48 registered, each once**. A 1 s
  Play press also started deck B. v38 comparison retained 1/8 at 1 s on paused
  deck B (its Play press was lost too). An extra round interrupted by the
  Bot Screen stopping is void. This is not a reviewer verdict.
- Lead check of the approved `6b7e4a5`, deck B playing: 8/8 pads held 1 s; Shift
  released 30 ms after the press still cleared the pad (2/2); Ctrl+Z restored it;
  right-click opened the pad menu without another change.
- NOT RUN: owner desktop, touchscreen, other platforms and physical-device
  latency qualification. The lead did not manually exercise focus activation or
  delayed-drag paths; their widget-test coverage is not native backend proof.
