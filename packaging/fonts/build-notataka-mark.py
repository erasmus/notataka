#!/usr/bin/env python3
"""Build NotatakaMark.ttf: one glyph, the Notataka mark, at U+E000.

The Omarchy menu draws row icons as text in a named font (`iconFont`), so the
mark ships as a font. It is a plain outline, so it takes the menu's text colour.

Same geometry as crates/notataka/icons/scalable/actions/notataka-logo-symbolic.svg.

    uv run --with fonttools packaging/fonts/build-notataka-mark.py
"""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

FAMILY = "Notataka Mark"
CODEPOINT = 0xE000
UPM = 1024
GRID = 1000  # the SVG's viewBox
DESCENT = 150  # leaves the mark centred on a text line's x-height area

# The page with its top-right corner notched out, SVG coordinates (y down).
PAGE = [(200, 125), (550, 125), (550, 375), (800, 375), (800, 875), (200, 875)]


def glyph(poly):
    pen = TTGlyphPen(None)
    # SVG y runs down; font y runs up from the baseline.
    points = [(round((x - 100) * UPM / 800), round((900 - y) * UPM / 800) - DESCENT) for x, y in poly]
    # TrueType wants outer contours clockwise.
    points.reverse()
    pen.moveTo(points[0])
    for p in points[1:]:
        pen.lineTo(p)
    pen.closePath()
    return pen.glyph()


def main():
    out = Path(__file__).with_name("NotatakaMark.ttf")
    names = [".notdef", "space", "notataka"]
    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(names)
    fb.setupCharacterMap({0x20: "space", CODEPOINT: "notataka"})
    empty = TTGlyphPen(None).glyph()
    glyphs = {
        ".notdef": empty,
        "space": empty,
        "notataka": glyph(PAGE),
    }
    fb.setupGlyf(glyphs)
    advance = UPM
    lsb = {n: getattr(fb.font["glyf"][n], "xMin", 0) for n in names}
    fb.setupHorizontalMetrics({n: (advance, lsb[n]) for n in names})
    fb.setupHorizontalHeader(ascent=UPM - DESCENT, descent=-DESCENT)
    fb.setupNameTable({"familyName": FAMILY, "styleName": "Regular"})
    fb.setupOS2(
        sTypoAscender=UPM - DESCENT,
        sTypoDescender=-DESCENT,
        usWinAscent=UPM - DESCENT,
        usWinDescent=DESCENT,
    )
    fb.setupPost()
    fb.save(out)
    print(out)


if __name__ == "__main__":
    main()
