#!/usr/bin/env python3
"""Regenerate the byte-exact compact Web font bundle after changing a face."""

import pathlib
import struct
import subprocess

root = pathlib.Path(__file__).resolve().parent
names = (
    "NotoSans-Regular.ttf",
    "NotoSansMono-Regular.ttf",
    "NotoSans-Bold.ttf",
    "NotoSans-Italic.ttf",
    "NotoSans-BoldItalic.ttf",
)
faces = [(root / name).read_bytes() for name in names]
raw = b"".join(faces)
packed = subprocess.run(
    ["zstd", "-q", "-19", "--no-check", "--zstd=wlog=20", f"--stream-size={len(raw)}", "-c"],
    input=raw,
    stdout=subprocess.PIPE,
    check=True,
).stdout
round_trip = subprocess.run(
    ["zstd", "-q", "-d", "-c"],
    input=packed,
    stdout=subprocess.PIPE,
    check=True,
).stdout
if raw != round_trip:
    raise RuntimeError("the compressed bundle did not preserve the input fonts")
(root / "bundled.zst").write_bytes(struct.pack("<5I", *(len(face) for face in faces)) + packed)
