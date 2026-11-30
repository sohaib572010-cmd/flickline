#!/usr/bin/env python3
"""Phase 0 preview-transport benchmark in real WebKitGTK 4.1 (ADR-0007).

Runs bench/transport/harness.html in a WebKit2 4.1 WebView (the engine Tauri
uses on Linux) and measures:
  (a) custom URI scheme responses (the mechanism wry/Tauri custom protocols use),
  (b) Tauri Channel emulation: a native->JS notification followed by a
      custom-scheme fetch (how Tauri delivers large Channel payloads),
  (c) an authenticated localhost WebSocket served by `flickline-cli bench
      transport-server`.
Results are printed and written to docs/bench/transport.json.

Usage: scripts/bench-transport.py [path/to/flickline-cli]
"""
import json
import os
import secrets
import subprocess
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
gi.require_version("Soup", "3.0")
from gi.repository import Gio, GLib, Gtk, Soup, WebKit2  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CLI = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "target/release/flickline-cli")
SIZES = [(1920, 1080), (1280, 720)]
FRAME = 0
HARNESS = open(os.path.join(ROOT, "bench/transport/harness.html"), "rb").read()
FRAME_BYTES = None


def on_scheme(request):
    path = request.get_path()
    if request.get_uri().startswith("clbench://frame/"):
        # Cross-origin like Tauri's custom protocols (page origin differs), so
        # send the same CORS header Tauri adds.
        resp = WebKit2.URISchemeResponse.new(Gio.MemoryInputStream.new_from_bytes(FRAME_BYTES), FRAME)
        resp.set_content_type("application/octet-stream")
        headers = Soup.MessageHeaders.new(Soup.MessageHeadersType.RESPONSE)
        headers.append("Access-Control-Allow-Origin", "*")
        resp.set_http_headers(headers)
        request.finish_with_response(resp)
    else:
        stream = Gio.MemoryInputStream.new_from_bytes(GLib.Bytes.new(HARNESS))
        request.finish(stream, len(HARNESS), "text/html")
    _ = path


def run_size(w, h):
    global FRAME, FRAME_BYTES
    FRAME = w * h * 3 // 2
    FRAME_BYTES = GLib.Bytes.new(bytes((i % 251) for i in range(FRAME)))
    token = secrets.token_hex(32)
    server = subprocess.Popen([CLI, "bench", "transport-server", "--token", token, "--frame-bytes", str(FRAME)], stdout=subprocess.PIPE, text=True)
    line = server.stdout.readline().strip()
    port = line.split()[1] if line.startswith("PORT") else ""

    ucm = WebKit2.UserContentManager()
    ucm.register_script_message_handler("bench")
    view = WebKit2.WebView.new_with_user_content_manager(ucm)
    settings = view.get_settings()
    settings.set_enable_webgl(True)
    settings.set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.ALWAYS)
    result = {}

    def on_msg(_ucm, js_result):
        try:
            val = js_result.get_js_value().to_string() if hasattr(js_result, "get_js_value") else js_result.to_string()
        except Exception:  # noqa: BLE001
            val = js_result.to_string()
        if val == "notify":
            view.evaluate_javascript("window.__notify && window.__notify()", -1, None, None, None, None, None)
            return
        result["data"] = json.loads(val)
        Gtk.main_quit()

    ucm.connect("script-message-received::bench", on_msg)
    win = Gtk.Window(title="Flickline transport bench")
    win.set_default_size(520, 400)
    win.add(view)
    win.show_all()
    view.load_uri(f"clbench://app/harness.html?wsport={port}&token={token}&w={w}&h={h}")
    GLib.timeout_add_seconds(180, Gtk.main_quit)
    Gtk.main()
    server.terminate()
    win.destroy()
    return result.get("data", {"error": "timeout"})


def main():
    ctx = WebKit2.WebContext.get_default()
    ctx.register_uri_scheme("clbench", on_scheme)
    sec = ctx.get_security_manager()
    sec.register_uri_scheme_as_secure("clbench")
    sec.register_uri_scheme_as_cors_enabled("clbench")
    runs = [run_size(w, h) for (w, h) in SIZES]
    out = {"webkitgtk": f"{WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}", "runs": runs}
    out_dir = os.path.join(ROOT, "docs/bench")
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "transport.json"), "w") as f:
        json.dump(out, f, indent=2)
    for data in runs:
        print(f"--- {data.get('width')}x{data.get('height')} I420 ({data.get('frame_bytes')} bytes)")
        print_run(data)


def print_run(data):
    for r in data.get("results", []):
        lat = r.get("latency", {})
        up = r.get("upload", {})
        print(f"{r['transport']:<48} {r['mb_per_s']:8.1f} MB/s {r['fps']:6.1f} fps  latency p50 {lat.get('p50_ms', 0):6.2f} p99 {lat.get('p99_ms', 0):6.2f} ms  upload p50 {up.get('p50_ms', 0):5.2f} ms")
    if "error" in data:
        print("error:", data["error"])


if __name__ == "__main__":
    main()
