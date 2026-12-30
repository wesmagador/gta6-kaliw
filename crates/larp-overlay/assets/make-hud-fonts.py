"""Rebuild the HUD's two faces from Outfit (github.com/google/fonts, ofl/outfit). Requires fonttools.

    python make-hud-fonts.py "Outfit[wght].ttf"
"""

import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0
from fontTools.ttLib import newTable
from fontTools.varLib.instancer import instantiateVariableFont

HERE = Path(__file__).resolve().parent
FACES = [("Hud", 500), ("HudBold", 700)]
CHARS = [*range(32, 127), *range(160, 256), *map(ord, "…‘’“”–↑↓−→")]


def kern_of(font):
    """The pairs of all "kern" lookups as an old table, which ab_glyph reads."""
    layout = font["GPOS"].table
    at = {i for r in layout.FeatureList.FeatureRecord if r.FeatureTag == "kern" for i in r.Feature.LookupListIndex}
    glyphs, pairs = list(font.getBestCmap().values()), {}
    for index in sorted(at):
        for table in layout.LookupList.Lookup[index].SubTable:
            table = getattr(table, "ExtSubTable", table)
            if table.LookupType != 2:
                continue
            for i, left in enumerate(table.Coverage.glyphs):
                if table.Format == 1:
                    for pair in table.PairSet[i].PairValueRecord:
                        pairs.setdefault((left, pair.SecondGlyph), getattr(pair.Value1, "XAdvance", 0) or 0)
                else:
                    row = table.Class1Record[table.ClassDef1.classDefs.get(left, 0)]
                    for right in glyphs:
                        value = row.Class2Record[table.ClassDef2.classDefs.get(right, 0)].Value1
                        pairs.setdefault((left, right), getattr(value, "XAdvance", 0) or 0)
    return {pair: amount for pair, amount in pairs.items() if amount}


def make(source, face, weight):
    font = TTFont(source, recalcTimestamp=False)
    instantiateVariableFont(font, {"wght": weight}, inplace=True)
    options = subset.Options(hinting=False, layout_features=["kern"], name_IDs=[0, 13, 14])
    options.drop_tables += ["STAT", "gasp"]
    keep = subset.Subsetter(options=options)
    keep.populate(unicodes=CHARS)
    keep.subset(font)
    # Figures that change every second must not move what stands beside them.
    digits = [font.getBestCmap()[ord(d)] for d in "0123456789"]
    wide = max(font["hmtx"][g][0] for g in digits)
    for g in digits:
        advance, left = font["hmtx"][g]
        shift = (wide - advance) // 2
        font["glyf"][g].coordinates.translate((shift, 0))
        font["glyf"][g].recalcBounds(font["glyf"])
        font["hmtx"][g] = (wide, left + shift)
    if "GPOS" in font:
        table = KernTable_format_0()
        table.version, table.coverage = 0, 1
        table.kernTable = {p: n for p, n in kern_of(font).items() if not set(p) & set(digits)}
        font["kern"] = newTable("kern")
        font["kern"].version, font["kern"].kernTables = 0, [table]
    for tag in ("GPOS", "GDEF", "GSUB"):
        if tag in font:
            del font[tag]
    family = f"Overlay {face}"
    for key, value in [(1, family), (2, "Regular"), (4, family), (6, f"Overlay-{face}")]:
        font["name"].setName(value, key, 3, 1, 0x409)
    return font


if __name__ == "__main__":
    for face, weight in FACES:
        make(sys.argv[1], face, weight).save(HERE / f"{face}.ttf")
