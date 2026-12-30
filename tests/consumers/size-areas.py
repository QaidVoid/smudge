#!/usr/bin/env python3
"""Tells what the bytes of a program are.

    size-areas.py <program> [--data <directory>] [--crates | --symbols <crate>]

The program keeps its symbols, for example with
`cargo smudge build --static --profile minimal --config profile.release.strip=false`.
Every byte that is left without the symbols counts once. What has a name counts for the
crate at the start of the name, so a vector or a sort that another crate uses counts for
the standard library. A file of the directory that is in the program as it is, such as a
bundled face, counts as such. The rest counts for its section.
"""

import argparse
import pathlib
import re
import subprocess
from collections import Counter

AREAS = {
    "Text: shaping": "harfrust",
    "Text: reading and drawing the faces": "read_fonts skrifa font_types kurbo peniko",
    "Text: layout and choice of faces": "parley parley_engine parley_data fontique fontique_internal "
    "parley_emoji parlance crop smudge_text linebender_resource_handle",
    "Text: segmentation": "icu_segmenter icu_properties icu_provider icu_locale_core icu_collections "
    "zerovec zerotrie potential_utf",
    "Text: other encodings": "encoding_rs xim_ctext",
    "Widgets, layout, stylesheets": "smudge smudge_core smudge_widgets taffy slotmap "
    "consumer_entry_dialog smudge_dialog",
    "Drawing": "smudge_cpu tiny_skia tiny_skia_path smudge_image",
    "Pictures and compression": "png crc32fast miniz_oxide fdeflate flate2 simd_adler32",
    "Windows": "smudge_platform dpi raw_window_handle",
    "Wayland and X11": "wayland_client wayland_backend wayland_protocols "
    "wayland_protocols_wlr x11rb x11rb_protocol xcursor rustix memmap2",
    "Keyboard layouts": "kbvm bstr",
    "Accessibility": "accesskit accesskit_consumer accesskit_atspi_common smudge_a11y atspi_common",
    "Standard library and generics": "std core alloc hashbrown compiler_builtins memchr "
    "std_detect core_detect smallvec arrayvec indexmap foldhash simdutf8 siphasher "
    "str char bool u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64",
}
NAMED = {crate: area for area, crates in AREAS.items() for crate in crates.split()}
C = "C library"
REST = "Other crates"


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def crate(name):
    """Returns the crate at the start of a name, or none for one of the C library."""
    if "::" not in name:
        return None
    while name[0] in "<&(*[{":
        name = name[1:]
        name = re.sub(r"^(mut|dyn|const|unsafe|extern|fn\()\s*", "", name)
    found = re.match(r"(\w+)", name)
    return found and found[1]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("program")
    parser.add_argument("--data", type=pathlib.Path)
    kind = parser.add_mutually_exclusive_group()
    kind.add_argument("--crates", action="store_true")
    kind.add_argument("--symbols", metavar="CRATE")
    options = parser.parse_args()
    program = options.program
    sections, offsets, end = [], {}, 0
    for line in run("readelf", "-SW", program).splitlines():
        found = re.match(
            r"\s*\[\s*\d+\]\s+(\S+)\s+(\S+)\s+(\w+)\s+(\w+)\s+(\w+)\s+\w+\s+(\w*A\w*)\s", line
        )
        if found and found[2] != "NOBITS":
            address, offset, size = (int(found[at], 16) for at in (3, 4, 5))
            sections.append((address, address + size, found[1]))
            offsets[address] = offset
            end = max(end, offset + size)
    symbols = {}
    for line in run("nm", "-S", "-C", program).splitlines():
        found = re.match(r"(\w{16}) (\w{16}) \w (.*)", line)
        if found:
            start, size = int(found[1], 16), int(found[2], 16)
            if size > symbols.get(start, (0, ""))[0]:
                symbols[start] = (size, found[3])

    areas, crates, names = Counter(), Counter(), []
    for start, stop, section in sections:
        reached, covered = start, 0
        for at in sorted(at for at in symbols if start <= at < stop):
            size, name = symbols[at]
            last = min(at + size, stop)
            if last <= reached:
                continue
            size, reached = last - max(at, reached), last
            covered += size
            own = crate(name)
            areas[NAMED.get(own, REST) if own else C] += size
            crates[own or C] += size
            names.append((size, own or C, name))
        areas[f"Unnamed in {section}"] += stop - start - covered
    content = pathlib.Path(program).read_bytes()
    for path in options.data.iterdir() if options.data else ():
        data = path.read_bytes() if path.is_file() else b""
        at = content.find(data) if len(data) > 1024 else -1
        for address, stop, section in sections:
            if 0 <= at - offsets[address] < stop - address:
                areas["Embedded files"] += len(data)
                areas[f"Unnamed in {section}"] -= len(data)
    areas["Headers and padding"] = end - sum(areas.values())

    if options.symbols:
        rows = [(size, name) for size, own, name in names if own == options.symbols]
        rows.sort(reverse=True)
    else:
        rows = [(size, name) for name, size in (crates if options.crates else areas).items()]
        rows.sort(reverse=True)
        rows.append((sum(size for size, _ in rows), f"together, of {end} bytes"))
    for size, name in rows:
        print(f"{size:>9} {name}")


if __name__ == "__main__":
    main()
