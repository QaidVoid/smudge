"""Subset the bundled OFL Noto Sans into two deterministic ellipsis fixtures."""
from pathlib import Path
from string import ascii_lowercase
import sys
from fontTools import subset
from fontTools.ttLib import TTFont

src, dst = map(Path, sys.argv[1:])
dst.mkdir(exist_ok=True)
fixtures = (
    ("Smudge Words Only", "Regular", ascii_lowercase + " ", "SmudgeWordsOnly"),
    ("Smudge Full Stop Only", "Regular", ".", "SmudgeFullStopOnly"),
    ("Smudge Styled Mark", "Regular", ascii_lowercase + " ", "SmudgeStyledMarkRegular"),
    ("Smudge Styled Mark", "Bold", ".", "SmudgeStyledMarkBold"),
)
for family, style, glyphs, filename in fixtures:
    font = TTFont(src, recalcTimestamp=False)
    sub = subset.Subsetter()
    sub.populate(text=glyphs)
    sub.subset(font)
    for rec in font["name"].names:
        if rec.nameID in (1, 2, 3, 4, 6, 16, 17):
            rec.string = (
                style if rec.nameID in (2, 17)
                else family.replace(" ", "") + "-" + style if rec.nameID in (3, 6)
                else family + " " + style if rec.nameID == 4
                else family
            )
    if style == "Bold":
        font["OS/2"].usWeightClass = 700
        font["OS/2"].fsSelection = (font["OS/2"].fsSelection | (1 << 5)) & ~(1 << 6)
        font["head"].macStyle |= 1
    font.save(dst / (filename + ".ttf"))
