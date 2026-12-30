#!/usr/bin/env python3
"""Prints bench-app results next to the targets of the overhaul plan (§3.3)."""
import json
import os
import sys

TARGETS = {  # metric: (p50, p95, max) small, p95 large
    "typing": ((17, 25, 50), 33),
    "typingStyled": ((None, 33, None), 40),
    "gizmo": ((17, 25, None), 33),
    "slider": ((17, 25, None), 33),
    "scrub": ((None, 25, None), 33),
    "timelinePaint": ((None, 4, None), 4),
}
work, save = sys.argv[1], sys.argv[2] == "1"
res = {n: json.load(open(f"{work}/{n}.out")) for n in ("small", "large") if os.path.exists(f"{work}/{n}.out")}
ok = True
for name, r in res.items():
    if "error" in r:
        print(name, "ERROR", r["error"])
        ok = False
        continue
    print(f"== {name}: {r['clips']} clips, open {r['openMs']} ms, preview {r['panel']['width']} px, "
          f"long frames {r['longFrames']} (max gap {r['maxFrameGap']} ms), lost {r['lostFrames']}")
    for k, v in r.items():
        if not isinstance(v, dict) or "p50" not in v:
            continue
        small, large = TARGETS.get(k, ((None, None, None), None))
        lim = small if name == "small" else (None, large, None)
        miss = [f"{q}>{t}" for q, t in zip(("p50", "p95", "max"), lim) if t is not None and v[q] > t]
        ok &= not miss
        rd = v.get("render")
        rd = f" render {rd['p50']:5.1f}/{rd['p95']:5.1f}" if rd else " " * 19
        print(f"  {k:14} p50 {v['p50']:6.1f}  p95 {v['p95']:6.1f}  max {v['max']:6.1f} {rd}  {'MISS ' + ' '.join(miss) if miss else 'ok' if any(lim) else ''}")
if save:
    json.dump(res, open("docs/bench/app.json", "w"), indent=2)
sys.exit(0 if ok else 1)
