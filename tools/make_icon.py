"""Draw Burrow's app icon and write a multi-size .ico (PNG-compressed entries).

The mark ("night tile"): a rounded dark green tile with a burrow slot across it, and two
glowing half-moon eyes peering out. Deep green for stable builds, dark blue with --nightly.

Usage: python tools/make_icon.py assets/burrow.ico [preview.png] [--nightly]
"""
import struct
import sys

from PySide6.QtCore import QBuffer, QByteArray, QIODevice, QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QGuiApplication, QImage, QLinearGradient, QPainter, QPainterPath, QRadialGradient

SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
TILE = ("#1e4d34", "#0b2418")                          # the tile, top left to bottom right
SLOT = "#04110a"
EYES = ("#d9ffe9", "#5ff2a4", "#22c26e")                # the glow: centre, middle, edge
NIGHTLY = (("#244a8a", "#0c1a38"), "#040a18")           # dark blue tile and slot for nightly builds


def _rounded(x, y, w, h, r):
    p = QPainterPath()
    p.addRoundedRect(QRectF(x, y, w, h), r, r)
    return p


def draw(p: QPainter, size: int):
    """The tile, the slot and two half-moon eyes. Tiny sizes fill more of the square and get a
    taller slot and bigger eyes, so they stay readable in the taskbar."""
    small = size <= 24
    s = size / 256.0
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(Qt.PenStyle.NoPen)
    m, r = (8, 48) if small else (16, 56)               # margin and corner radius (of 256)
    tile = _rounded(m * s, m * s, (256 - 2 * m) * s, (256 - 2 * m) * s, r * s)
    g = QLinearGradient(QPointF(m * s, m * s), QPointF((256 - m) * s, (256 - m) * s))
    g.setColorAt(0, QColor(TILE[0]))
    g.setColorAt(1, QColor(TILE[1]))
    p.fillPath(tile, g)
    # the slot: a rounded band across the middle
    sx, sh = (30, 84) if small else (48, 60)
    sy = 128 - sh / 2 + 2
    p.fillPath(_rounded(sx * s, sy * s, (256 - 2 * sx) * s, sh * s, sh / 2 * s), QColor(SLOT))
    # the eyes: half-moons (flat side down) sitting in the slot, glowing
    er = 26 if small else 18
    base = sy + sh / 2 + (er * 0.35)
    for cx in (100 if not small else 92, 156 if not small else 164):
        eye = QPainterPath()
        eye.moveTo((cx - er) * s, base * s)
        eye.arcTo(QRectF((cx - er) * s, (base - er) * s, 2 * er * s, 2 * er * s), 180, -180)
        eye.closeSubpath()
        glow = QRadialGradient(QPointF(cx * s, (base - er * 0.35) * s), er * s)
        glow.setColorAt(0, QColor(EYES[0]))
        glow.setColorAt(0.55, QColor(EYES[1]))
        glow.setColorAt(1, QColor(EYES[2]))
        p.fillPath(eye, glow)


def render(size: int) -> QImage:
    img = QImage(size, size, QImage.Format.Format_ARGB32_Premultiplied)
    img.fill(Qt.GlobalColor.transparent)
    p = QPainter(img)
    draw(p, size)
    p.end()
    return img


def png_bytes(img: QImage) -> bytes:
    ba = QByteArray()
    buf = QBuffer(ba)
    buf.open(QIODevice.OpenModeFlag.WriteOnly)
    img.save(buf, "PNG")
    return bytes(ba.data())


def write_ico(out: str):
    images = [(sz, png_bytes(render(sz))) for sz in SIZES]
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries, blobs = b"", b""
    for sz, data in images:
        dim = 0 if sz >= 256 else sz
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    with open(out, "wb") as f:
        f.write(header + entries + blobs)
    print("wrote", out)


def write_preview(out: str):
    """All sizes at 1:1 on light and dark strips, plus a 4x enlargement of 16 and 24 px."""
    shown = [256, 128, 64, 48, 32, 24, 16]
    w = sum(shown) + 24 * (len(shown) + 1) + 2 * (64 + 96 + 24)
    h = 2 * (256 + 48)
    sheet = QImage(w, h, QImage.Format.Format_ARGB32_Premultiplied)
    p = QPainter(sheet)
    for row, bg in enumerate(("#f3f4f6", "#1b1c1f")):
        y0 = row * (h // 2)
        p.fillRect(0, y0, w, h // 2, QColor(bg))
        x = 24
        for sz in shown:
            p.drawImage(x, y0 + 24 + (256 - sz) // 2, render(sz))
            x += sz + 24
        for sz in (16, 24):
            big = render(sz).scaled(sz * 4, sz * 4, Qt.AspectRatioMode.KeepAspectRatio,
                                    Qt.TransformationMode.FastTransformation)
            p.drawImage(x, y0 + 24 + (256 - sz * 4) // 2, big)
            x += sz * 4 + 24
    p.end()
    sheet.save(out)
    print("wrote", out)


if __name__ == "__main__":
    app = QGuiApplication(sys.argv[:1])  # noqa: F841 - needed for QPainter
    args = [a for a in sys.argv[1:] if a != "--nightly"]
    if "--nightly" in sys.argv:
        TILE, SLOT = NIGHTLY
    write_ico(args[0] if args else "assets/burrow.ico")
    if len(args) > 1:
        write_preview(args[1])
