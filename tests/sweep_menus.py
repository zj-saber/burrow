# Run from the repo root:  .venv\Scripts\python.exe -u tests\sweep_menus.py [mode]
# Uses its own settings folder and sandbox under %TEMP%urrow-tests; never the real settings
# or registry (registry writes are blocked and counted).
"""Bug sweep: drive every action, menu entry, view and setting in a sandbox folder.

Own APPDATA (mode "default" = fresh settings, "user" = a copy of the real settings).
Registry writes, Quick Access, Explorer, terminals, Open/Open with/Properties are intercepted
and recorded instead of run. Every exception and every failed check is reported."""
import os, sys, time, shutil, traceback, zipfile, wave, struct, math
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
mode = sys.argv[1] if len(sys.argv) > 1 else "default"
sys.stdout.reconfigure(encoding="utf-8"); sys.stderr.reconfigure(encoding="utf-8")
real = os.environ["APPDATA"]
os.environ["APPDATA"] = os.path.join(out, f"appdata_sweep_{mode}")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
os.makedirs(os.path.join(os.environ["APPDATA"], "Burrow"))
if mode == "user":
    shutil.copy(os.path.join(real, "Burrow", "settings.json"), os.path.join(os.environ["APPDATA"], "Burrow", "settings.json"))

# ----- never touch the real system -------------------------------------------------------------
import winreg
REG = []
for name in ("SetValueEx", "SetValue", "DeleteValue", "DeleteKey", "DeleteKeyEx"):
    setattr(winreg, name, (lambda n: lambda *a, **k: REG.append((n, a[1:3] if len(a) > 1 else a)))(name))
_create = winreg.CreateKeyEx
def _ck(*a, **k):
    REG.append(("CreateKey", a[1:2]))
    raise OSError("sweep: registry writes blocked")
winreg.CreateKeyEx = _ck
winreg.CreateKey = _ck

SB = os.path.normpath(os.path.join(out, f"sweep_sandbox_{mode}"))
import subprocess
# folder colors leave read-only/system attributes behind: clear them, then reset the sandbox
subprocess.run(["attrib", "-r", "-s", "-h", os.path.join(SB, "*"), "/s", "/d"], capture_output=True)
shutil.rmtree(SB, ignore_errors=True)
for d in ("docs", "pics", "media", "empty", "dest", "nested/a/b"):
    os.makedirs(os.path.join(SB, d))
open(os.path.join(SB, "docs", "readme.txt"), "w").write("hello\nworld\n")
open(os.path.join(SB, "docs", "notes.md"), "w").write("# Notes\n- one\n- two\n")
open(os.path.join(SB, "docs", "data.json"), "w").write('{"a": 1, "b": [1, 2]}\n')
open(os.path.join(SB, "name with spaces.txt"), "w").write("spaces\n")
open(os.path.join(SB, "to_delete.txt"), "w").write("x\n")
open(os.path.join(SB, "to_recycle_burrow_sweep.txt"), "w").write("x\n")
with zipfile.ZipFile(os.path.join(SB, "archive.zip"), "w") as z:
    z.writestr("inner/one.txt", "1\n"); z.writestr("two.txt", "2\n")
with wave.open(os.path.join(SB, "media", "tone.wav"), "wb") as wv:
    wv.setnchannels(1); wv.setsampwidth(2); wv.setframerate(8000)
    wv.writeframes(b"".join(struct.pack("<h", int(8000 * math.sin(i / 8))) for i in range(8000)))

sys.path.insert(0, root)
from PySide6.QtWidgets import (QApplication, QMessageBox, QInputDialog, QFileDialog, QDialog, QMenu,
                               QAbstractItemView)
from PySide6.QtGui import QImage, QColor, QPainter, QPdfWriter, QPageSize
from PySide6.QtCore import Qt, QModelIndex
qa = QApplication(sys.argv)
img = QImage(640, 480, QImage.Format.Format_RGB32); img.fill(QColor("#4f9e68"))
img.save(os.path.join(SB, "pics", "green.png")); img.save(os.path.join(SB, "pics", "photo.jpg"), quality=85)
pw = QPdfWriter(os.path.join(SB, "docs", "doc.pdf")); pw.setPageSize(QPageSize(QPageSize.PageSizeId.A4))
p = QPainter(pw); p.drawText(200, 200, "Burrow sweep PDF"); p.end()

ERRORS, CALLS, MSGS = [], [], []
def _hook(t, v, tb):
    s = "".join(traceback.format_exception(t, v, tb))
    ERRORS.append(s)
    sys.__stderr__.write("UNCAUGHT: " + s.strip().splitlines()[-1] + chr(10))
sys.excepthook = _hook

from burrow import theme, app as A, integration, fileops, places, dialogs
from burrow.config import Config
for n in ("sync_quick_access", "pin_to_quick_access", "unpin_from_quick_access", "_run_ps"):
    setattr(integration, n, (lambda n: lambda *a, **k: CALLS.append((n, a)))(n))
for n in ("open_path", "open_with_dialog", "show_properties", "open_terminal", "show_in_explorer"):
    setattr(fileops, n, (lambda n: lambda *a, **k: CALLS.append((n, a)))(n))
os.startfile = lambda *a, **k: CALLS.append(("startfile", a))
from burrow import extract as _extract
_real_start = _extract._start
def _start_guard(args, *a, **k):      # 7-Zip/NanaZip "-ad" opens their Add dialog: record it instead
    if "-ad" in args:
        CALLS.append(("archiver_dialog", args)); return None
    return _real_start(args, *a, **k)
_extract._start = _start_guard
Y = QMessageBox.StandardButton.Yes
for n in ("question", "warning", "information", "critical"):
    setattr(QMessageBox, n, staticmethod((lambda n: lambda *a, **k: (MSGS.append((n, str(a[2] if len(a) > 2 else a)[:120])), Y)[1])(n)))
QMessageBox.exec = lambda self: (MSGS.append(("box", self.text()[:120])), Y)[1]
QInputDialog.getText = staticmethod(lambda *a, **k: ("sweep input", True))
QInputDialog.getItem = staticmethod(lambda *a, **k: ((a[3][0] if len(a) > 3 and a[3] else ""), True))
QFileDialog.getExistingDirectory = staticmethod(lambda *a, **k: os.path.join(SB, "dest"))
QFileDialog.getOpenFileName = staticmethod(lambda *a, **k: ("", ""))
QFileDialog.getSaveFileName = staticmethod(lambda *a, **k: ("", ""))
DIALOGS = []
def _dexec(self):
    DIALOGS.append(type(self).__name__); self.show(); pump(0.4); self.reject(); return 0
QDialog.exec = _dexec
MENUS = []
QMenu.exec = lambda self, *a, **k: (MENUS.append(self), None)[1]
QMenu.popup = lambda self, *a, **k: MENUS.append(self)


class _SweepMenu(QMenu):                 # PySide ignores a patched QMenu.exec; a subclass works
    def exec(self, *a, **k):
        MENUS.append(self)

    def popup(self, *a, **k):
        MENUS.append(self)


import burrow.sidebar, burrow.folderview, burrow.toolbar
for _m in (A, burrow.sidebar, burrow.folderview, burrow.toolbar):
    if hasattr(_m, "QMenu"):
        _m.QMenu = _SweepMenu



def pump(s):
    end = time.time() + s
    while time.time() < end:
        qa.processEvents(); time.sleep(0.004)


RESULTS = []
import faulthandler
STUCK = open(os.path.join(out, f"sweep_stuck_{mode}.txt"), "w", encoding="utf-8")
faulthandler.enable(file=STUCK)
SKIP_TO = os.environ.get("SWEEP_FROM", "")


def step(name, fn, check=None, wait=0.6):
    n_err = len(ERRORS)
    STUCK.write(f"== {name}" + chr(10)); STUCK.flush()
    try:
        fn()
        pump(wait)
        ok = check() if check else True
        msg = "" if ok else "check failed"
    except Exception:                                   # noqa: BLE001
        ok, msg = False, traceback.format_exc().strip().splitlines()[-1]
        ERRORS.append(traceback.format_exc())
    new = ERRORS[n_err:]
    if new:
        ok = False
        msg = (msg + " | " if msg else "") + new[-1].strip().splitlines()[-1]
    RESULTS.append((name, ok, msg))
    print(("PASS " if ok else "FAIL ") + name + (f"  -> {msg}" if msg else ""), flush=True)
    return ok


cfg = Config()
cfg.update({"single_instance": False, "check_updates": False, "use_teracopy": False, "confirm_delete": True})
theme.ROOMY = cfg.get("spacing") == "roomy"
theme.apply(qa, cfg.get("theme"), cfg.get("palette"))
w = A.MainWindow(cfg, [SB]); w.resize(1400, 850); w.show(); pump(3)
v = lambda: w.view()                                                       # noqa: E731
J = lambda *p: os.path.join(SB, *p)                                       # noqa: E731


def go(path, view_mode="list"):
    w.set_view_mode(view_mode); pump(0.3)
    v().navigate(path); pump(1.2)


def sel(*paths):
    v().select_paths([os.path.normpath(p) for p in paths]); pump(0.3)


def names(path):
    return set(os.listdir(path))


def last_call(n):
    return [c for c in CALLS if c[0] == n]



def menu_actions(m):
    acts = []
    for a in m.actions():
        if a.menu():
            a.menu().aboutToShow.emit()
            acts += [(a.text() + " ▸ " + s.text(), s) for s in a.menu().actions() if not s.isSeparator() and s.text() and not s.menu()]
        elif not a.isSeparator() and a.text():
            acts.append((a.text(), a))
    return acts


go(SB)
import burrow.sidebar as SBM
SKIP2 = ("Eject", "Disconnect", "Map network drive", "Open in new window", "Exit")


def run_menu(label, build, menu_getter=None):
    MENUS.clear()
    step(f"menu builds: {label}", build, lambda: bool(MENUS) or menu_getter is not None)
    m = menu_getter() if menu_getter else (MENUS[-1] if MENUS else None)
    if m is None:
        return
    m.aboutToShow.emit(); pump(0.2)
    for text, act in menu_actions(m):
        if any(text.startswith(s) for s in SKIP2) or not act.isEnabled():
            continue
        go(SB)
        step(f"  {label} ▸ {text.replace('&', '')}", act.trigger, wait=0.6)
        w.setFocus(); pump(0.2)


# sidebar: one item of each kind, plus a section heading
cfg.add_bookmark(J("docs")); pump(0.6)
sb = w.sidebar
kinds = {}
def walk(it):
    k = it.data(0, SBM.KIND_ROLE)
    if k and k not in kinds and (it.data(0, SBM.PATH_ROLE) or k == "section"):
        kinds[k] = it
    for i in range(it.childCount()):
        walk(it.child(i))
for i in range(sb.topLevelItemCount()):
    walk(sb.topLevelItem(i))
print("sidebar kinds:", sorted(kinds), flush=True)
def fresh(kind):                       # the sidebar rebuilds after most actions: look it up again
    kinds.clear()
    for i in range(sb.topLevelItemCount()):
        walk(sb.topLevelItem(i))
    return kinds[kind]


for k in sorted(list(kinds)):
    def build(k=k):
        it = fresh(k)
        sb.scrollToItem(it); pump(0.2)
        sb._menu(sb.visualItemRect(it).center())
    run_menu(f"sidebar {k}", build)

# tab menu
def tab_build():
    bar = w.panes[0].tabs.bar
    w._tab_menu(w.panes[0], bar.tabRect(0).center())
run_menu("tab", tab_build)

# column header menu
go(SB, "list")
run_menu("column header", lambda: v()._header_menu(v().tree.header().rect().center()))

# toolbar dropdowns
cb = w.command_bar
for label, getter in (("toolbar New", lambda: cb.new_btn.menu()), ("toolbar Sort", lambda: cb.sort_menu),
                      ("toolbar View", lambda: cb.view_menu), ("toolbar Save view", lambda: cb.save_menu)):
    run_menu(label, lambda: None, getter)
# every toolbar button with an action
for name in ("cut_btn", "copy_btn", "paste_btn", "rename_btn", "extract_btn", "compare_btn", "dupes_btn",
             "bulk_btn", "folder_btn"):
    go(SB); sel(J("name with spaces.txt"))
    step(f"toolbar button {name}", getattr(cb, name).click, wait=0.6)
    w.setFocus(); pump(0.2)
# the main ☰ menu: every entry that isn't covered above and is safe
SKIP3 = SKIP2 + ("Delete", "Settings", "Open folders in Burrow", "Open Burrow with Win+E", "Check for updates",
                 "Full screen", "Close tab", "Exit")
seen = set(r[0].split("▸")[-1].strip() for r in RESULTS)
for top in w.main_menu.actions():
    if not top.menu():
        continue
    top.menu().aboutToShow.emit(); pump(0.2)
    for text, act in menu_actions(top.menu()):
        t2 = text.replace("&", "")
        if any(t2.split(" ▸ ")[-1].startswith(s) for s in SKIP3) or not act.isEnabled():
            continue
        go(SB); sel(J("name with spaces.txt"))
        step(f"☰ {top.text().replace('&', '')} ▸ {t2}", act.trigger, wait=0.5)
        w.setFocus(); pump(0.2)
        while w.tabs.count() > 1:
            w.close_tab(w.tabs.count() - 1); pump(0.1)
        if len(w.panes) > 1:
            w.unsplit(); pump(0.2)
# ===== report ======================================================================================
fails = [r for r in RESULTS if not r[1]]
print(f"\n{len(RESULTS) - len(fails)} passed, {len(fails)} failed")
print("registry writes blocked:", len(REG), sorted({r[0] for r in REG}))
uniq = []
for e in ERRORS:
    key = e.strip().splitlines()[-1]
    if key not in [u.strip().splitlines()[-1] for u in uniq]:
        uniq.append(e)
with open(os.path.join(out, f"sweep_errors_{mode}.txt"), "w", encoding="utf-8") as f:
    for e in uniq:
        f.write(e + "\n" + "-" * 70 + "\n")
print("distinct tracebacks:", len(uniq))
crash = os.path.join(os.environ["APPDATA"], "Burrow", "crash.log")
print("crash.log:", os.path.getsize(crash) if os.path.exists(crash) else "none")
os._exit(0)
