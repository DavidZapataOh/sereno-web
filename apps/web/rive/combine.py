#!/usr/bin/env python3
"""Joins the four scenes (hero, chat, split, logo) into one Rive project -> one .riv.
Renumbers each scene's ids so they do not collide and keeps a single shared Figtree font."""
import re, shutil, subprocess
from pathlib import Path

ROOT = Path(__file__).parent
OUT = ROOT / "all"
SCENES = ["hero", "chat", "split", "logo"]  # the first one is the main artboard

if OUT.exists():
    shutil.rmtree(OUT)
(OUT / "fonts").mkdir(parents=True)
(OUT / "assets").mkdir()
shutil.copy(ROOT / "hero/fonts/Figtree.ttf", OUT / "fonts/Figtree.ttf")
shutil.copy(ROOT / "chat/assets/s.png", OUT / "assets/s.png")

ID = re.compile(r"\b0:(\d+)\b")
FONT = re.compile(r'<FontAsset file="fonts/Figtree.ttf" name="Figtree" id="(0:\d+)"/>')
shared_font = None
x = 0
for i, name in enumerate(SCENES):
    subprocess.run(["python3", "gen.py"], cwd=ROOT / name, check=True, capture_output=True)
    rml = (ROOT / name / "scene.rml").read_text()
    offset = (i + 1) * 10000
    rml = ID.sub(lambda m: f"0:{int(m.group(1)) + offset}", rml)
    font_id = FONT.search(rml).group(1)
    if shared_font is None:
        shared_font = font_id
    else:
        rml = FONT.sub("", rml).replace(f'"{font_id}"', f'"{shared_font}"')
    # spreads the artboards out on the editor stage
    rml = re.sub(r"<Artboard ", f'<Artboard x="{x}" y="0" ', rml, count=1)
    w = int(re.search(r'<Artboard [^>]*width="(\d+)', rml).group(1))
    x += w + 200
    (OUT / f"{i}-{name}.rml").write_text(rml)

(OUT / "rive.yaml").write_text("name: sereno\nmain: Hero\n")
res = subprocess.run(["rive", ".", "--once"], cwd=OUT, capture_output=True, text=True)
print(res.stdout[-300:], res.stderr[-300:])
