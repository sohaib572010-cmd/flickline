# ADR-0018: Live edits as an overlay on the project

Status: accepted (2026-12-29)

## Context
Dragging, sliders and typing used to send one edit command per step inside a transaction. Every step
cloned, validated and diffed the project, waited for the answer, and drew only then. On the reference
machine that cost 20–80 ms per step, and a lost pointer or a failed step could leave a transaction open.

## Decision
* A gesture is a **live edit** (`ui/src/core/live.ts`). Each step describes the *whole* gesture as a list of
  commands, never a difference to the step before. Steps can therefore be dropped.
* The UI draws the step in the same frame from **overrides** (clip → dotted path → value). Components read
  values through `liveValue`, never from the store alone.
* The backend evaluates *project + commands* on its edit thread and renders that. The project, its revision
  and the undo history are not touched. Only the newest waiting step is computed.
* Release sends the final commands once: one validated edit, one undo step, one autosave. Esc, a lost
  pointer or an error drops the layer and leaves the project as it was.
* All edits pass one queue in order (`sync.ts` in the UI, the edit thread in `cl-app`). A command first
  finishes a running live edit.

## Consequences
* Input to picture: typing 6 ms, moving a sticker 6 ms, slider 11 ms at the median (see `docs/PROGRESS.md`).
* A new control needs commands for its final value and the override paths it draws; `PropertyRow` and
  `beginLive` do both.
* Begin/commit transactions stay for the few operations made of several awaited commands.
