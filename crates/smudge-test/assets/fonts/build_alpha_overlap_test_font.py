"""Generate matching COLRv0 silhouettes for the foreground-opacity test."""
import sys

from fontTools.colorLib.builder import buildCOLR, buildCPAL
from fontTools.ttLib import TTFont

source, output = sys.argv[1:]
font = TTFont(source, recalcTimestamp=False)
old_colr = font["COLR"].table
heart = next(r for r in old_colr.BaseGlyphRecordArray.BaseGlyphRecord if r.BaseGlyph == "uni2764")
silhouette = old_colr.LayerRecordArray.LayerRecord[heart.FirstLayerIndex].LayerGlyph
assert font["glyf"][silhouette].numberOfContours != 0
font["COLR"] = buildCOLR({"uni2764": [(silhouette, 0), (silhouette, 0xFFFF)]}, version=0)
font["CPAL"] = buildCPAL([[(1.0, 0.0, 0.0, 1.0)]])
font.save(output)
