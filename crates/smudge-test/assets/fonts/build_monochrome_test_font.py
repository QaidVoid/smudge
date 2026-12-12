"""Build EBDT mask strikes from the bundled SIL OFL test font subsets."""
import copy
import struct
import sys
import zlib

from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables.BitmapGlyphMetrics import SmallGlyphMetrics
from fontTools.ttLib.tables.E_B_D_T_ import ebdt_bitmap_format_1
from fontTools.ttLib.tables.C_B_D_T_ import cbdt_bitmap_format_17
from fontTools.ttLib.tables.sbixGlyph import Glyph
from fontTools.ttLib.tables.sbixStrike import Strike

color_source, bitmap_source, output = sys.argv[1:]
font = TTFont(color_source, recalcTimestamp=False)
bitmap_font = TTFont(bitmap_source, recalcTimestamp=False)
del font["COLR"]
del font["CPAL"]
names = ("u1F600", "uni2764", "uni2B50")
base = bitmap_font["CBLC"].strikes[0]

def strike(ppem, names, image_format, bit_depth, ppem_x=None):
    result = copy.deepcopy(base)
    result.bitmapSizeTable.ppemY = ppem
    result.bitmapSizeTable.ppemX = ppem if ppem_x is None else ppem_x
    result.bitmapSizeTable.bitDepth = bit_depth
    result.indexSubTables = result.indexSubTables[:1]
    result.indexSubTables[0].imageFormat = image_format
    result.indexSubTables[0].names = list(names)
    return result

def mask(ppem, ppem_x):
    width = ppem * 3 // 4
    glyph = ebdt_bitmap_format_1(b"", font)
    glyph.metrics = SmallGlyphMetrics()
    glyph.metrics.width = glyph.metrics.height = width
    glyph.metrics.BearingX = 4 if ppem == 48 else 0
    glyph.metrics.BearingY = width
    glyph.metrics.Advance = ppem
    row = lambda y: sum(
        1 << ((width + 7) // 8 * 8 - x - 1)
        for x in range(width)
        if (x < 2 if ppem == 16 and ppem_x == ppem else x >= width - 2) or y >= width - 2
    )
    glyph.imageData = b"".join(row(y).to_bytes((width + 7) // 8, "big") for y in range(width))
    return glyph

font["EBLC"] = newTable("EBLC")
font["EBLC"].version = 2.0
sizes = ((16, 32), (16, 16), (32, 32), (48, 96))
font["EBLC"].strikes = [strike(ppem, names, 1, 1, ppem_x) for ppem, ppem_x in sizes]
font["EBDT"] = newTable("EBDT")
font["EBDT"].version = 2.0
font["EBDT"].strikeData = [{name: mask(ppem, ppem_x) for name in names} for ppem, ppem_x in sizes]
# A present CBDT table must not hide the EBDT strikes of other glyphs.
font["CBLC"] = newTable("CBLC")
font["CBLC"].version = 3.0
font["CBLC"].strikes = [strike(16, ("u1F600",), 17, 32)]
font["CBDT"] = newTable("CBDT")
font["CBDT"].version = 3.0
def png(color):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 12, 12, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress((b"\0" + bytes(color) * 12) * 12))
        + chunk(b"IEND", b"")
    )

green = cbdt_bitmap_format_17(b"", font)
green.metrics = SmallGlyphMetrics()
green.metrics.width = green.metrics.height = green.metrics.BearingY = 12
green.metrics.BearingX = 0
green.metrics.Advance = 16
green.imageData = png((20, 190, 70, 255))
font["CBDT"].strikeData = [{"u1F600": green}]
# A higher-precedence sbix table supplies a different glyph only.
font["sbix"] = newTable("sbix")
font["sbix"].version = 1
font["sbix"].flags = 1
strike_sbix = Strike(ppem=16)
strike_sbix.glyphs["glyph00004"] = Glyph(
    glyphName="glyph00004", originOffsetX=0, originOffsetY=0, graphicType="png ",
    imageData=png((0, 0, 0, 255)),
)
font["sbix"].strikes[16] = strike_sbix
for record in font["name"].names:
    if record.nameID in (1, 4, 6, 16):
        record.string = "SmudgeMonochromeTest" if record.nameID == 6 else "Smudge Monochrome Test"
font.save(output)
