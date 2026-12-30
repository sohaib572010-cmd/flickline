#!/usr/bin/env python3
"""Headless UI harness in real WebKitGTK 4.1 (the engine Tauri uses on Linux).

Loads the mock UI build (ui/dist-mock, `pnpm --filter flickline-ui build:mock`)
in an offscreen WebView, optionally seeds the mock backend with a project
JSON (`flickline-cli new-project` / `gen-stress`), then runs a JavaScript test
script. The script is the body of an async function receiving `h` (helpers)
and returns a JSON-serializable value, which is printed. Exit code 1 when the
script throws or returns an object with `ok: false`.

Usage: scripts/ui-harness.py <script.js> [project.json] [--shot out.png]
FLICKLINE_LANG=ar runs it in Arabic (default: en).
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
mimetypes.add_type("application/wasm", ".wasm")
mimetypes.add_type("text/javascript", ".js")

HELPERS = r"""
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (fn, ms = 5000) => {
  const t0 = performance.now();
  while (performance.now() - t0 < ms) { const v = fn(); if (v) return v; await sleep(25); }
  throw new Error('timeout waiting for ' + fn);
};
const $ = (s) => document.querySelector(s);
const $$ = (s) => Array.from(document.querySelectorAll(s));
const key = (k, o = {}) => {
  const code = o.code ?? (k.length === 1 ? (/[a-z]/i.test(k) ? 'Key' + k.toUpperCase() : /[0-9]/.test(k) ? 'Digit' + k : '') : k);
  const ev = new KeyboardEvent('keydown', { key: k, code, bubbles: true, cancelable: true, ...o });
  (o.target ?? document.activeElement ?? document.body).dispatchEvent(ev);
};
const ptr = (el, type, x, y, o = {}) => el.dispatchEvent(new PointerEvent(type, {
  clientX: x, clientY: y, bubbles: true, cancelable: true, pointerId: 1, button: 0, buttons: type === 'pointerup' ? 0 : 1, isPrimary: true, ...o }));
const click = (el, o = {}) => { const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2;
  ptr(el, 'pointerdown', x, y, o); ptr(el, 'pointerup', x, y, o);
  el.dispatchEvent(new MouseEvent('click', { clientX: x, clientY: y, bubbles: true, cancelable: true, ...o })); };
const ctxmenu = (el, x, y) => { const r = el.getBoundingClientRect();
  el.dispatchEvent(new MouseEvent('contextmenu', { clientX: x ?? r.left + r.width / 2, clientY: y ?? r.top + r.height / 2, bubbles: true, cancelable: true, button: 2 })); };
const toasts = () => $$('.toast').map((t) => t.textContent.trim());
const B = () => window.__flicklineBench;
const wheel = (el, x, y, o = {}) => el.dispatchEvent(new WheelEvent('wheel', { clientX: x, clientY: y, bubbles: true, cancelable: true, deltaMode: 0, ...o }));
const esc = (target) => { key('Escape', { target: target ?? document.activeElement ?? document.body }); };
const state = () => B().state();
// Text input as WebKit reports it: beforeinput, value change, input.
const setText = (el, v, a, type, data) => {
  const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set;
  set.call(el, v); el.setSelectionRange(a, a);
  el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: type, data }));
};
const typeText = (el, text) => { for (const ch of text) {
  if (!el.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertText', data: ch }))) continue;
  const a = el.selectionStart, b = el.selectionEnd;
  setText(el, el.value.slice(0, a) + ch + el.value.slice(b), a + ch.length, 'insertText', ch);
} };
// A composition (Japanese, Arabic dead keys…): `steps` are the preedit strings, `done` the committed text.
const compose = async (el, steps, done, wait = 30) => {
  const a = el.selectionStart, b = el.selectionEnd;
  const head = el.value.slice(0, a), tail = el.value.slice(b);
  el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true, data: '' }));
  for (const s of [...steps, done]) {
    el.dispatchEvent(new CompositionEvent('compositionupdate', { bubbles: true, data: s }));
    el.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, inputType: 'insertCompositionText', data: s, isComposing: true }));
    setText(el, head + s + tail, a + s.length, 'insertCompositionText', s);
    await sleep(wait);
  }
  el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: done }));
};
const fakeCapture = () => { Element.prototype.setPointerCapture = () => {}; Element.prototype.releasePointerCapture = () => {}; };
const h = { sleep, until, $, $$, key, ptr, click, ctxmenu, toasts, B, wheel, esc, state, typeText, compose, fakeCapture };
"""


def on_scheme(request):
    rel = request.get_path().lstrip("/") or "index.html"
    path = os.path.normpath(os.path.join(DIST, rel))
    if not path.startswith(DIST) or not os.path.isfile(path):
        path = os.path.join(DIST, "index.html")
    data = GLib.Bytes.new(open(path, "rb").read())
    mime = mimetypes.guess_type(path)[0] or "application/octet-stream"
    request.finish(Gio.MemoryInputStream.new_from_bytes(data), data.get_size(), mime)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    shot = None
    if "--shot" in sys.argv:
        shot = sys.argv[sys.argv.index("--shot") + 1]
        args = [a for a in args if a != shot]
    script = open(args[0]).read()
    project = json.load(open(args[1])) if len(args) > 1 else None

    ctx = WebKit2.WebContext.new_ephemeral()  # own storage: runs may overlap
    ctx.register_uri_scheme("flickline", on_scheme)
    sec = ctx.get_security_manager()
    sec.register_uri_scheme_as_secure("flickline")
    sec.register_uri_scheme_as_cors_enabled("flickline")
    ucm = WebKit2.UserContentManager()
    ucm.register_script_message_handler("harness")
    seed = "localStorage.clear();"
    if project:
        now = int(time.time() * 1000)
        clips = sum(len(t["clips"]) for t in project["timeline"]["tracks"])
        meta = {"id": project["id"], "name": project["name"], "createdMs": now, "modifiedMs": now,
                "duration": 0, "clipCount": clips, "cover": None}
        store = json.dumps({project["id"]: {"meta": meta, "project": project}})
        seed += f"localStorage.setItem('flickline.mock.projects', {json.dumps(store)});"
    lang = os.environ.get("FLICKLINE_LANG", "en")
    seed += f"\ntry {{ localStorage.setItem('flickline.lang', {json.dumps(lang)}); }} catch {{}}"
    ucm.add_script(WebKit2.UserScript.new(seed, WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                          WebKit2.UserScriptInjectionTime.START, None, None))
    view = WebKit2.WebView(web_context=ctx, user_content_manager=ucm)
    # Offscreen windows have no GL context: composite in software.
    view.get_settings().set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.NEVER)
    result = {}
    logs = []

    def finish():
        if shot:
            def done(v, res):
                try:
                    surf = v.get_snapshot_finish(res)
                    surf.write_to_png(shot)
                except Exception as e:  # noqa: BLE001
                    result["shotError"] = str(e)
                Gtk.main_quit()
            view.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, done)
        else:
            Gtk.main_quit()

    def on_msg(_ucm, js_result):
        try:
            val = js_result.get_js_value().to_string()
        except AttributeError:
            val = js_result.to_string()
        msg = json.loads(val)
        if msg.get("log") is not None:
            logs.append(msg["log"])
            return
        result.update(msg)
        finish()

    ucm.connect("script-message-received::harness", on_msg)
    pid = json.dumps(project["id"]) if project else "null"
    driver = HELPERS + f"""
    (async () => {{
      const post = (o) => window.webkit.messageHandlers.harness.postMessage(JSON.stringify(o));
      h.log = (...a) => post({{ log: a.map((x) => typeof x === 'string' ? x : JSON.stringify(x)).join(' ') }});
      window.addEventListener('error', (e) => h.log('window.error: ' + e.message));
      try {{
        await h.until(() => window.__flicklineBench && window.__flicklineBench.openProject, 10000);
        if ({pid}) {{ await window.__flicklineBench.openProject({pid}); await h.sleep(800); }}
        const value = await (async (h) => {{ {script} }})(h);
        post({{ value }});
      }} catch (e) {{ post({{ error: String(e) + " | " + String(e && e.stack) }}); }}
    }})();
    """

    def on_load(_view, event):
        if event == WebKit2.LoadEvent.FINISHED:
            view.evaluate_javascript(driver, -1, None, None, None, None, None)

    view.connect("load-changed", on_load)
    win = Gtk.OffscreenWindow()
    win.set_default_size(1600, 900)
    win.add(view)
    win.show_all()
    view.load_uri("flickline://app/index.html")
    GLib.timeout_add_seconds(120, lambda: (result.update({"error": "timeout"}), Gtk.main_quit()))
    Gtk.main()
    if logs:
        result["logs"] = logs
    print(json.dumps(result, indent=2))
    v = result.get("value")
    failed = "error" in result or (isinstance(v, dict) and v.get("ok") is False)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
