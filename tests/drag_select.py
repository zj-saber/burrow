# Run from the repo root:  .venv\Scripts\python.exe -u tests\drag_select.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. The window is drawn but never put
# on the screen. Saves a picture of the box mid-drag as drag_select.png there.
"""Drag to select, like Windows:
- list: dragging from beside the names (or empty space) draws a box and selects the rows it
  crosses; Ctrl+drag adds to the selection; dragging back shrinks it; release keeps it;
- dragging from a name still selects / drags that file, no box;
- thumbnails: dragging from empty space draws the same box and selects the pictures it covers."""
import os, sys, time, shutil
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_dragsel")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
SB = os.path.normpath(os.path.join(out, "drag select")); shutil.rmtree(SB, ignore_errors=True); os.makedirs(SB)
for i in range(30):
    open(os.path.join(SB, f"file {i:02d}.txt"), "w").write("x" * i)
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication
from PySide6.QtGui import QMouseEvent
from PySide6.QtCore import Qt, QPoint, QPointF, QEvent
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None


def pump(s):
    end = time.time() + s
    while time.time() < end:
        qa.processEvents(); time.sleep(0.005)


def send(w, kind, pos, buttons=Qt.MouseButton.LeftButton, mods=Qt.KeyboardModifier.NoModifier):
    t = {"press": QEvent.Type.MouseButtonPress, "move": QEvent.Type.MouseMove, "release": QEvent.Type.MouseButtonRelease}[kind]
    btn = Qt.MouseButton.NoButton if kind == "move" else Qt.MouseButton.LeftButton
    held = Qt.MouseButton.NoButton if kind == "release" else buttons
    p = QPointF(pos)
    ev = QMouseEvent(t, p, w.mapToGlobal(p), btn, held, mods)
    QApplication.sendEvent(w, ev)
    pump(0.02)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "view_mode": "list", "backdrop": "none"})
theme.apply(qa, "dark", "burrow")
w = A.MainWindow(cfg, [SB])
w.setAttribute(Qt.WidgetAttribute.WA_DontShowOnScreen, True)
w.resize(1300, 800); w.show(); pump(2)
v = w.view(); t = v.tree; vp = t.viewport()
v.navigate(SB); pump(1.2)
sel = lambda: sorted({i.row() for i in t.selectionModel().selectedRows()})          # noqa: E731
col_x = t.header().sectionViewportPosition(2) + 20          # a column beside the names
row_y = lambda r: t.visualRect(v.proxy.index(r, 0)).center().y()                    # noqa: E731

# list: box from beside row 2 down to row 6
send(vp, "press", QPoint(col_x, row_y(2)))
for r in (3, 4, 5, 6):
    send(vp, "move", QPoint(col_x + 40, row_y(r)))
check("list: the box is drawn while dragging", t._mq_rect is not None and t._mq_rect.height() > 20, str(t._mq_rect))
w.grab().save(os.path.join(out, "drag_select.png"))
check("list: rows 2–6 selected", sel() == [2, 3, 4, 5, 6], str(sel()))
send(vp, "move", QPoint(col_x + 40, row_y(4)))
check("list: dragging back shrinks it", sel() == [2, 3, 4], str(sel()))
send(vp, "release", QPoint(col_x + 40, row_y(4)))
check("list: release keeps the selection and removes the box", sel() == [2, 3, 4] and t._mq_rect is None, str(sel()))

# Ctrl+drag adds rows 10–12
send(vp, "press", QPoint(col_x, row_y(10)), mods=Qt.KeyboardModifier.ControlModifier)
send(vp, "move", QPoint(col_x + 30, row_y(11)), mods=Qt.KeyboardModifier.ControlModifier)
send(vp, "move", QPoint(col_x + 30, row_y(12)), mods=Qt.KeyboardModifier.ControlModifier)
send(vp, "release", QPoint(col_x + 30, row_y(12)), mods=Qt.KeyboardModifier.ControlModifier)
check("list: Ctrl+drag adds to the selection", sel() == [2, 3, 4, 10, 11, 12], str(sel()))

# empty space below the rows: drag upward
below = QPoint(col_x, min(vp.height() - 5, t.visualRect(v.proxy.index(v.proxy.rowCount() - 1, 0)).bottom() + 30))
if below.y() > t.visualRect(v.proxy.index(v.proxy.rowCount() - 1, 0)).bottom():
    send(vp, "press", below)
    send(vp, "move", QPoint(col_x + 10, row_y(v.proxy.rowCount() - 3)))
    send(vp, "release", QPoint(col_x + 10, row_y(v.proxy.rowCount() - 3)))
    n = v.proxy.rowCount()
    check("list: from empty space below, upward", sel() == [n - 3, n - 2, n - 1], str(sel()))

# a click on a name selects just that file (no box)
name_x = t.visualRect(v.proxy.index(7, 0)).left() + 60
send(vp, "press", QPoint(name_x, row_y(7)))
send(vp, "release", QPoint(name_x, row_y(7)))
check("list: a click on a name selects that file", sel() == [7] and t._mq_rect is None, str(sel()))

# thumbnails: box from empty space across pictures
w.set_view_mode("thumbs"); pump(1.0)
tv = v.thumbs
tvp = tv.viewport()
tv.selectionModel().clearSelection(); pump(0.2)
last = tv.visualRect(v.proxy.index(v.proxy.rowCount() - 1, 0))
start = QPoint(tvp.width() - 6, last.bottom() + 20) if last.bottom() + 20 < tvp.height() else QPoint(tvp.width() - 6, 4)
first = tv.visualRect(v.proxy.index(0, 0))
send(tvp, "press", start)
check("thumbnails: started in empty space", not tv.indexAt(start).isValid())
for f in (0.6, 0.3, 0.0):
    send(tvp, "move", QPoint(int(first.center().x() + (start.x() - first.center().x()) * f),
                              int(first.center().y() + (start.y() - first.center().y()) * f)))
check("thumbnails: the box is drawn", tv._mq_rect is not None, str(tv._mq_rect))
n_sel = len(tv.selectionModel().selectedRows())
send(tvp, "release", first.center())
check("thumbnails: pictures under the box are selected", n_sel >= 2, f"({n_sel} selected)")
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
