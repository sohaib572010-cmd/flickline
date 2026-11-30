#!/usr/bin/env python3
"""Timeline frame-time benchmark in real WebKitGTK 4.1 (PLAN §3, §21.3).

Loads the mock UI build (ui/dist-mock, `pnpm --filter flickline-ui build:mock`)
in a WebKit2 4.1 WebView — the engine Tauri uses on Linux — seeds the mock
backend's storage with a stress project (`flickline-cli gen-stress`), opens it
and runs the timeline bench hook, which scrolls and zooms while timing every
full repaint. Prints JSON and writes docs/bench/timeline.json.

Usage: scripts/bench-timeline.py <stress-project.json> [frames] [always|never]
"""
import json
import mimetypes
import os
import sys
import time

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import Gio, GLib, Gtk, WebKit2  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIST = os.path.join(ROOT, "ui", "dist-mock")
PROJECT = sys.argv[1]
FRAMES = int(sys.argv[2]) if len(sys.argv) > 2 else 600
ACCEL = (sys.argv[3] if len(sys.argv) > 3 else "always").upper()
mimetypes.add_type("application/wasm", ".wasm")
mimetypes.add_type("text/javascript", ".js")


def on_scheme(request):
    rel = request.get_path().lstrip("/") or "index.html"
    path = os.path.normpath(os.path.join(DIST, rel))
    if not path.startswith(DIST) or not os.path.isfile(path):
        path = os.path.join(DIST, "index.html")
    data = GLib.Bytes.new(open(path, "rb").read())
    mime = mimetypes.guess_type(path)[0] or "application/octet-stream"
    request.finish(Gio.MemoryInputStream.new_from_bytes(data), data.get_size(), mime)


def main():
    project = json.load(open(PROJECT))
    clips = sum(len(t["clips"]) for t in project["timeline"]["tracks"])
    now = int(time.time() * 1000)
    meta = {
        "id": project["id"],
        "name": project["name"],
        "createdMs": now,
        "modifiedMs": now,
        "duration": 0,
        "clipCount": clips,
        "cover": None,
    }
    store = json.dumps({project["id"]: {"meta": meta, "project": project}})

    ctx = WebKit2.WebContext.get_default()
    ctx.register_uri_scheme("flickline", on_scheme)
    sec = ctx.get_security_manager()
    sec.register_uri_scheme_as_secure("flickline")
    sec.register_uri_scheme_as_cors_enabled("flickline")

    ucm = WebKit2.UserContentManager()
    ucm.register_script_message_handler("bench")
    seed = f"localStorage.setItem('flickline.mock.projects', {json.dumps(store)});"
    ucm.add_script(
        WebKit2.UserScript.new(
            seed,
            WebKit2.UserContentInjectedFrames.TOP_FRAME,
            WebKit2.UserScriptInjectionTime.START,
            None,
            None,
        )
    )
    view = WebKit2.WebView.new_with_user_content_manager(ucm)
    view.get_settings().set_hardware_acceleration_policy(getattr(WebKit2.HardwareAccelerationPolicy, ACCEL))
    result = {}

    def on_msg(_ucm, js_result):
        try:
            val = js_result.get_js_value().to_string()
        except AttributeError:
            val = js_result.to_string()
        result.update(json.loads(val))
        Gtk.main_quit()

    ucm.connect("script-message-received::bench", on_msg)
    driver = f"""
    (async () => {{
      const post = (o) => window.webkit.messageHandlers.bench.postMessage(JSON.stringify(o));
      try {{
        for (let i = 0; i < 200 && !(window.__flicklineBench && window.__flicklineBench.openProject); i++)
          await new Promise((r) => setTimeout(r, 50));
        await window.__flicklineBench.openProject({json.dumps(project["id"])});
        for (let i = 0; i < 200 && !window.__flicklineBench.timeline; i++) await new Promise((r) => setTimeout(r, 50));
        await new Promise((r) => setTimeout(r, 1500));
        const r = await window.__flicklineBench.timeline({FRAMES});
        r.dpr = window.devicePixelRatio;
        post(r);
      }} catch (e) {{ post({{ error: String(e) }}); }}
    }})();
    """

    def on_load(_view, event):
        if event == WebKit2.LoadEvent.FINISHED:
            view.evaluate_javascript(driver, -1, None, None, None, None, None)

    view.connect("load-changed", on_load)
    win = Gtk.Window()
    win.set_default_size(1600, 900)
    win.add(view)
    win.show_all()
    view.load_uri("flickline://app/index.html")
    GLib.timeout_add_seconds(180, lambda: (result.update({"error": "timeout"}), Gtk.main_quit()))
    Gtk.main()
    result["webkit"] = f"{WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}"
    result["window"] = "1600x900"
    result["acceleration"] = ACCEL.lower()
    print(json.dumps(result, indent=2))
    if "error" not in result:
        out = os.path.join(ROOT, "docs", "bench", "timeline.json")
        with open(out, "w") as f:
            json.dump(result, f, indent=2)
            f.write("\n")
    return 1 if "error" in result else 0


if __name__ == "__main__":
    sys.exit(main())
