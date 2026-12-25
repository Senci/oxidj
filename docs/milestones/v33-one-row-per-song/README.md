# One row per song (v33) — ready for review, pending final gate

The library groups catalog references by **both** SHA-256 and byte length on reload. It does not delete references or change the catalog format. A group is available if any copy is available. Imported playlists retain their entries, order and counts, even when entries point to identical audio. Rekordbox metadata takes precedence over file tags and filenames. Details shows the locations and their availability for groups with multiple copies.

For loading, an available exact path wins; otherwise an available holder of conflicting preparation is preferred, then the lowest available catalog ID. Ambiguous suffix matches across different songs remain refused; identical copies count as one song. The loaded deck retains the ID of the actual copy. Missing files still use the existing unavailable-file behavior.

## Preparation and conflicts

Cues and grid corrections are separate kinds of saved preparation. When no copy holds a kind, a new value normally uses the lowest ID; one holder is shared. Equal holders are updated or cleared together in one transaction. If holders differ, each holder keeps its own values; a copy without values uses the lowest-ID holder. Details warns about conflicting cues or corrections. Clearing the last cue of a conflicted holder can make it show the other holder's cues; no visible saved cue is merged or silently discarded. Imported cues and grids remain authoritative and read-only.

Existing stale, different-digest cue slots and corrections are not readable. For a new holder the implementation prefers a copy without a stale value in the slot; if none is available, the loaded copy retains the existing replacement behavior. Computed grid, key and waveform prefer the loaded copy's current result, then the lowest-ID current peer; new analysis is stored on the analyzed copy.

## Edited tags

A qualifying v32 tag edit changes that copy's digest and makes it leave the identical-byte group. Its effective cues and correction, and applicable computed preparation, are retained by the existing same-waveform reconciliation. Other copies keep their old digest, records and preparation; they are not rewritten to match the edited file. The v32 waveform-equivalence limitations still apply: it is not proof of identical PCM.

## Verification and limits

Synthetic widget and catalog checks cover grouped selection, playlist Add/Undo, missing-copy analysis, remount selection, and conflicting cues across restart. A 4,000-song fixture with three copies per song verifies grouped row counts and stable row/group storage while catalog tables are renamed; a reload fails as a control. This does not detect silently ignored SQL attempts. Imported-position resolution builds a bulk position map on deck and Details loads, not per frame; its USB latency has not been measured. The full synthetic UI suite on `112d317` passed (534 passed, four ignored); the earlier ci-full on `e393510` failed, and the final clean-commit ci-full and independent review remain pending. Captures are lead-owned. No real library was accessed by this implementation run.
