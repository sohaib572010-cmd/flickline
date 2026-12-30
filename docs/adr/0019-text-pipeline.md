# ADR-0019: Text layout belongs to the renderer

Status: accepted (2026-12-29)

## Context
Text was edited in a browser text box over the player. Its line breaks, font and position differed from the
rendered picture, Arabic text jumped, and rotated text could not be edited.

## Decision
* `cl-render` is the only place that lays text out (`cosmic-text`). It returns line boxes, cluster positions and
  carets along with the picture (`text/layout.rs`).
* The canvas editor draws caret and selection from that layout. A transparent textarea receives the keys, so
  input methods, the clipboard and right-to-left cursor movement come from the system.
* What typing does to text and style spans is pure code (`ui/src/core/textEditModel.ts`). Spans count Unicode
  scalars, the browser counts UTF-16 units; the conversion happens there only.
* Layout is cached apart from the effects (stroke, glow, shadow, animation), so a colour change does not lay
  out again. Rasterising stays on the CPU: it meets the latency targets and gives the same picture on every GPU.
* The inspector's text field and the canvas editor are two views of one session (`textSession.ts`).

## Consequences
Preview, editor and export cannot disagree about a line break. Projects from 0.1.5 look the same, except that
alignment of several lines and stored bubbles are now drawn, and text turned by 90° is no longer squashed.
