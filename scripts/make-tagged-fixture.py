#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
"""Write the tagged PDF fixture testdata/tagged.pdf.

    python3 -I scripts/make-tagged-fixture.py

One page written here byte by byte (ISO 32000-1:2008, 14.7 and 14.8): a
heading, two paragraphs, a figure with `Alt`, a paragraph holding a link
whose annotation the structure tree names by an `OBJR`, and a side note.
The side note is painted second, high on the page, and is last in the
structure tree, so only a reader that follows the tree reads it last.

The `ParentTree` and the `IDTree` are objects of their own, as most writers
have them. The fonts are two of the standard fourteen, so nothing is
embedded and everything in the file is ours, under the licence the file
names in its comment lines.

The tests of crates/kernkraft-pdf/tests/annot/tagged.rs state what the file
holds from the object numbers and texts below, so a change here is a change
there.
"""

import pathlib

OUT = pathlib.Path(__file__).resolve().parent.parent / "testdata" / "tagged.pdf"

# The second line marks the file as holding bytes above 127 (7.5.2).
HEADER = (
    b"%PDF-1.7\n"
    b"%\xe2\xe3\xcf\xd3\n"
    b"% SPDX-License-Identifier: AGPL-3.0-or-later\n"
    b"% Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)\n"
)


def shown(tag, mcid, font, size, x, y, text):
    """One marked-content sequence showing one line."""
    return (
        f"/{tag} << /MCID {mcid} >> BDC BT /{font} {size} Tf "
        f"{x} {y} Td ({text}) Tj ET EMC\n"
    )


CONTENT = (
    shown("H1", 0, "F2", 18, 72, 720, "A tagged page")
    + shown("P", 5, "F1", 10, 400, 690, "A side note, read last.")
    + shown("P", 1, "F1", 12, 72, 660, "The first paragraph of the page.")
    + shown("P", 2, "F1", 12, 72, 620, "The second paragraph follows it.")
    + "/Figure << /MCID 3 >> BDC 0.5 g 72 500 80 80 re f 0 g 160 500 12 80 re f EMC\n"
    + shown("Link", 4, "F1", 12, 72, 460, "Back to the top")
).encode("ascii")


def element(kind, parent, kids, extra=""):
    return (
        f"<< /Type /StructElem /S /{kind} /P {parent} 0 R /Pg 3 0 R "
        f"{extra}/K {kids} >>"
    )


OBJECTS = {
    1: "<< /Type /Catalog /Pages 2 0 R /Lang (en-GB) "
    "/MarkInfo << /Marked true >> /StructTreeRoot 10 0 R >>",
    2: "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    3: "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
    "/Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R "
    "/Annots [8 0 R] /StructParents 0 /Tabs /S >>",
    4: None,
    5: "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica "
    "/Encoding /WinAnsiEncoding >>",
    6: "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold "
    "/Encoding /WinAnsiEncoding >>",
    7: "<< /Title (A tagged page) /Producer (kernkraft make-tagged-fixture.py) >>",
    8: "<< /Type /Annot /Subtype /Link /Rect [72 456 160 472] /Border [0 0 0] "
    "/Dest [3 0 R /Fit] /Contents (Back to the top of the page) "
    "/StructParent 1 >>",
    10: "<< /Type /StructTreeRoot /K 11 0 R /ParentTree 20 0 R "
    "/ParentTreeNextKey 2 /IDTree 21 0 R >>",
    11: "<< /Type /StructElem /S /Document /P 10 0 R "
    "/K [12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R] >>",
    12: element("H1", 11, "0", "/ID (heading) "),
    13: element("P", 11, "1"),
    14: element("P", 11, "2"),
    15: element("Figure", 11, "3", "/Alt (A grey square beside a black bar) "),
    16: element("P", 11, "[18 0 R]"),
    17: element("P", 11, "5"),
    18: element("Link", 16, "[4 19 0 R]"),
    19: "<< /Type /OBJR /Pg 3 0 R /Obj 8 0 R >>",
    20: "<< /Nums [0 22 0 R 1 18 0 R] >>",
    21: "<< /Names [(heading) 12 0 R] >>",
    # The elements of the page's sequences, by MCID.
    22: "[12 0 R 13 0 R 14 0 R 15 0 R 18 0 R 17 0 R]",
}


def body(number):
    text = OBJECTS[number]
    if text is None:
        return b"<< /Length %d >>\nstream\n%sendstream" % (len(CONTENT), CONTENT)
    return text.encode("ascii")


def build():
    out = bytearray(HEADER)
    offsets = {}
    for number in sorted(OBJECTS):
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body(number))
    xref = len(out)
    size = max(OBJECTS) + 1
    # The free numbers in order, each naming the next and the last naming 0.
    free = [number for number in range(size) if number not in OBJECTS]
    following = dict(zip(free, free[1:] + [0]))
    out += b"xref\n0 %d\n" % size
    for number in range(size):
        if number in offsets:
            out += b"%010d 00000 n \n" % offsets[number]
        else:
            generation = 65535 if number == 0 else 0
            out += b"%010d %05d f \n" % (following[number], generation)
    identifier = b"<6B65726E6B726166742074616767656421>"
    out += b"trailer\n<< /Size %d /Root 1 0 R /Info 7 0 R /ID [%s %s] >>\n" % (
        size,
        identifier,
        identifier,
    )
    out += b"startxref\n%d\n%%%%EOF\n" % xref
    return bytes(out)


if __name__ == "__main__":
    OUT.write_bytes(build())
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes)")
