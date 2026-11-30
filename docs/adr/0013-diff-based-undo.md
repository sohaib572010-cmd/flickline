# ADR-0013: Diff-based inverses and patches

Status: accepted (2026-11-29)

## Context
Every command needs an exact inverse (PLAN §8), and the UI needs minimal entity patches.
Hand-writing inverses for ~45 commands with ripple/linkage side effects is error-prone.

## Decision
`apply` clones the project, executes the command, runs a shared `normalize` step (magnet
compaction, linkage follow/re-attach, arrange layers, transition clamping, empty-track
cleanup, group/link hygiene), validates all invariants, then **diffs** before/after into a
forward `StatePatch` (redo), a backward `StatePatch` (undo), UI `EntityChange`s and dirty
time ranges. Patches are entity-granular (settings, media, tracks, clips, markers, groups).
If execution or validation fails the clone is restored, so failed commands never mutate.

## Consequences
* `undo(apply(c)) == identity` holds by construction; the property suite checks it for 21
  command kinds over 10 000 random sequences (≈ 40k successful edits).
* Cost is O(project) per command; measured with criterion (see PROGRESS.md) and well
  within the 5 ms edit budget for 1000-clip projects.
* Transactions keep the base snapshot and commit one diff, so slider drags coalesce.
