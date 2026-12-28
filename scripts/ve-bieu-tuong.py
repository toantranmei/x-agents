#!/usr/bin/env python3
"""Vẽ lại biểu tượng cho macOS (.icns) và Windows (.ico) từ x-agents.svg. Cần: pip install cairosvg pillow"""
import io, pathlib, struct
import cairosvg
from PIL import Image

here = pathlib.Path(__file__).resolve().parent.parent / "crates/app/bieu-tuong"
svg = (here / "x-agents.svg").read_bytes()

def png(size, view=None):
    text = svg.replace(b'viewBox="0 0 1024 1024"', b'viewBox="%s"' % view) if view else svg
    return cairosvg.svg2png(bytestring=text, output_width=size, output_height=size)

kinds = {b"ic11": 32, b"ic12": 64, b"ic07": 128, b"ic13": 256, b"ic08": 256, b"ic14": 512, b"ic09": 512, b"ic10": 1024}
body = b"".join(kind + struct.pack(">I", len(p) + 8) + p for kind, p in ((k, png(s)) for k, s in kinds.items()))
(here / "x-agents.icns").write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)

# Windows không chừa lề quanh biểu tượng như macOS.
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [Image.open(io.BytesIO(png(s, b"92 92 840 840"))).convert("RGBA") for s in sizes]
images[-1].save(here / "x-agents.ico", sizes=[(s, s) for s in sizes], append_images=images[:-1])
(here / "x-agents.png").write_bytes(png(256))
