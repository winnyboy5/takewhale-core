#!/usr/bin/env python3
"""Print the results table from results/*.json (markdown)."""
import json, glob, os, sys
d = os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")
names = {"psd": "Layered PSD", "tiff": "16-bit TIFF photo master", "jpg": "JPEG photo exports", "exr": "EXR comp sequence",
         "prores": "ProRes 422 HQ edit", "h264": "H.264 MP4 edit", "wav": "WAV mix", "glb": "GLB 3D scene", "obj": "OBJ 3D scene"}
mb = lambda b: f"{b/1e6:,.0f} MB"
print("| File type | Versions | Plain copies | Takewhale | Saved | Each new version costs |")
print("|---|--:|--:|--:|--:|--:|")
for k in names:
    p = os.path.join(d, k + ".json")
    if not os.path.exists(p): continue
    r = json.load(open(p))
    print(f"| {names[k]} | {r['versions']} | {mb(r['plain_total'])} | {mb(r['repo_before_gc'])} | {abs(r["saved_pct_before_gc"]):.0f}% | {r['avg_extra_version_pct_of_file_before_gc']:.0f}% of a full copy |")
rs = [json.load(open(os.path.join(d, k + ".json"))) for k in names if os.path.exists(os.path.join(d, k + ".json"))]
pt = sum(r["plain_total"] for r in rs); tw = sum(r["repo_before_gc"] for r in rs)
print(f"| **All types** | | {mb(pt)} | {mb(tw)} | {100*(1-tw/pt):.0f}% | |")
