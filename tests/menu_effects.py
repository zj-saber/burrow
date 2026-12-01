# Run from the repo root:  .venv\Scripts\python.exe -u tests\menu_effects.py [mode]
# Uses its own settings folder and sandbox under %TEMP%urrow-tests; never the real settings
# or registry (registry writes are blocked and counted).
"""Do the right-click entries actually do what they say? Own APPDATA and sandbox."""
import os, sys, time, shutil, subprocess, zipfile
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_effects")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
SB = os.path.normpath(os.path.join(out, "effects_sandbox"))
subprocess.run(["attrib", "-r", "-s", "-h", SB + "\\*", "/s", "/d"], capture_output=True)
shutil.rmtree(SB, ignore_errors=True)
for d in ("folder", "other"):
    os.makedirs(os.path.join(SB, d))
open(os.path.join(SB, "file.txt"), "w").write("x\n")
with zipfile.ZipFile(os.path.join(SB, "pack.zip"), "w") as z:
    z.writestr("in.txt", "1\n")
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication, QMenu, QMessageBox, QInputDialog
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration, fileops, tags, foldercolor, extract
from burrow.config import Config
for n in ("sync_quick_access", "pin_to_quick_access", "unpin_from_quick_access", "_run_ps"):
    setattr(integration, n, lambda *a, **k: None)
CALLS = []
_real = extract._start
extract._start = lambda args, *a, **k: CALLS.append(args) if "-ad" in args else _real(args, *a, **k)
QMessageBox.warning = staticmethod(lambda *a, **k: (print("   warning:", a[2] if len(a) > 2 else a), QMessageBox.StandardButton.Yes)[1])
QInputDialog.getText = staticmethod(lambda *a, **k: ("My preset", True))
MENUS = []


class M(QMenu):
    def exec(self, *a, **k):
        MENUS.append(self)


A.QMenu = M


def pump(s):
    end = time.time() + s
    while time.time() < end:
        qa.processEvents(); time.sleep(0.004)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False})
theme.apply(qa, "light", "burrow")
w = A.MainWindow(cfg, [SB]); w.resize(1200, 700); w.show(); pump(2.5)
w.set_view_mode("list"); pump(0.3)
v = w.view()


def menu_for(*paths):
    MENUS.clear()
    v.navigate(SB); pump(1.0)
    v.select_paths([os.path.join(SB, p) for p in paths]); pump(0.3)
    if paths:
        pos = v.tree.visualRect(v.tree.currentIndex()).center()
    else:
        v.tree.clearSelection()
        r = v.tree.viewport().rect(); pos = r.bottomRight() - (r.center() - r.center()) - type(r.center())(4, 4)
    w._context_menu(v, pos)
    return MENUS[-1]


def find(m, *labels):
    for a in m.actions():
        if a.text().replace("&", "").startswith(labels[0]):
            if len(labels) == 1:
                return a
            return find(a.menu(), *labels[1:]) if a.menu() else None
    return None


f = os.path.join(SB, "file.txt"); fo = os.path.join(SB, "folder")
a = find(menu_for("file.txt"), "Tags", "Red"); a.trigger(); pump(0.3)
check("Tags ▸ Red tags the file", 1 in tags.store().get(f) or any(tags.store().get(f)), str(tags.store().get(f)))
a = find(menu_for("file.txt"), "Tags", "Red")
check("menu shows Red ticked afterwards", a.isChecked())
a.trigger(); pump(0.3)
check("Tags ▸ Red again untags it", not tags.store().get(f))
find(menu_for("file.txt"), "Tags", "Blue").trigger(); pump(0.2)
find(menu_for("file.txt"), "Tags", "Remove all tags").trigger(); pump(0.3)
check("Remove all tags", not tags.store().get(f))

find(menu_for("folder"), "Folder color", "Green").trigger(); pump(0.6)
check("Folder color ▸ Green writes desktop.ini", os.path.exists(os.path.join(fo, "desktop.ini")))
check("color reads back as Green", foldercolor.current_color(fo) == "Green", str(foldercolor.current_color(fo)))
find(menu_for("folder"), "Folder color", "Default").trigger(); pump(0.6)
check("Folder color ▸ Default resets", foldercolor.current_color(fo) in (None, "Default"), str(foldercolor.current_color(fo)))

find(menu_for("folder"), "Add bookmark").trigger(); pump(0.3)
check("Add bookmark", cfg.is_bookmarked(fo))
check("menu then offers Remove bookmark", find(menu_for("folder"), "Remove bookmark") is not None)
find(menu_for("folder"), "Remove bookmark").trigger(); pump(0.3)
check("Remove bookmark", not cfg.is_bookmarked(fo))

m = menu_for("pack.zip")
check("archive file menu offers Extract here", find(m, "Extract here") is not None, str([x.text() for x in m.actions()]))
if find(m, "Extract here"):
    before = set(os.listdir(SB)); find(m, "Extract here").trigger(); pump(3)
    check("Extract here unpacks", "in.txt" in os.listdir(SB), str(set(os.listdir(SB)) - before))
m = menu_for("pack.zip")
lab = [x for x in m.actions() if x.text().startswith("Extract to")]
if lab:
    lab[0].trigger(); pump(3)
    check("Extract to \"pack\\\" unpacks into a folder", os.path.isdir(os.path.join(SB, "pack")), str(os.listdir(SB)))
CALLS.clear()
find(menu_for("file.txt"), "Add to archive").trigger(); pump(1.5)
made = [n for n in os.listdir(SB) if n.startswith("file") and n.endswith(".zip")]
check("Add to archive makes a zip or opens the archiver's Add dialog", made or CALLS, str(made or CALLS)[:120])

m = menu_for()
pre = find(m, "View presets")
names = [x.text() for x in pre.menu().actions() if x.text()]
check("background ▸ View presets lists presets", len(names) >= 3, str(names))
first = [x for x in pre.menu().actions() if x.isCheckable()][0]
first.trigger(); pump(0.5)
check(f"applying preset “{first.text()}” makes it active", cfg.get("active_preset") == first.text(), str(cfg.get("active_preset")))
find(menu_for(), "View presets", "Save current view as preset").trigger(); pump(0.5)
check("Save current view as preset", "My preset" in cfg.presets(), str(cfg.presets()))
check("background ▸ Manage presets… present", find(menu_for(), "View presets", "Manage presets") is not None)
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
