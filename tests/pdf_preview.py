# Run from the repo root:  .venv\Scripts\python.exe -u tests\pdf_preview.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. Windows are drawn, never shown.
"""PDFs really show (a page is drawn, not just "no error"):
- in the preview pane when selected, with the right page count;
- in Quick Look when Space is pressed;
- and the file can still be deleted while it's on show (it's read into memory)."""
import os, sys, time, shutil
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_pdf")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
SB = os.path.normpath(os.path.join(out, "pdf preview")); shutil.rmtree(SB, ignore_errors=True); os.makedirs(SB)
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication, QMessageBox
from PySide6.QtGui import QPdfWriter, QPainter, QPageSize, QColor
from PySide6.QtCore import Qt
qa = QApplication(sys.argv)
pdf = os.path.join(SB, "three pages.pdf")
pw = QPdfWriter(pdf); pw.setPageSize(QPageSize(QPageSize.PageSizeId.A4))
p = QPainter(pw)
for i in range(3):
    if i:
        pw.newPage()
    p.fillRect(0, 0, 3000, 1500, QColor("#4f9e68")); p.drawText(300, 1000, f"page {i + 1}")
p.end()
from burrow import theme, app as A, integration
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None
QMessageBox.warning = staticmethod(lambda *a, **k: QMessageBox.StandardButton.Yes)


def pump(s):
    end = time.time() + s
    while time.time() < end:
        qa.processEvents(); time.sleep(0.005)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "view_mode": "list", "backdrop": "none",
                            "space_quicklook": True, "preview_images": True, "confirm_delete_permanent": False})
theme.apply(qa, "dark", "burrow")
w = A.MainWindow(cfg, [SB]); w.setAttribute(Qt.WidgetAttribute.WA_DontShowOnScreen, True)
w.resize(1300, 800); w.show(); pump(2)
if not w.insp_dock.isVisible():
    w.act_inspector.trigger(); pump(0.4)
v = w.view(); v.navigate(SB); pump(1); v.select_paths([pdf]); pump(1.5)
z = w.inspector._zoom
check("preview pane: shows the PDF", z is not None and z.kind == "pdf" and not z.item.pixmap().isNull(),
      f"(kind {z and z.kind})")
check("preview pane: 3 pages", z is not None and z._pdf is not None and z._pdf.pageCount() == 3)
from burrow.quicklook import QuickLook
ql = w._quicklook = QuickLook(w)                 # made first, so it's never put on the screen
ql.setAttribute(Qt.WidgetAttribute.WA_DontShowOnScreen, True)
ql.activateWindow = lambda: None                 # and never takes the focus from you
w._space_pressed(); pump(1.5)
check("Space: Quick Look shows the PDF", ql.isVisible() and ql.stack.currentWidget() is ql.zoom
      and ql.zoom.kind == "pdf" and not ql.zoom.item.pixmap().isNull(), f"(kind {ql.zoom.kind})")
w._space_pressed(); pump(0.5)
check("Space again closes Quick Look", not ql.isVisible())
v.select_paths([pdf]); pump(0.8)
w.act_delete_perm.trigger()
end = time.time() + 10
while os.path.exists(pdf) and time.time() < end:
    pump(0.2)
check("the PDF on show can be deleted", not os.path.exists(pdf))
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
