"""Drag a box over items to select them, like Windows: a see-through box in the accent color
with a crisp edge. Shared by the list (FileTree) and the thumbnail / River views.

The list does its own selecting (whole rows the box crosses, even past the edge while it
scrolls); the thumbnail views let Qt select (it already knows where every picture is) and
only borrow the drawing."""
from __future__ import annotations

from PySide6.QtCore import QPoint, QRect, QRectF
from PySide6.QtGui import QColor, QPainter, QPen

from . import theme


def paint(viewport, rect: QRect):
    """Draw the box on a view's viewport (call at the end of its paintEvent)."""
    if rect is None or rect.isNull() or rect.width() < 2 and rect.height() < 2:
        return
    accent = QColor(theme.colors()["accent"])
    fill = QColor(accent)
    fill.setAlpha(70)
    p = QPainter(viewport)
    p.setPen(QPen(accent, 1))
    p.setBrush(fill)
    p.drawRect(QRectF(rect).adjusted(0.5, 0.5, -0.5, -0.5))
    p.end()


def box(anchor_content: QPoint, pos: QPoint, offset: QPoint) -> QRect:
    """The box in viewport coordinates, from an anchor kept in content coordinates (so it
    stays put while the view scrolls) to the mouse."""
    return QRect(anchor_content - offset, pos).normalized()
