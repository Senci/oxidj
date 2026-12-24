# v29 Saved hot cues — independently approved

The `feature/saved-hot-cues-v29` implementation was independently approved at `f9c04e2ff5cade7765e1e37f15ccc1b35c159b46`, with `cargo xtask ci-full` passed (UI: 480 passed, 4 ignored). Release and installation are tracked separately in `t_eb19abf1`. Saved cues are source-bound, while imported cues remain read-only and take precedence. See [status](../../../plan/STATUS.md#saved-local-hot-cues-v29--independently-approved) for evidence and limits.

## Behavior and verification

Schema 12 adds only `track_hot_cues`. Your cues save in the background, restore
by catalog ID plus source digest, and synchronize across decks. Imported pads
always win and are read-only; the hidden saved row is retained. Shift-click or
Shift+1–8 clears your pad, its numbered context menu offers the same action,
and deck Ctrl+Z restores that clear without undoing an older playlist edit.
Read-only or failed saves leave a usable session cue and a plain warning.

On real load or F5, each deck waits for its own audio check before showing
cached cues. Pads set meanwhile remain visible; conditional insert/clear
requests follow the verifying load in the worker queue, so an undiscovered
saved cue is kept rather than overwritten or deleted. Ordinary refresh and
missing-file read failures preserve state; proven changed audio rejects old cues.
Accepted writes are drained on exit. XML export bytes are unchanged; exporting
saved cues is a follow-up.

Pending conditional edits stay on their originating deck until acceptance,
including clear/undo and failed saves; a stopped worker releases the pending
load check and restores cached cues.

Focused checks passed: 14 held-worker real-widget regressions, 18 existing
saved-cue widget tests, and a conditional-insert storage test with concurrent
catalog connections. A real-widget tooltip regression retains the accessible
name and checks only the helpful tooltip is painted. Final-tree `ci-full`
evidence is in the handoff commit body. Independent review also passed a cross-deck
retry fault-injection probe: the cue and subsequent retry were preserved. A failed
immediate retry send can leave its warning on the initiating deck rather than the
originating deck; this nonblocking message-placement limit does not lose the cue.

## Captures

The lead inspected the synthetic-audio captures at 1356 × 848: [Night](night.png), [Day](day.png), and [Night pad menu](night-pad-menu.png). The lead also observed pads 4 and 5 restored after two restarts; a real X11 Shift+5 cleared both decks and the row in the test catalog, and Ctrl+Z restored it. These checks do not establish vendor interoperability or real-hardware behavior.
