# v39 — press-time deck controls

Task `t_72c3ddb7`, branch `feature/pads-on-press-v39`, base `43135b1` (v38).
No dependency or library format change.

## Stage 1 — investigate lost clicks

Production application widgets are exercised through the raw-input hook and
`LibraryApp::ui`, using the real audio engine with a manual sink. The new
`deck_tests::press_activation` characterization tests pass on unchanged
production code (CHARACTERIZATION_GREEN_NOT_TDD):

- Both decks: split press/release, stationary hover of 100/400/3000 ms,
  a 600 ms held repaint crossing the tooltip deadline, and focus arrival.
- The accessible pad ID stays the same through hover and held repaint.
- Row selection, Load and Play also work across stationary held frames;
  Load and Play keep their IDs.

The reported Bot Screen/XTest losses are **not reproduced** here. egui 0.37
`interaction.rs:118–123` drops `potential_click_id` when the ID disappears,
but no such disappearance was observed in these sequences. Tooltip timing
and test-tool effects remain hypotheses, not established causes. No
speculative global button/row workaround is included.

Stage 1 focused tests: 2 passed (exit 0). Tier-one gate: all pass.
The press-time implementation and independent/app acceptance follow in stage 2.
The lead's Bot Screen table (at least 48 presses, zero lost) remains NOT RUN
for this change; synthetic widget tests are not desktop/input-backend proof.
