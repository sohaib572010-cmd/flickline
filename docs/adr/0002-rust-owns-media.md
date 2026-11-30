# ADR-0002: Rust owns all media work

Status: accepted (2026-11-29)

Decode, composite, effects, audio mixing and encode all happen in Rust. The WebView never
decodes media: WebKitGTK `<video>`/WebCodecs are inconsistent and not frame accurate. The
WebView only presents already-rendered I420 frames (ADR-0007) and draws overlays.
