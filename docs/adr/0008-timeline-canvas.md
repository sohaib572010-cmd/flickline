# ADR-0008: Timeline rendered with Canvas2D

Status: accepted (2026-11-29)

The timeline is drawn on three stacked DPR-aware canvases (background/ruler, clips, overlay
with playhead/skimmer/snap guides/drag ghost), virtualized to the visible time range with
per-track binary search. Only dirty layers redraw. DOM is used for track headers, menus and
inline editors only.
