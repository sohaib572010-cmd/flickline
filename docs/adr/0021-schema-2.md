# ADR-0021: Project schema 2

Status: accepted (2026-12-29)

## Context
The overhaul adds fields for text layout and spans, mask lists, mattes, corner pins, shapes, audio effects,
buses, markers with length, source marks and more. An older version would drop them silently when saving.

## Decision
* The schema number becomes 2. Every new field has a default that means "as before", so migrating 0.1.5
  projects changes nothing but the number.
* Version 0.1.5 refuses schema 2 with its "made by a newer version" message instead of losing data.
* The first save of an older project keeps the original beside it as `project.v1.json`.
* v0 and v1 fixtures are opened, evaluated and saved in the tests.

## Consequences
Going back to 0.1.5 needs `project.v1.json` or a backup from before the first save.
