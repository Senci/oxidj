# Matching songs (v36)

Status: built by GPT-6.1 Terra, independently reviewed and approved by GPT-6.1 Sol
at `ac6f3008a05505644649fce88c6038eccd4ae04c` (task `t_48f5a3f9`). No library format change.

| Before (v35) | After: Ctrl+M | Nothing fits |
|---|---|---|
| ![v35 list](before.png) | ![Matching songs](after.png) | ![Empty list](empty.png) |

Synthetic demo library, release builds.

**Fits deck A/B** narrows the current list using the loaded song's tempo and stored key. Enable it from the action bar or with Ctrl+M; it stays tied to that deck until switched off or the deck is unloaded. Enabling matching clears the search text but leaves other filters in place; a new search narrows the matches. If none fit, clear search and filters while keeping matching, or turn matching off. Clear filters in the menu also ends matching. Playlist moves are refused while matching is active.

The tempo check uses the deck's settled pitch-adjusted BPM and the selected ±6%, ±10% or ±16% range, including half and double time. Key matching uses the same Camelot key, adjacent wheel numbers or the same number in the other mode. Imported keys take precedence over analysis suggestions. The Filters menu lets you choose Tempo and Key; at least one must remain on. Missing metadata can exclude songs; Analyze can fill it.

Suggestions are based on numbers, **not a promise that songs mix well**. Listen and use your judgment. Matching is session-only and does not change the library format or intentionally write the catalog.

## Evidence and limits

- Approved code: `cargo xtask ci-full` exit 0, run for the builder and again by the
  reviewer: ci=ok test=ok ui-test=ok deny=ok [all pass]; UI 550 passed, 4 ignored.
- 10,000 synthetic rows, release build, one run by the reviewer: first frame 30.9 ms,
  unchanged frame 0.33 ms with no list rebuild.
- App check by the lead: matching order, cleared search, empty list, and on the
  previous commit also the column sort and loading the next song on deck B while
  the list stayed with deck A.
- NOT RUN: real music mixed by ear, physical audio output, DJ hardware.
