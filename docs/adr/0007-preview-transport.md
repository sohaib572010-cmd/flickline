# ADR-0007: Preview transport — Tauri custom URI scheme

Status: accepted (2026-11-29), re-measure inside Tauri once WebKitGTK headers are installed

## Context
Rendered preview frames (I420, 1.5 bytes/px) must reach the WebView fast enough for
playback and scrubbing. Target: ≥ 250 MB/s sustained, p99 ≤ 8 ms per 1080p frame.

## Measurement
The Tauri crate cannot be built yet (missing `webkit2gtk4.1-devel`), but the WebKitGTK 2.54
*runtime* is installed with GObject introspection. `scripts/bench-transport.py` hosts
`bench/transport/harness.html` in a real `WebKit2 4.1` WebView — the same engine and the
same `webkit_web_context_register_uri_scheme` API that wry/Tauri use for custom protocols —
and measures each option end-to-end (request → `ArrayBuffer` → WebGL2 `texSubImage2D` of
three R8 planes). Raw results: `docs/bench/transport.json`. WebKit clamps
`performance.now()` to 1 ms, so latencies are ±1 ms.

| Transport | 1080p I420 (3.11 MB) | 720p I420 (1.38 MB) |
|---|---|---|
| (a) custom URI scheme, sequential | 386–432 MB/s, p50 5–6 ms, p99 10–14 ms | 267–325 MB/s, p50 3–4 ms, p99 5–6 ms |
| (a) custom URI scheme, 2 in flight | 440–579 MB/s (142–186 fps) | 371–578 MB/s (268–418 fps) |
| (b) Channel (emulated: native→JS notify + scheme fetch) | 324–424 MB/s, p99 11–13 ms | 265–295 MB/s, p99 7–8 ms |
| (c) localhost WebSocket (tungstenite, token auth) | 359–362 MB/s, p99 11–12 ms | 275–299 MB/s, p99 5–6 ms |

WebGL2 upload of the three planes: p50 ≤ 1 ms in all cases.

## Decision
Use **(a) a Tauri custom URI scheme** (`cl-frame://localhost/next?after=<seq>`, async
responder, long-poll) with up to **2 requests in flight** during playback.

* Throughput (386–579 MB/s at 1080p) is well above the 250 MB/s target.
* The p99 ≤ 8 ms target is met at panel resolution (720p: 5–6 ms sequential). Full 1080p
  frames take 10–14 ms p99 sequentially; with two in flight the presenter still receives
  142–186 fps, i.e. more than 2× the needed rate, so playback has headroom. Per §13 the
  preview renders at *player-panel physical resolution*, which on this machine is ≤ 720p
  except in fullscreen.
* (b) adds a JS-eval round trip per frame for no gain; (c) is comparable but needs a socket,
  a token handshake and a port; it remains available behind the same `FrameTransport`
  abstraction in `cl-engine` and the UI (`FrameSource`), so it can be swapped without UI
  changes.
* The native GTK overlay fallback is **not needed** and is not built.

## Follow-up
Re-run the harness inside the real Tauri app (`flickline-cli bench transport` + the app's
debug page) once the Tauri crate builds; update this ADR if Tauri's protocol handler adds
measurable overhead over raw WebKit.
