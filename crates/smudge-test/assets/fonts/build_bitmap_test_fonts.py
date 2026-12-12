"""Build synthetic color glyph cases from bundled OFL font subsets.

Pass the bundled CBDT test font and an output directory. The COLR test font
must be its sibling. Both source faces carry the SIL Open Font License in
OFL-Emoji.txt. The synthetic sbix face uses the recognized platform font
identifier only to exercise the baseline correction.
"""
import copy
from pathlib import Path
import struct
import zlib
import sys

from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables.DefaultTable import DefaultTable
from fontTools.ttLib.tables.sbixGlyph import Glyph
from fontTools.ttLib.tables.sbixStrike import Strike
from fontTools.ttLib.tables.BitmapGlyphMetrics import SmallGlyphMetrics
from fontTools.ttLib.tables.C_B_D_T_ import cbdt_bitmap_format_17
from fontTools.ttLib.tables.E_B_D_T_ import ebdt_bitmap_format_1

source, output = map(Path, sys.argv[1:])
output.mkdir(exist_ok=True)
names = ("uni2764", "u1F600")

def block(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

def png(size, rgba):
    scan = (b"\0" + bytes(rgba) * size) * size
    return (b"\x89PNG\r\n\x1a\n"
            + block(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + block(b"IDAT", zlib.compress(scan))
            + block(b"IEND", b""))

def font():
    return TTFont(source, recalcTimestamp=False)

def strike(base, ppem, format):
    result = copy.deepcopy(base)
    table = result.bitmapSizeTable
    table.ppemX = table.ppemY = ppem
    for sub in result.indexSubTables:
        sub.imageFormat = format
    return result

def bitmap(f, cls, size, data):
    glyph = cls(b"", f)
    metrics = SmallGlyphMetrics()
    metrics.width = metrics.height = size
    metrics.BearingX = 0
    metrics.BearingY = size
    metrics.Advance = size
    glyph.metrics = metrics
    glyph.imageData = data
    return glyph

f = font()
base = f['CBLC'].strikes[0]
f['CBLC'].strikes = [strike(base, 20, 17), strike(base, 40, 17)]
f['CBDT'].strikeData = [
    {n: bitmap(f, cbdt_bitmap_format_17, 12, png(12, (25, 70, 220, 255))) for n in names},
    {
        "uni2764": bitmap(f, cbdt_bitmap_format_17, 24, b"invalid PNG"),
        "u1F600": bitmap(f, cbdt_bitmap_format_17, 24, png(24, (220, 45, 25, 255))),
    },
]
f.save(output / "SmudgeColorStrikesTest.ttf")

f = font()
f['CBLC'].strikes = [strike(f['CBLC'].strikes[0], 16, 1)]
soft = bytes(channel for y in range(8) for x in range(8)
             for channel in (4, min(240, (x+y+2)*16) // 2, 10, min(240, (x+y+2)*16)))
f['CBDT'].strikeData = [{n: bitmap(f, ebdt_bitmap_format_1, 8, soft) for n in names}]
f.save(output / "SmudgeBgraTest.ttf")

f = TTFont(source.with_name("SmudgeColrTest.ttf"), recalcTimestamp=False)
original = f.getTableData("CPAL")
version, entries, palettes, records, place = struct.unpack_from(">HHHHI", original)
assert (version, palettes, records) == (0, 1, entries)
header = bytearray(original[:place])
struct.pack_into(">H", header, 6, records + 1)
struct.pack_into(">H", header, 12, 1)
shifted = DefaultTable("CPAL")
shifted.data = bytes(header) + bytes((250, 0, 255, 255)) + original[place:]
f["CPAL"] = shifted
f.save(output / "SmudgeOffsetPaletteTest.ttf")


f = font()
del f["CBLC"]
del f["CBDT"]
f["name"].setName("AppleColorEmoji", 6, 3, 1, 1033)
sbix = newTable("sbix")
bitmaps = Strike(ppem=16)
for name in names:
    bitmaps.glyphs[name] = Glyph(
        glyphName=name,
        graphicType="png ",
        imageData=png(8, (120, 12, 200, 255)),
    )
sbix.strikes[16] = bitmaps
f["sbix"] = sbix
f.save(output / "SmudgeSbixBaselineTest.ttf")

f = TTFont(source.with_name("SmudgeColrTest.ttf"), recalcTimestamp=False)
invalid = bytearray(f.getTableData("CPAL"))
struct.pack_into(">H", invalid, 2, entries + 1)
truncated = DefaultTable("CPAL")
truncated.data = bytes(invalid)
f["CPAL"] = truncated
f.save(output / "SmudgeInvalidPaletteTest.ttf")

from fontTools.colorLib.table_builder import TableBuilder
from fontTools.ttLib.tables import otTables as ot
f = TTFont(source.with_name("SmudgeColrTest.ttf"), recalcTimestamp=False)
colr = f["COLR"].table
colr.ClipList = None
heart = next(r for r in colr.BaseGlyphList.BaseGlyphPaintRecord if r.BaseGlyph == "uni2764")
heart.Paint = TableBuilder().build(ot.Paint, {
    "Format": ot.PaintFormat.PaintGlyph,
    "Glyph": "uni2764",
    "Paint": {
        "Format": ot.PaintFormat.PaintLinearGradient,
        "ColorLine": {"Extend": "repeat", "ColorStop": [
            {"StopOffset": 0.0, "PaletteIndex": 0, "Alpha": 1.0},
            {"StopOffset": 0.0, "PaletteIndex": 1, "Alpha": 1.0},
        ]},
        "x0": 0, "y0": 0, "x1": 100, "y1": 0, "x2": 0, "y2": 100,
    },
})
f.save(output / "SmudgeEmptyPaintTest.ttf")

f = TTFont(source.with_name("SmudgeColrTest.ttf"), recalcTimestamp=False)
colr = f["COLR"].table
heart = next(r for r in colr.BaseGlyphList.BaseGlyphPaintRecord if r.BaseGlyph == "uni2764")
heart.Paint = TableBuilder().build(ot.Paint, {
    "Format": ot.PaintFormat.PaintGlyph,
    "Glyph": "glyph65534",
    "Paint": {"Format": ot.PaintFormat.PaintSolid, "PaletteIndex": 0, "Alpha": 1.0},
})
f.save(output / "SmudgeMissingPaintOutlineTest.ttf")
