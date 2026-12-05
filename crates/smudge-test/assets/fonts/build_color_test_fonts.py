"""Builds the color test fonts SmudgeColrTest.ttf and SmudgeCbdtTest.ttf.

Both are subsets of Noto Color Emoji from googlefonts/noto-emoji, licensed
under the SIL Open Font License (OFL-Emoji.txt beside this script). The
script fetches nothing. It takes the two source fonts as arguments, checks
their sha256, subsets them, rewrites the COLR font and writes both outputs.

Inputs:

- Noto-COLRv1.ttf, noto-emoji commit
  1ffdd21391dd1f25c081fa93a9dea0c7c029442b:
  https://raw.githubusercontent.com/googlefonts/noto-emoji/1ffdd21391dd1f25c081fa93a9dea0c7c029442b/2D/fonts/Noto-COLRv1.ttf
  sha256 b8e25ea68db82f9e4d0aee921f4420be2be39887bd5c893a2ad98710531f9d0c
- NotoColorEmoji.ttf, version 2.051, noto-emoji commit
  f3ae03f5e9b3b8516fa151f7168159ca1a3e7515:
  https://raw.githubusercontent.com/googlefonts/noto-emoji/f3ae03f5e9b3b8516fa151f7168159ca1a3e7515/fonts/NotoColorEmoji.ttf
  sha256 72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b

Recipe, with each download in a directory of its own:

    uv venv venv
    uv pip install --python venv/bin/python fonttools==4.69.1
    venv/bin/python -I build_color_test_fonts.py \
        Noto-COLRv1.ttf NotoColorEmoji.ttf OUTPUT_DIR

The script sets SOURCE_DATE_EPOCH=1764892800 for itself, so the head
table's timestamps and therefore the bytes are reproducible. It runs the
same subsetting as these commands:

    pyftsubset Noto-COLRv1.ttf --unicodes=U+1F600,U+2764,U+2B50 \
        --layout-features='*' --name-IDs='*' --output-file=colr-subset.ttf
    pyftsubset NotoColorEmoji.ttf --unicodes=U+1F600,U+2764 \
        --layout-features='*' --name-IDs='*' --output-file=cbdt-subset.ttf

Then it renames the families to "Smudge COLR Test" and "Smudge CBDT Test".
In the COLR font it turns U+2B50 into a COLRv0 glyph from its COLRv1
layers, with the first layer in the text color (palette index 0xFFFF),
gives its outline the shape of that layer, gives U+2764 a COLRv0 record
with the same layers beside its COLRv1 paint, and adds U+E000, a square
filled with a COLRv1 sweep gradient from red at 0 degrees to blue at 270
degrees, with the two colors appended to every palette.

Outputs:

- SmudgeColrTest.ttf
  sha256 46986cf6d6edc47ffd32fa8fc542f14f761b6f166741a4283624f19d7575a389
- SmudgeCbdtTest.ttf
  sha256 481414d8b4297ed0b9889d018a06043ab0326c1f878a68f20249e9aa4a591440
"""

import copy
import hashlib
import os
import sys

os.environ['SOURCE_DATE_EPOCH'] = '1764892800'

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables as ot
from fontTools.colorLib.table_builder import TableBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

COLR_SHA256 = 'b8e25ea68db82f9e4d0aee921f4420be2be39887bd5c893a2ad98710531f9d0c'
CBDT_SHA256 = '72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b'


def rename(font, family):
    name = font['name']
    ps = family.replace(' ', '') + '-Regular'
    for rec in list(name.names):
        if rec.nameID in (1, 16):
            rec.string = family
        elif rec.nameID == 4:
            rec.string = family + ' Regular'
        elif rec.nameID == 6:
            rec.string = ps
        elif rec.nameID == 3:
            rec.string = ps
        elif rec.nameID in (2, 17):
            rec.string = 'Regular'

def colr(src, dst, family):
    font = TTFont(src)
    table = font['COLR'].table
    cmap = font.getBestCmap()
    star = cmap[0x2B50]
    layers = table.LayerList.Paint
    records = table.BaseGlyphList.BaseGlyphPaintRecord
    record = next(r for r in records if r.BaseGlyph == star)
    paint = record.Paint
    v0_layers = []
    for i in range(paint.NumLayers):
        layer = layers[paint.FirstLayerIndex + i]
        v0_layers.append((layer.Glyph, layer.Paint.PaletteIndex))
    v0_layers[0] = (v0_layers[0][0], 0xFFFF)
    records.remove(record)
    table.BaseGlyphList.BaseGlyphCount = len(records)
    bases = []
    for glyph in sorted([cmap[0x2764], star], key=font.getGlyphID):
        base = ot.BaseGlyphRecord()
        base.BaseGlyph = glyph
        base.FirstLayerIndex = 0
        base.NumLayers = len(v0_layers)
        bases.append(base)
    table.BaseGlyphRecordArray = ot.BaseGlyphRecordArray()
    table.BaseGlyphRecordArray.BaseGlyphRecord = bases
    table.LayerRecordArray = ot.LayerRecordArray()
    table.LayerRecordArray.LayerRecord = []
    for glyph, index in v0_layers:
        layer = ot.LayerRecord()
        layer.LayerGlyph = glyph
        layer.PaletteIndex = index
        table.LayerRecordArray.LayerRecord.append(layer)
    table.BaseGlyphRecordCount = len(bases)
    table.LayerRecordCount = len(v0_layers)
    glyf = font['glyf']
    glyf[star] = copy.deepcopy(glyf[v0_layers[0][0]])
    glyf[star].recalcBounds(glyf)
    add_sweep(font)
    rename(font, family)
    font.save(dst)

def add_sweep(font):
    upem = font['head'].unitsPerEm
    pen = TTGlyphPen(None)
    lo, hi = upem // 10, upem * 9 // 10
    pen.moveTo((lo, lo - upem // 10)); pen.lineTo((lo, hi - upem // 10))
    pen.lineTo((hi, hi - upem // 10)); pen.lineTo((hi, lo - upem // 10)); pen.closePath()
    name = 'sweep'
    order = font.getGlyphOrder() + [name]
    font.setGlyphOrder(order)
    font['glyf'].glyphOrder = order
    font['glyf'][name] = pen.glyph()
    font['hmtx'][name] = (upem, lo)
    font['maxp'].numGlyphs = len(order)
    for sub in font['cmap'].tables:
        if sub.isUnicode():
            sub.cmap[0xE000] = name
    cpal = font['CPAL']
    red = len(cpal.palettes[0])
    for pal in cpal.palettes:
        pal.append(type(pal[0])(red=230, green=20, blue=20, alpha=255))
        pal.append(type(pal[0])(red=20, green=20, blue=230, alpha=255))
    cpal.numPaletteEntries = red + 2
    centre = (lo + hi) // 2
    paint = TableBuilder().build(ot.Paint, {
        'Format': ot.PaintFormat.PaintGlyph,
        'Glyph': name,
        'Paint': {
            'Format': ot.PaintFormat.PaintSweepGradient,
            'ColorLine': {'Extend': 'pad', 'ColorStop': [
                {'StopOffset': 0.0, 'PaletteIndex': red, 'Alpha': 1.0},
                {'StopOffset': 1.0, 'PaletteIndex': red + 1, 'Alpha': 1.0},
            ]},
            'centerX': centre, 'centerY': centre - upem // 10,
            'startAngle': 0.0, 'endAngle': 270.0,
        },
    })
    rec = ot.BaseGlyphPaintRecord()
    rec.BaseGlyph = name
    rec.Paint = paint
    table = font['COLR'].table
    table.BaseGlyphList.BaseGlyphPaintRecord.append(rec)
    table.BaseGlyphList.BaseGlyphCount += 1

def plain(src, dst, family):
    font = TTFont(src)
    rename(font, family)
    font.save(dst)


def check(path, expected):
    with open(path, 'rb') as file:
        actual = hashlib.sha256(file.read()).hexdigest()
    if actual != expected:
        sys.exit(f'{path}: sha256 {actual}, expected {expected}')

def cut(src, dst, unicodes):
    subset.main([src, '--unicodes=' + unicodes, '--layout-features=*',
                 '--name-IDs=*', '--output-file=' + dst])

def main():
    if len(sys.argv) != 4:
        sys.exit('usage: build_color_test_fonts.py Noto-COLRv1.ttf NotoColorEmoji.ttf OUTPUT_DIR')
    colr_src, cbdt_src, out = sys.argv[1:]
    check(colr_src, COLR_SHA256)
    check(cbdt_src, CBDT_SHA256)
    os.makedirs(out, exist_ok=True)
    colr_subset = os.path.join(out, 'colr-subset.ttf')
    cbdt_subset = os.path.join(out, 'cbdt-subset.ttf')
    cut(colr_src, colr_subset, 'U+1F600,U+2764,U+2B50')
    colr(colr_subset, os.path.join(out, 'SmudgeColrTest.ttf'), 'Smudge COLR Test')
    cut(cbdt_src, cbdt_subset, 'U+1F600,U+2764')
    plain(cbdt_subset, os.path.join(out, 'SmudgeCbdtTest.ttf'), 'Smudge CBDT Test')
    os.remove(colr_subset)
    os.remove(cbdt_subset)

if __name__ == '__main__':
    main()
