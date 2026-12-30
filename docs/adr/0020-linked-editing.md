# ADR-0020: Linked clips are edited together by the model

Status: accepted (2026-12-29)

## Context
Video and its separated sound were linked by the UI, which sent two commands. Trims, splits and ripple edits
could move one half only and lose the sync.

## Decision
* Links are part of the model. Every timing command (`MoveClips`, `Trim`, `Roll`, `Slip`, `Slide`, `Split`,
  `Delete`, speed) includes the linked clips and clamps to the tightest limit of all of them.
* Commands carry `unlinked: true` to leave the partners alone; the UI sets it while Alt is held or when
  linkage is switched off.
* Clips that are out of sync show by how many frames, and can be moved or slipped back.
* The UI does not recompute the outcome: during a drag it shows the placement the backend returns.

## Consequences
J and L cuts are an Alt drag. The property tests check for every timing command that linked clips stay in sync
unless `unlinked` is set.
