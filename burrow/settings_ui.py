"""Settings, laid out like a modern settings app.

One scrolling page of sections, with the sections listed (with icons) on the left and a search
box that filters every setting by its name and explanation. Each setting is a row: an icon, a
plain title, one line on what it does, and its control on the right (a switch, or a choice).
Appearance is chosen from small pictures of each option instead of names.

The values live in the same widgets as before (self._checks, self.theme, self.palette, ...), so
saving, and the tests, work as they did: the pictures and switches only drive those widgets.
Styled with one small style sheet on this dialog only (never on the file lists)."""
from __future__ import annotations

import os
from datetime import datetime

from PySide6.QtCore import QRectF, QSize, Qt
from PySide6.QtGui import QColor, QFont, QPainter, QPen
from PySide6.QtWidgets import (QAbstractButton, QButtonGroup, QCheckBox, QComboBox, QDialog, QFileDialog, QFrame,
                               QHBoxLayout, QLabel, QLineEdit, QListWidget, QListWidgetItem, QMessageBox,
                               QPushButton, QScrollArea, QSlider, QVBoxLayout, QWidget)

from . import fileops
from . import theme as T
from .config import DATE_FORMATS, Config

# Segoe Fluent Icons / MDL2 glyphs used here (drawn with the system icon font)
G = {
    "appearance": "\ue790", "browse": "\ue8b7", "preview": "\ue8ff", "sidebar": "\ue8a0", "status": "\ue9f9",
    "keys": "\ue765", "windows": "\ue770", "copy": "\ue8c8", "search": "\ue721", "update": "\ue895",
    "theme": "\ue793", "colors": "\ue790", "accent": "\ue7e6", "spacing": "\ue740", "toolbar": "\ue8a9",
    "material": "\uf4a5", "hover": "\ue962", "date": "\ue787", "folder": "\ue8b7", "tab": "\uec6c",
    "hidden": "\ued1a", "foldercolor": "\ue790", "tag": "\ue8ec", "fit": "\ue9a6", "size": "\ue9f9",
    "wheel": "\ue962", "drive": "\ueda2", "clip": "\ue77f", "rename": "\ue8ac", "archive": "\ue7b8",
    "network": "\ue968", "photo": "\ueb9f", "video": "\ue714", "seek": "\ue893", "text": "\ue8a5",
    "syntax": "\ue943", "box": "\ue7b8", "book": "\ue8f1", "space": "\ue8ff", "handle": "\ue76f",
    "places": "\ue80f", "cloud": "\ue753", "drag": "\ue7c2", "eject": "\ue7e7", "arrows": "\ue8ab",
    "views": "\ue8a9", "slider": "\ue9e9", "storage": "\ueda2", "trash": "\ue74d", "shield": "\uea18",
    "open": "\ue8e5", "wink": "\ue765", "tray": "\ue7e8", "pin": "\ue718", "tc": "\ue8c8", "close": "\ue8bb",
    "ev": "\ue721", "check": "\ue73e", "info": "\ue946", "textsize": "\ue8d2",
}


def _glyph(name: str, size: int = 16, color: str | None = None) -> QLabel:
    lbl = QLabel(G.get(name, G["info"]))
    f = QFont(T._icon_family())
    f.setPixelSize(size)
    lbl.setFont(f)
    lbl.setFixedWidth(size + 14)
    lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
    lbl.setObjectName("glyph")
    if color:
        lbl.setStyleSheet(f"color: {color};")
    return lbl


class Switch(QCheckBox):
    """An on/off switch (a QCheckBox underneath, so isChecked()/setChecked() work as before)."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setFixedSize(44, 24)

    def sizeHint(self):
        return QSize(44, 24)

    def hitButton(self, pos):
        return self.rect().contains(pos)

    def paintEvent(self, _ev):
        c = T.colors()
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        r = QRectF(2, 3, 40, 18)
        on = self.isChecked()
        if not self.isEnabled():
            p.setOpacity(0.45)
        p.setPen(Qt.PenStyle.NoPen if on else QPen(QColor(c["dim"]), 1.2))
        p.setBrush(QColor(c["accent"]) if on else QColor(0, 0, 0, 0))
        p.drawRoundedRect(r, 9, 9)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor("#ffffff") if on else QColor(c["dim"]))
        d = 12 if on else 10
        cx = r.right() - 9 if on else r.left() + 9
        p.drawEllipse(QRectF(cx - d / 2, r.center().y() - d / 2, d, d))
        p.end()


class Tile(QAbstractButton):
    """A picture of one choice, with its name under it. paint(painter, rect) draws the picture."""

    def __init__(self, label: str, paint, tip: str = "", w: int = 132, h: int = 96, parent=None):
        super().__init__(parent)
        self.setCheckable(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.label, self._paint = label, paint
        self.setFixedSize(w, h)
        if tip:
            self.setToolTip(tip)

    def paintEvent(self, _ev):
        c = T.colors()
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        pic = QRectF(4, 4, self.width() - 8, self.height() - 30)
        p.save()
        p.setClipRect(pic)
        self._paint(p, pic)
        p.restore()
        sel = self.isChecked()
        p.setPen(QPen(QColor(c["accent"] if sel else c["border"]), 2.4 if sel else 1))
        p.setBrush(Qt.BrushStyle.NoBrush)
        p.drawRoundedRect(pic.adjusted(-1, -1, 1, 1), 8, 8)
        f = QFont(self.font())
        f.setBold(sel)
        p.setFont(f)
        p.setPen(QColor(c["text"] if sel else c["dim"]))
        p.drawText(QRectF(0, pic.bottom() + 4, self.width(), 22), Qt.AlignmentFlag.AlignCenter, self.label)
        p.end()


class Dot(QAbstractButton):
    """A round color choice (Minimal's accents)."""

    def __init__(self, color: str, tip: str, parent=None):
        super().__init__(parent)
        self.setCheckable(True)
        self.color = color
        self.setToolTip(tip)
        self.setFixedSize(34, 34)
        self.setCursor(Qt.CursorShape.PointingHandCursor)

    def paintEvent(self, _ev):
        c = T.colors()
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        if self.isChecked():
            p.setPen(QPen(QColor(c["accent"]), 2.4))
            p.setBrush(Qt.BrushStyle.NoBrush)
            p.drawEllipse(QRectF(2, 2, 30, 30))
        p.setPen(QPen(QColor(0, 0, 0, 40), 1))
        p.setBrush(QColor(self.color))
        p.drawEllipse(QRectF(7, 7, 20, 20))
        p.end()


# ----- the little pictures --------------------------------------------------------------------------
def _mini_window(p, r: QRectF, c: dict, roomy=False, simple=False, rows=5):
    """A tiny Burrow window in these colors: title strip, sidebar, rows, one selected."""
    p.fillRect(r, QColor(c["window"]))
    top = 8 if simple else 14
    p.fillRect(QRectF(r.left(), r.top(), r.width(), top), QColor(c["window"]))
    if not simple:                                  # the button row
        for i in range(5):
            p.fillRect(QRectF(r.left() + 30 + i * 12, r.top() + 4, 8, 4), QColor(c["dim"]))
    p.fillRect(QRectF(r.left() + 26, r.top() + top - 6, r.width() - 34, 4), QColor(c["border"]))
    side = QRectF(r.left(), r.top() + top, 24, r.height() - top)
    p.fillRect(side, QColor(c["panel"]))
    for i in range(4):
        p.fillRect(QRectF(side.left() + 5, side.top() + 6 + i * (9 if roomy else 7), 13, 3), QColor(c["dim"]))
    body = QRectF(side.right(), side.top(), r.right() - side.right(), side.height())
    p.fillRect(body, QColor(c["base"]))
    step = 11 if roomy else 8
    for i in range(rows):
        y = body.top() + 4 + i * step
        if y + step > body.bottom():
            break
        if i == 1:
            p.fillRect(QRectF(body.left() + 2, y - 1, body.width() - 4, step - 1), QColor(c["select"]))
        p.fillRect(QRectF(body.left() + 6, y + step / 2 - 2, 6, 4), QColor(c["accent"]) if i == 1 else QColor("#e8b84a"))
        p.fillRect(QRectF(body.left() + 16, y + step / 2 - 1.5, body.width() * 0.45, 3), QColor(c["text"]))


def _palette_colors(key: str, mode: str) -> dict:
    pal = T.PALETTES.get(key) or T.PALETTES["burrow"]
    return pal.get(pal.get("only") or mode) or pal["light"]


# ----- rows and sections ----------------------------------------------------------------------------
class Row(QFrame):
    """One setting: icon, title, explanation, control. Clicking the row flips a switch."""

    def __init__(self, icon: str, title: str, desc: str, control: QWidget | None = None, below: QWidget | None = None):
        super().__init__()
        self.setObjectName("row")
        self.control = control
        self.words = f"{title} {desc}".lower()
        lay = QVBoxLayout(self)
        lay.setContentsMargins(14, 10, 14, 10)
        lay.setSpacing(8)
        top = QHBoxLayout()
        top.setSpacing(10)
        top.addWidget(_glyph(icon, 17), 0, Qt.AlignmentFlag.AlignTop)
        text = QVBoxLayout()
        text.setSpacing(1)
        t = QLabel(title)
        t.setObjectName("rowTitle")
        t.setWordWrap(True)
        text.addWidget(t)
        if desc:
            d = QLabel(desc)
            d.setObjectName("rowDesc")
            d.setWordWrap(True)
            text.addWidget(d)
        top.addLayout(text, 1)
        if control is not None:
            top.addWidget(control, 0, Qt.AlignmentFlag.AlignVCenter)
        lay.addLayout(top)
        if below is not None:
            wrap = QHBoxLayout()
            wrap.setContentsMargins(41, 0, 0, 0)
            wrap.addWidget(below, 1)
            lay.addLayout(wrap)
        if isinstance(control, Switch):
            self.setCursor(Qt.CursorShape.PointingHandCursor)

    def mouseReleaseEvent(self, ev):
        if isinstance(self.control, Switch) and self.control.isEnabled() and ev.button() == Qt.MouseButton.LeftButton:
            self.control.toggle()
        super().mouseReleaseEvent(ev)


class Section(QWidget):
    def __init__(self, icon: str, title: str, sub: str = ""):
        super().__init__()
        self.title = title
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 18, 0, 4)
        lay.setSpacing(8)
        head = QHBoxLayout()
        head.addWidget(_glyph(icon, 20, T.colors()["accent"]))
        h = QLabel(title)
        h.setObjectName("sectionTitle")
        head.addWidget(h, 1)
        lay.addLayout(head)
        if sub:
            s = QLabel(sub)
            s.setObjectName("sectionSub")
            s.setWordWrap(True)
            lay.addWidget(s)
        self.card = QFrame()
        self.card.setObjectName("card")
        self.card_lay = QVBoxLayout(self.card)
        self.card_lay.setContentsMargins(0, 2, 0, 2)
        self.card_lay.setSpacing(0)
        lay.addWidget(self.card)
        self.rows: list[Row] = []

    def add(self, row: Row) -> Row:
        if self.rows:
            line = QFrame()
            line.setObjectName("hairline")
            line.setFixedHeight(1)
            self.card_lay.addWidget(line)
            row.line = line
        else:
            row.line = None
        self.card_lay.addWidget(row)
        self.rows.append(row)
        return row

    def filter(self, words: list[str]) -> bool:
        """Show the rows matching every word. A word also matches by its stem, so "delete"
        finds "deleting"."""
        shown = 0
        here = self.title.lower()
        for r in self.rows:
            text = r.words + " " + here
            on = all(w in text or (len(w) > 4 and w[:5] in text) for w in words)
            r.setVisible(on)
            if r.line is not None:
                r.line.setVisible(on and shown > 0)
            shown += on
        self.setVisible(shown > 0)
        return shown > 0


# ----- the dialog ------------------------------------------------------------------------------------
class SettingsDialog(QDialog):
    """Settings: sections on the left, every setting explained on the right, a search box."""

    def __init__(self, config: Config, parent=None):
        super().__init__(parent)
        from . import backdrop as _bd
        from . import everything, integration
        self.config = config
        self.setWindowTitle("Settings")
        self.resize(940, 720)
        self.setMinimumSize(720, 520)
        self._checks: dict[str, QCheckBox] = {}
        c = T.colors()
        mode = c["name"]

        def sw(key):
            s = Switch()
            s.setChecked(bool(config.get(key)))
            self._checks[key] = s
            return s

        def combo(items, value, width=220):
            cb = QComboBox()
            for label, data in items:
                cb.addItem(label, data)
            cb.setCurrentIndex(max(cb.findData(value), 0))
            cb.setMinimumWidth(width)
            return cb

        sections: list[Section] = []

        def section(icon, title, sub=""):
            s = Section(icon, title, sub)
            sections.append(s)
            return s

        def toggle(sec, key, icon, title, desc):
            return sec.add(Row(icon, title, desc, sw(key)))

        # ===== Appearance ======================================================================
        app = section("appearance", "Appearance", "How Burrow looks. Pick from the pictures.")
        # theme
        self.theme = combo([("Match Windows", "system"), ("Light", "light"), ("Dark", "dark")], config.get("theme"))
        light, dark = T.PALETTES["burrow"]["light"], T.PALETTES["burrow"]["dark"]

        def sys_pic(p, r):
            _mini_window(p, r, light)
            p.save()
            p.setClipRect(QRectF(r.center().x(), r.top(), r.width() / 2, r.height()))
            _mini_window(p, r, dark)
            p.restore()
        tiles = self._tiles(self.theme, {"system": ("Match Windows", sys_pic),
                                         "light": ("Light", lambda p, r: _mini_window(p, r, light)),
                                         "dark": ("Dark", lambda p, r: _mini_window(p, r, dark))})
        app.add(Row("theme", "Light or dark", "Follow Windows, or always light, or always dark.", below=tiles))
        # colors
        self.palette = QComboBox()
        for key, label in T.PALETTE_NAMES.items():
            self.palette.addItem(label, key)
        pal = str(config.get("palette"))
        self.palette.setCurrentIndex(max(self.palette.findData("minimal" if pal.startswith("minimal") else pal), 0))
        self.accent = QComboBox()
        for key, (label, _a, _w) in T.MINIMAL_ACCENTS.items():
            self.accent.addItem(label, key)
        self.accent.setCurrentIndex(max(self.accent.findData(pal.partition("-")[2] or "white"), 0))
        opts = {}
        for key, label in T.PALETTE_NAMES.items():
            name, _, hint = label.partition(" (")
            pk = f"minimal-{self.accent.currentData()}" if key == "minimal" else key
            opts[key] = (name, (lambda pk: lambda p, r: _mini_window(p, r, _palette_colors(pk, mode)))(pk),
                         hint.rstrip(")"))
        ctiles = self._tiles(self.palette, opts, per_row=4)
        app.add(Row("colors", "Colors", "A color set for the whole window. Each picture shows it in your current "
                    "light or dark mode.", below=ctiles))
        # accent dots
        dots = QWidget()
        dl = QHBoxLayout(dots)
        dl.setContentsMargins(0, 0, 0, 0)
        dl.setSpacing(4)
        grp = QButtonGroup(self)
        grp.setExclusive(True)
        for i, (key, (label, color, _w)) in enumerate(T.MINIMAL_ACCENTS.items()):
            d = Dot(color, label)
            d.setChecked(i == self.accent.currentIndex())
            d.clicked.connect(lambda _=False, i=i: self.accent.setCurrentIndex(i))
            grp.addButton(d)
            dl.addWidget(d)
        dl.addStretch(1)
        self._accent_row = app.add(Row("accent", "Minimal accent",
                                       "The color Minimal uses for selections. White, beige, light green, blue and "
                                       "pink are soft; navy, forest green and brown leather are deep.", below=dots))
        self._accent_row.setVisible(self.palette.currentData() == "minimal")
        self.palette.currentIndexChanged.connect(
            lambda: self._accent_row.setVisible(self.palette.currentData() == "minimal"))
        self.accent.setEnabled(self.palette.currentData() == "minimal")
        self.palette.currentIndexChanged.connect(
            lambda: self.accent.setEnabled(self.palette.currentData() == "minimal"))
        cur = _palette_colors(f"minimal-{self.accent.currentData()}" if pal.startswith("minimal") else pal, mode)
        # spacing and toolbar
        self.text_size = combo([("Smaller", 90), ("Standard", 100), ("Large", 112), ("Larger", 125),
                                ("Largest", 150)], int(config.get("text_size") or 100))
        self.text_size.setParent(self)
        self.text_size.hide()

        def text_pic(pct):
            def paint(p, r):
                p.fillRect(r, QColor(cur["base"]))
                f = QFont(T.ui_font())
                f.setPointSizeF(f.pointSizeF() / max(0.5, T.TEXT_SIZE / 100) * pct / 100)
                p.setFont(f)
                p.setPen(QColor(cur["text"]))
                p.drawText(r.adjusted(8, 6, -4, -4), Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignTop,
                           "Downloads\nPhotos\nReport.pdf")
            return paint
        cur = _palette_colors(f"minimal-{self.accent.currentData()}" if pal.startswith("minimal") else pal, mode)
        app.add(Row("textsize", "Text size", "Bigger or smaller text everywhere in Burrow. It follows Windows' own Text size "
                    "too, and stays sharp on every screen.",
                    below=self._tiles(self.text_size, {v: (lbl, text_pic(v)) for lbl, v in
                                                       [("Smaller", 90), ("Standard", 100), ("Large", 112),
                                                        ("Larger", 125), ("Largest", 150)]}, per_row=5,
                                         tile_w=112)))
        self.spacing = combo([("Standard", "standard"), ("Roomy", "roomy")], config.get("spacing"))
        app.add(Row("spacing", "Spacing", "Roomy gives rows, the sidebar and the toolbar more room to breathe.",
                    below=self._tiles(self.spacing, {
                        "standard": ("Standard", lambda p, r: _mini_window(p, r, cur, rows=7)),
                        "roomy": ("Roomy", lambda p, r: _mini_window(p, r, cur, roomy=True, rows=7))})))
        self.toolbar_style = combo([("Full", "full"), ("Simple", "simple")], config.get("toolbar_style"))
        app.add(Row("toolbar", "Toolbar", "Simple keeps one slim row: back, forward, up, the path, search, sort and "
                    "the views. Everything else stays in the ☰ menu and on its shortcut.",
                    below=self._tiles(self.toolbar_style, {
                        "full": ("Full", lambda p, r: _mini_window(p, r, cur)),
                        "simple": ("Simple", lambda p, r: _mini_window(p, r, cur, simple=True))})))
        # material, hover, dates
        self.backdrop = combo([(v, k) for k, v in _bd.NAMES.items()], config.get("backdrop"), 260)
        self.backdrop_tint = combo([("Clear (most see-through)", "clear"), ("Light", "light"), ("Medium", "medium"),
                                    ("Strong (more solid)", "strong")], config.get("backdrop_tint"))
        if not _bd.supported():
            for w in (self.backdrop, self.backdrop_tint):
                w.setEnabled(False)
                w.setToolTip("Needs Windows 11 22H2 or newer")
        app.add(Row("material", "Window material", "Let the desktop show softly through the window (Mica, Acrylic). "
                    "Windows draws it, so it costs almost nothing.", self.backdrop))
        app.add(Row("material", "How see-through", "How much of the desktop shows through the material.",
                    self.backdrop_tint))
        hov = QWidget()
        hl = QHBoxLayout(hov)
        hl.setContentsMargins(0, 0, 0, 0)
        self.hover = QSlider(Qt.Orientation.Horizontal)
        self.hover.setRange(0, 100)
        self._hover_was = int(config.get("hover_strength"))
        self.hover.setValue(self._hover_was)
        self.hover.setFixedWidth(200)
        self.hover.valueChanged.connect(lambda v: config.set("hover_strength", v))     # see it as you drag
        hl.addWidget(QLabel("Off"))
        hl.addWidget(self.hover)
        hl.addWidget(QLabel("Strong"))
        app.add(Row("hover", "Hover highlight", "How visible the row under the mouse is. Changes as you drag.", hov))
        now = datetime.now()
        self.date_fmt = combo([(now.strftime(f), f) for f in DATE_FORMATS], config.get("date_format"))
        app.add(Row("date", "Date format", "How dates show in the list and the details.", self.date_fmt))

        # ===== Browsing ========================================================================
        br = section("browse", "Browsing", "Opening folders and what the file list shows.")
        self.new_tab = QLineEdit(config.get("new_tab_path"))
        self.new_tab.setPlaceholderText("Home folder")
        pick = QPushButton("Browse…")
        pick.clicked.connect(self._browse_new_tab)
        nt = QWidget()
        nl = QHBoxLayout(nt)
        nl.setContentsMargins(0, 0, 0, 0)
        nl.addWidget(self.new_tab, 1)
        nl.addWidget(pick)
        br.add(Row("tab", "New tabs open", "The folder a new tab starts in. Empty means your home folder.", below=nt))
        self.view_mode = combo([("List", "list"), ("Columns", "columns"), ("Thumbnails", "thumbs"),
                                ("River (photos)", "river")], config.get("view_mode"), 180)
        br.add(Row("views", "New tabs show", "The view a new tab starts with.", self.view_mode))
        toggle(br, "show_hidden", "hidden", "Hidden files", "Show hidden and system files, dimmed.")
        toggle(br, "show_folder_icons", "foldercolor", "Folder colors and icons",
               "Show the colors and custom icons folders have in Explorer.")
        toggle(br, "show_tags", "tag", "Color tags", "Tag dots on files, the Tags menu and the Tags sidebar section.")
        toggle(br, "auto_fit_columns", "fit", "Fit columns to their content",
               "Each column takes the width of its widest item. Turn off to keep your own widths.")
        toggle(br, "columns_sizes", "size", "Sizes in columns view",
               "A small size after each name; folder sizes come from Everything.")
        toggle(br, "ctrl_wheel_icon_size", "wheel", "Ctrl + wheel resizes icons", "Hold Ctrl and scroll to zoom.")
        toggle(br, "drive_usage_bars", "drive", "Drive fullness bars", "This PC shows how full each drive is.")
        toggle(br, "clipboard_marks", "clip", "Tint copied and cut items",
               "Copied items turn cyan, cut ones yellow, items being pasted green.")
        toggle(br, "bulk_rename_f2", "rename", "F2 on several items: Bulk rename",
               "With more than one item selected, F2 opens Bulk rename.")
        toggle(br, "context_archive", "archive", "Archive entries in the right-click menu",
               "Extract and Add to archive, with NanaZip, 7-Zip, WinRAR or Windows' own tar.")
        toggle(br, "network_keepalive", "network", "Keep network drives awake",
               "Touches an open network folder every 4 minutes so Windows doesn't drop it.")

        # ===== Previews ========================================================================
        pv = section("preview", "Previews", "What the preview pane shows for the selected file. Turned-off "
                     "previews still show the file's details.")
        toggle(pv, "preview_images", "photo", "Photos and PDFs", "Photos (RAW too) and PDF pages, zoomable.")
        toggle(pv, "preview_media", "video", "Video and music", "A player right in the pane.")
        toggle(pv, "media_arrow_seek", "seek", "Arrow keys seek", "← / → skip through the playing video or song "
               "(with Shift: 30 seconds).")
        toggle(pv, "preview_text", "text", "Text files", "YAML, JSON, code, logs and other text.")
        toggle(pv, "text_syntax_colors", "syntax", "Syntax colors", "Color code and data in text previews.")
        toggle(pv, "preview_archives", "box", "Archive contents", "What's inside zip, rar and 7z files.")
        toggle(pv, "preview_folders", "folder", "Folder contents", "A peek inside the selected folder.")
        toggle(pv, "preview_epub", "book", "EPUB books", "Cover, details and a chapter reader.")
        toggle(pv, "space_quicklook", "space", "Space opens Quick Look",
               "A big preview window for photos, PDFs, Office files and more. Video and music play in the pane.")
        toggle(pv, "inspector_resizable", "handle", "Resizable previews", "Drag a handle to make the picture taller.")

        # ===== Sidebar =========================================================================
        sb = section("sidebar", "Sidebar", "Bookmarks and This PC are always there. Click a heading to fold it.")
        toggle(sb, "sidebar_places", "places", "Places", "Home, Desktop, Documents, Downloads…")
        toggle(sb, "sidebar_cloud", "cloud", "Cloud", "OneDrive, iCloud and other synced folders.")
        toggle(sb, "sidebar_tags", "tag", "Tags", "One entry per color tag.")
        toggle(sb, "sidebar_network", "network", "Network", "Network locations and mapped drives.")
        toggle(sb, "sidebar_drag_reorder", "drag", "Drag headings to reorder", "Put the sections in your own order.")
        toggle(sb, "sidebar_eject", "eject", "Eject buttons", "Next to USB drives, cards, DVDs and network drives.")
        toggle(sb, "arrow_sidebar_nav", "arrows", "Arrow keys reach the sidebar",
               "← from the file list goes to the sidebar; ↑ / ↓ there browse; → comes back.")

        # ===== Status bar ======================================================================
        st = section("status", "Status bar", "The thin bar at the bottom of the window.")
        toggle(st, "status_view_toggle", "views", "View buttons", "List, columns, thumbnails and river.")
        toggle(st, "status_icon_slider", "slider", "Icon size slider", "Drag to make icons bigger or smaller.")
        toggle(st, "status_storage_bar", "storage", "Storage pill", "How full the current drive is.")
        toggle(st, "status_auto_update", "update", "Check for updates button", "One click checks for a new version.")
        toggle(st, "status_update_button", "update", "Update button", "Shows when a new version is out.")

        # ===== Keyboard & safety ===============================================================
        ks = section("keys", "Keyboard and safety")
        self.shortcut_scheme = combo([("Windows Explorer", "explorer"), ("Burrow classic", "classic")],
                                     config.get("shortcut_scheme"), 200)
        ks.add(Row("keys", "Keyboard shortcuts", "Explorer's keys (F2, Ctrl+Shift+N…) or Burrow's older set.",
                   self.shortcut_scheme))
        toggle(ks, "confirm_delete", "trash", "Ask before the Recycle Bin", "A question before deleting with Del.")
        toggle(ks, "confirm_delete_permanent", "shield", "Ask before deleting for good",
               "A question before Shift+Del, which skips the Recycle Bin.")

        # ===== Windows =========================================================================
        wn = section("windows", "Windows", "How Burrow fits in with Windows.")
        self.default_fm = Switch()
        self.default_fm.setChecked(integration.is_default())
        self._default_was = self.default_fm.isChecked()
        wn.add(Row("open", "Open folders in Burrow",
                   "Folders opened from the desktop, Explorer, the Run box, shortcuts and other apps open here, "
                   "as tabs.", self.default_fm))
        toggle(wn, "win_e", "wink", "Win + E opens Burrow", "Burrow answers Win+E while it runs.")
        self.win_e_opens = combo([("A new window", "window"), ("A new tab", "tab")], config.get("win_e_opens"), 160)
        wn.add(Row("wink", "Win + E opens", "A new window, or a new tab in the open one.", self.win_e_opens))
        toggle(wn, "run_in_background", "tray", "Ready in the background",
               "Starts with Windows and waits in the tray, so it opens instantly. Closing the window hides it.")
        toggle(wn, "single_instance", "tab", "One Burrow", "Opening Burrow again adds a tab instead of a new window "
               "(from the next start).")
        toggle(wn, "quick_access_sync", "pin", "Bookmarks in Explorer",
               "Your bookmarks are pinned in Explorer's Quick Access, in the same order.")

        # ===== Copying =========================================================================
        cp = section("copy", "Copying", "Duplicating items in their own folder always uses the built-in copier.")
        self.use_tc = toggle(cp, "use_teracopy", "tc", "Copy with TeraCopy",
                             "Paste, drag and drop, Copy to and Move to go through TeraCopy.").control
        self.tc_path = QLineEdit(config.get("teracopy_path"))
        self.tc_path.setPlaceholderText("Found automatically")
        self.tc_path.textChanged.connect(self._update_tc_status)
        tb = QPushButton("Browse…")
        tb.clicked.connect(self._browse_tc)
        td = QPushButton("Detect")
        td.clicked.connect(self._detect_tc)
        tcw = QWidget()
        tl = QVBoxLayout(tcw)
        tl.setContentsMargins(0, 0, 0, 0)
        tr = QHBoxLayout()
        tr.addWidget(self.tc_path, 1)
        tr.addWidget(tb)
        tr.addWidget(td)
        tl.addLayout(tr)
        self.tc_status = QLabel()
        self.tc_status.setObjectName("rowDesc")
        self.tc_status.setWordWrap(True)
        tl.addWidget(self.tc_status)
        cp.add(Row("tc", "Where TeraCopy is", "Leave empty to find it automatically.", below=tcw))
        toggle(cp, "teracopy_close", "close", "Close TeraCopy when done", "Its window closes after the transfer.")

        # ===== Search & sizes ==================================================================
        ev = section("search", "Search and folder sizes",
                     ("✓ Everything is running." if everything.is_running() else
                      "⚠ Everything isn't running: start it and these work automatically."))
        toggle(ev, "everything_sizes", "size", "Folder sizes", "Sizes of folders, read from Everything in an instant "
               "(needs “Index folder size” in its options).")
        toggle(ev, "everything_search", "ev", "Type to search",
               "Typing in a folder searches it and everything inside it.")

        # ===== Updates =========================================================================
        up = section("update", "Updates")
        from . import __version__
        toggle(up, "check_updates", "update", "Look for updates", "Asks GitHub when Burrow starts. Nothing else is sent.")
        chk = QPushButton("Check now")
        chk.clicked.connect(lambda: (self.parent() and self.parent().check_updates()))
        up.add(Row("info", f"You have Burrow {__version__}", "Updating restarts Burrow and keeps your settings.", chk))

        for hidden in (self.theme, self.palette, self.accent, self.spacing, self.toolbar_style):
            hidden.setParent(self)        # they hold the values; the pictures above set them
            hidden.hide()

        # ===== layout ==========================================================================
        self._sections = sections
        page = QWidget()
        page.setObjectName("page")
        pl = QVBoxLayout(page)
        pl.setContentsMargins(24, 4, 24, 24)
        pl.setSpacing(0)
        for s in sections:
            pl.addWidget(s)
        self._nothing = QLabel("No setting matches that.")
        self._nothing.setObjectName("rowDesc")
        self._nothing.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._nothing.hide()
        pl.addWidget(self._nothing)
        pl.addStretch(1)
        self.scroll = QScrollArea()
        self.scroll.setWidgetResizable(True)
        self.scroll.setFrameShape(QFrame.Shape.NoFrame)
        self.scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.scroll.setWidget(page)
        self.scroll.verticalScrollBar().valueChanged.connect(self._sync_nav)

        self.search = QLineEdit()
        self.search.setPlaceholderText("Search settings")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self._filter)
        self.nav = QListWidget()
        self.nav.setObjectName("nav")
        self.nav.setIconSize(QSize(18, 18))
        for s, icon in zip(sections, ["appearance", "browse", "preview", "sidebar", "status", "keys", "windows",
                                      "copy", "search", "update"]):
            it = QListWidgetItem(G[icon] + "    " + s.title)
            self.nav.addItem(it)
        self.nav.currentRowChanged.connect(self._jump)
        left = QWidget()
        left.setObjectName("left")
        left.setFixedWidth(232)
        ll = QVBoxLayout(left)
        ll.setContentsMargins(14, 16, 10, 14)
        ll.setSpacing(10)
        title = QLabel("Settings")
        title.setObjectName("dialogTitle")
        ll.addWidget(title)
        ll.addWidget(self.search)
        ll.addWidget(self.nav, 1)

        self.save_btn = QPushButton("Save")
        self.save_btn.setObjectName("primary")
        self.save_btn.setDefault(True)
        self.save_btn.clicked.connect(self._save)
        cancel = QPushButton("Cancel")
        cancel.clicked.connect(self.reject)
        btns = QHBoxLayout()
        btns.setContentsMargins(24, 10, 24, 14)
        hint = QLabel("Changes apply when you save.")
        hint.setObjectName("rowDesc")
        btns.addWidget(hint)
        btns.addStretch(1)
        btns.addWidget(cancel)
        btns.addWidget(self.save_btn)
        right = QVBoxLayout()
        right.setContentsMargins(0, 0, 0, 0)
        right.setSpacing(0)
        right.addWidget(self.scroll, 1)
        bar = QFrame()
        bar.setObjectName("buttonBar")
        bar.setLayout(btns)
        right.addWidget(bar)
        root = QHBoxLayout(self)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)
        root.addWidget(left)
        root.addLayout(right, 1)
        self._style(c)
        self._update_tc_status()
        self.nav.setCurrentRow(0)
        self.search.setFocus()

    # ----- pictures as choices ----------------------------------------------------------------------
    def _tiles(self, combo: QComboBox, options: dict, per_row: int = 4, tile_w: int = 132) -> QWidget:
        """A row of picture tiles that set combo (which keeps the value, as before)."""
        from PySide6.QtWidgets import QGridLayout
        w = QWidget()
        g = QGridLayout(w)
        g.setContentsMargins(0, 2, 0, 0)
        g.setHorizontalSpacing(10)
        g.setVerticalSpacing(8)
        grp = QButtonGroup(w)
        grp.setExclusive(True)
        tiles = {}
        for i, (key, opt) in enumerate(options.items()):
            label, paint = opt[0], opt[1]
            tip = opt[2] if len(opt) > 2 else ""
            t = Tile(label, paint, tip, w=tile_w)
            t.setChecked(combo.currentData() == key)
            t.clicked.connect(lambda _=False, key=key: combo.setCurrentIndex(combo.findData(key)))
            grp.addButton(t)
            g.addWidget(t, i // per_row, i % per_row)
            tiles[key] = t
        g.setColumnStretch(per_row, 1)
        combo.currentIndexChanged.connect(lambda _i: tiles.get(combo.currentData()) and
                                          tiles[combo.currentData()].setChecked(True))
        return w

    # ----- navigation and search --------------------------------------------------------------------
    def _jump(self, i: int):
        if 0 <= i < len(self._sections) and not getattr(self, "_syncing", False):
            s = self._sections[i]
            if s.isVisible():
                self._jumping = True
                self.scroll.verticalScrollBar().setValue(max(0, s.y() - 4))
                self._jumping = False

    def _sync_nav(self, value: int):
        """Scrolling highlights the section you're in."""
        if getattr(self, "_jumping", False):
            return
        idx = 0
        for i, s in enumerate(self._sections):
            if s.isVisible() and s.y() - 40 <= value:
                idx = i
        self._syncing = True
        self.nav.setCurrentRow(idx)
        self._syncing = False

    def _filter(self, text: str):
        words = text.lower().split()
        any_shown = False
        for i, s in enumerate(self._sections):
            shown = s.filter(words)
            any_shown |= shown
            self.nav.item(i).setHidden(not shown)
        if self.palette.currentData() != "minimal" and not words:
            self._accent_row.setVisible(False)
        self._nothing.setVisible(not any_shown)
        self.scroll.verticalScrollBar().setValue(0)

    def _style(self, c: dict):
        sel = c["select"]
        self.setStyleSheet(f"""
QDialog {{ background: {c['window']}; }}
#left {{ background: {c['panel']}; border-right: 1px solid {c['border']}; }}
#dialogTitle {{ font-size: 15pt; font-weight: 600; color: {c['text']}; padding: 2px 4px 4px 4px; }}
#left QLineEdit {{ background: {c['base']}; border: 1px solid {c['border']}; border-radius: 8px; padding: 6px 10px; }}
#left QLineEdit:focus {{ border: 1px solid {c['accent']}; }}
#nav {{ background: transparent; border: none; outline: 0; font-family: "{T._icon_family()}", "Segoe UI Variable Text", "Segoe UI"; }}
#nav::item {{ padding: 8px 10px; border-radius: 8px; color: {c['text']}; margin: 1px 0; }}
#nav::item:hover {{ background: {c['chip']}; }}
#nav::item:selected {{ background: {sel}; color: {c['seltext']}; }}
#page {{ background: {c['window']}; }}
QScrollArea {{ background: {c['window']}; }}
#sectionTitle {{ font-size: 13pt; font-weight: 600; color: {c['text']}; }}
#sectionSub {{ color: {c['dim']}; padding-left: 34px; }}
#card {{ background: {c['base']}; border: 1px solid {c['border']}; border-radius: 10px; }}
#hairline {{ background: {c['border']}; margin: 0 14px; }}
#row {{ background: transparent; border-radius: 10px; }}
#row:hover {{ background: {c['hover']}; }}
#rowTitle {{ color: {c['text']}; font-size: 10pt; }}
#rowDesc {{ color: {c['dim']}; }}
#glyph {{ color: {c['dim']}; }}
#buttonBar {{ background: {c['window']}; border-top: 1px solid {c['border']}; }}
QPushButton {{ padding: 6px 16px; border-radius: 7px; border: 1px solid {c['border']}; background: {c['base']}; color: {c['text']}; }}
QPushButton:hover {{ background: {c['chip']}; }}
QPushButton#primary {{ background: {c['accent']}; color: white; border: 1px solid {c['accent']}; font-weight: 600; }}
QComboBox {{ padding: 4px 10px; border-radius: 7px; border: 1px solid {c['border']}; background: {c['base']}; color: {c['text']}; }}
QLineEdit {{ padding: 5px 9px; border-radius: 7px; border: 1px solid {c['border']}; background: {c['base']}; color: {c['text']}; }}
""" + T.scrollbar_qss(dict(c, palette="minimal")))

    # ----- the helpers the old dialog had -----------------------------------------------------------
    def _update_tc_status(self):
        typed = self.tc_path.text().strip()
        if typed and not os.path.isfile(typed):
            self.tc_status.setText("⚠ That file doesn't exist.")
            return
        found = fileops.find_teracopy(typed)
        self.tc_status.setText(f"✓ Using {found}" if found else
                               "⚠ TeraCopy wasn't found. Install it or browse to TeraCopy.exe; "
                               "until then the built-in copier is used.")

    def _browse_tc(self):
        p, _ = QFileDialog.getOpenFileName(self, "Locate TeraCopy.exe", self.tc_path.text() or "C:\\Program Files",
                                           "TeraCopy (TeraCopy.exe);;Programs (*.exe)")
        if p:
            self.tc_path.setText(os.path.normpath(p))

    def _detect_tc(self):
        found = fileops.find_teracopy("")
        self.tc_path.setText(found)
        if not found:
            self._update_tc_status()

    def _browse_new_tab(self):
        p = QFileDialog.getExistingDirectory(self, "Folder for new tabs", self.new_tab.text() or os.path.expanduser("~"))
        if p:
            self.new_tab.setText(os.path.normpath(p))

    def reject(self):
        if self.config.get("hover_strength") != self._hover_was:     # undo the live preview
            self.config.set("hover_strength", self._hover_was)
        super().reject()

    def _save(self):
        """Store every field, then let the window apply what changed."""
        from . import integration
        if self.default_fm.isChecked() != self._default_was:
            err = integration.set_default(self.default_fm.isChecked())
            if err:
                QMessageBox.warning(self, "Open folders in Burrow", f"Couldn't change the setting: {err}")
        values = {key: cb.isChecked() for key, cb in self._checks.items()}
        values.update({
            "teracopy_path": self.tc_path.text().strip(),
            "new_tab_path": self.new_tab.text().strip(),
            "date_format": self.date_fmt.currentData(),
            "theme": self.theme.currentData(),
            "palette": (f"minimal-{self.accent.currentData()}" if self.palette.currentData() == "minimal"
                        else self.palette.currentData()),
            "spacing": self.spacing.currentData(),
            "text_size": int(self.text_size.currentData() or 100),
            "toolbar_style": self.toolbar_style.currentData(),
            "win_e_opens": self.win_e_opens.currentData(),
            "backdrop": self.backdrop.currentData(),
            "backdrop_tint": self.backdrop_tint.currentData(),
            "shortcut_scheme": self.shortcut_scheme.currentData(),
            "view_mode": self.view_mode.currentData(),
        })
        self.config.update(values)
        self.accept()
