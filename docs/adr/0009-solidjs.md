# ADR-0009: SolidJS UI

Status: accepted (2026-11-29)

SolidJS fine-grained reactivity (no VDOM) suits a high-frequency mirror store. Hot paths
(timeline canvas, player presenter) read stores imperatively inside their render loops.
