# Run from the repo root:  .venv\Scripts\python.exe -u tests\sweep_actions.py [mode]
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

SB = os.path.normpath(os.path.join(out, "sweep_sandbox"))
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


# ===== navigation and tabs ======================================================================
go(SB)
step("navigate sandbox", lambda: None, lambda: os.path.normcase(v().path) == os.path.normcase(SB))
step("into docs (navigate)", lambda: v().navigate(J("docs")), lambda: v().path.endswith("docs"))
step("back", w.act_back.trigger, lambda: os.path.normcase(v().path) == os.path.normcase(SB))
step("forward", w.act_forward.trigger, lambda: v().path.endswith("docs"))
step("up", w.act_up.trigger, lambda: os.path.normcase(v().path) == os.path.normcase(SB))
step("home", w.act_home.trigger, lambda: os.path.normcase(v().path) == os.path.normcase(os.path.expanduser("~")))
step("this pc", w.act_this_pc.trigger, wait=1.0)
step("address bar: type a folder", lambda: (w.address.setText(J("pics")), w._address_entered()),
     lambda: v().path.endswith("pics"))
step("address bar: type a file selects it", lambda: (w.address.setText(J("docs", "readme.txt")), w._address_entered()),
     lambda: any(e.name == "readme.txt" for e in v().selected_entries()))
step("address bar: bad path warns", lambda: (w.address.setText(J("nope_xyz")), w._address_entered()),
     lambda: MSGS and "Can't find" in MSGS[-1][1])
go(SB)
n_tabs = lambda: w.tabs.count()                                            # noqa: E731
t0 = n_tabs()
step("new tab", w.act_new_tab.trigger, lambda: n_tabs() == t0 + 1)
step("next tab", w.act_next_tab.trigger)
step("previous tab", w.act_prev_tab.trigger)
step("close tab", w.act_close_tab.trigger, lambda: n_tabs() == t0)
step("reopen closed tab", w.act_reopen_tab.trigger, lambda: n_tabs() == t0 + 1)
w.act_close_tab.trigger(); pump(0.3)
step("split side by side", w.act_split_h.trigger, lambda: len(w.panes) == 2)
step("next pane", w.act_other_pane.trigger)
step("rotate split", w.act_rotate_split.trigger)
step("move tab to next pane", w.act_move_pane.trigger)
step("single pane", w.act_unsplit.trigger, lambda: len(w.panes) == 1)
step("split stacked", w.act_split_v.trigger, lambda: len(w.panes) == 2)
w.act_unsplit.trigger(); pump(0.4)
go(SB)
step("refresh", w.act_refresh.trigger)
step("show hidden on", w.act_hidden.trigger, lambda: cfg.get("show_hidden"))
step("show hidden off", w.act_hidden.trigger, lambda: not cfg.get("show_hidden"))
step("folders first toggle", lambda: (w.act_folders_first.trigger(), w.act_folders_first.trigger()))
step("full screen on/off", lambda: (w.act_fullscreen.trigger(), pump(0.4), w.act_fullscreen.trigger()))
step("edit address (Ctrl+L)", w.act_address.trigger)
step("filter (Ctrl+F)", w.act_filter.trigger)
step("go to sidebar", w.act_focus_sidebar.trigger)
step("next area / previous area", lambda: (w.act_cycle_focus.trigger(), w.act_cycle_focus_back.trigger()))
step("toggle sidebar twice", lambda: (w.act_sidebar.trigger(), pump(0.2), w.act_sidebar.trigger()))
step("toggle inspector twice", lambda: (w.act_inspector.trigger(), pump(0.2), w.act_inspector.trigger()))
step("toolbar off/on", lambda: (w.act_command_bar.trigger(), w.act_command_bar.trigger()))
step("menu bar on/off", lambda: (w.act_menubar.trigger(), w.act_menubar.trigger()))
step("bookmark this folder", w.act_bookmark.trigger, lambda: cfg.is_bookmarked(SB))
step("remove bookmark", w.act_bookmark.trigger, lambda: not cfg.is_bookmarked(SB))

# ===== file operations ===========================================================================
go(SB)
before = names(SB)
step("new folder", w.act_new_folder.trigger, lambda: len(names(SB)) == len(before) + 1, wait=1.0)
v().tree.closePersistentEditor(v().tree.currentIndex()); w.setFocus(); pump(0.3)
before = names(SB)
step("new text file", w.act_new_file.trigger, lambda: len(names(SB)) == len(before) + 1, wait=1.0)
w.setFocus(); pump(0.3)
go(J("docs"))
sel(J("docs", "readme.txt"))
step("copy path", w.act_copy_path.trigger,
     lambda: os.path.normcase(qa.clipboard().text().strip().strip('"')) == os.path.normcase(J("docs", "readme.txt")))
before = names(J("docs"))
step("copy + paste in same folder makes a copy", lambda: (w.act_copy.trigger(), w.act_paste.trigger()),
     lambda: len(names(J("docs"))) == len(before) + 1, wait=2.0)
sel(J("docs", "notes.md"))
w.act_copy.trigger(); go(J("dest"))
step("paste into another folder (built-in copier)", w.act_paste_builtin.trigger,
     lambda: "notes.md" in names(J("dest")), wait=2.0)
go(J("docs")); sel(J("docs", "data.json")); w.act_cut.trigger(); go(J("empty"))
step("cut + paste moves", w.act_paste.trigger,
     lambda: "data.json" in names(J("empty")) and "data.json" not in names(J("docs")), wait=2.0)
go(J("docs")); sel(J("docs", "readme.txt"))
step("copy to folder…", w.act_copy_to.trigger, lambda: "readme.txt" in names(J("dest")), wait=2.0)
open(J("docs", "move_me.txt"), "w").write("m" + chr(10))
go(J("docs")); sel(J("docs", "move_me.txt"))
step("move to folder…", w.act_move_to.trigger,
     lambda: "move_me.txt" not in names(J("docs")) and "move_me.txt" in names(J("dest")), wait=2.0)
go(SB); sel(J("name with spaces.txt"))
step("rename starts editing (F2)", w.act_rename.trigger,
     lambda: v().tree.state() == QAbstractItemView.State.EditingState or bool(DIALOGS), wait=0.6)
w.setFocus(); pump(0.3)
idx = v().model.index_of(J("name with spaces.txt")) if hasattr(v().model, "index_of") else None
go(SB); sel(J("to_delete.txt"))
step("delete permanently (Shift+Del)", w.act_delete_perm.trigger, lambda: not os.path.exists(J("to_delete.txt")), wait=1.5)
go(SB); sel(J("to_recycle_burrow_sweep.txt"))
step("delete to Recycle Bin", w.act_delete.trigger, lambda: not os.path.exists(J("to_recycle_burrow_sweep.txt")), wait=2.0)
go(SB); sel(J("archive.zip"))
before = names(SB)
step("extract archive", w.act_extract.trigger, lambda: len(names(SB)) > len(before), wait=3.0)
go(SB); sel(J("docs"))
step("open folder (Enter)", w.act_open.trigger, lambda: v().path.endswith("docs"))
go(SB); sel(J("docs"))
t0 = n_tabs()
step("open folder in new tab", w.act_open_tab.trigger, lambda: n_tabs() == t0 + 1)
w.act_close_tab.trigger(); pump(0.2)
go(J("docs")); sel(J("docs", "notes.md"))
step("open file", w.act_open.trigger, lambda: bool(last_call("open_path") or last_call("startfile")))
step("open with…", w.act_open_with.trigger, lambda: bool(last_call("open_with_dialog")))
step("properties", w.act_properties.trigger, lambda: bool(last_call("show_properties")))
step("show in Explorer", w.act_explorer.trigger, lambda: bool(last_call("show_in_explorer")))
step("open terminal here", w.act_terminal.trigger, lambda: bool(last_call("open_terminal")))
step("select all", w.act_select_all.trigger, lambda: len(v().selected_entries()) == len(names(J("docs"))))
sel(J("docs", "notes.md"))
step("invert selection", w.act_invert.trigger, lambda: len(v().selected_entries()) == len(names(J("docs"))) - 1)
step("bulk rename dialog", lambda: (sel(J("docs", "notes.md")), w.act_bulk_rename.trigger()))
step("compare & sync dialog", w.act_compare.trigger)
step("find duplicates dialog", w.act_dupes.trigger)
step("folders for loose files", w.act_folderize.trigger)
step("settings dialog opens", w.act_settings.trigger, lambda: "SettingsDialog" in DIALOGS)

# ===== right-click menus ===========================================================================
def menu_actions(m):
    acts = []
    for a in m.actions():
        if a.menu():
            acts += [(a.text() + " ▸ " + s.text(), s) for s in a.menu().actions() if not s.isSeparator() and s.text()]
        elif not a.isSeparator() and a.text():
            acts.append((a.text(), a))
    return acts


SKIP = ("Delete", "Exit", "Eject", "Open in new window")


def try_menu(label, path_sel, pos_on_item=True):
    MENUS.clear()
    go(SB)
    if path_sel:
        sel(*path_sel)
        r = v().tree.visualRect(v().tree.currentIndex())
        pos = r.center()
    else:
        v().tree.clearSelection(); pos = v().tree.viewport().rect().bottomRight() - type(v().tree.viewport().rect().center())(5, 5)
    step(f"menu builds: {label}", lambda: w._context_menu(v(), pos), lambda: bool(MENUS))
    if not MENUS:
        return
    STUCK.write("menu has: " + repr([x[0] for x in menu_actions(MENUS[-1])]) + chr(10)); STUCK.flush()
    for text, act in menu_actions(MENUS[-1]):
        STUCK.write("  trying " + text + chr(10)); STUCK.flush()
        if any(text.startswith(s) for s in SKIP):
            continue
        go(SB)
        if path_sel:
            sel(*path_sel)
        else:
            v().tree.clearSelection()
        step(f"  {label} ▸ {text.replace('&', '')}", act.trigger, wait=0.8)
        w.setFocus(); pump(0.2)


try_menu("file", [J("pics", "green.png")] if False else [J("name with spaces.txt")])
try_menu("folder", [J("pics")])
try_menu("two items", [J("pics"), J("name with spaces.txt")])
try_menu("background", [])

# ===== views and previews ==========================================================================
for vm in ("list", "columns", "thumbs", "river"):
    for folder in (SB, J("pics"), J("docs")):
        step(f"view {vm}: {os.path.basename(folder)}", lambda vm=vm, folder=folder: go(folder, vm), wait=0.8)
go(SB, "columns")
step("columns: select file shows preview", lambda: v().columns.select_path(J("docs", "notes.md")),
     lambda: v().columns.preview.isVisible(), wait=1.2)
step("columns: text preview shows lines", lambda: None, lambda: v().columns.preview.page.isVisible())
step("columns: image preview", lambda: v().columns.select_path(J("pics", "green.png")),
     lambda: v().columns.preview.pic.isVisible(), wait=1.2)
step("columns: audio preview", lambda: v().columns.select_path(J("media", "tone.wav")), wait=1.5)
step("columns: back to a folder", lambda: v().columns.select_path(J("nested", "a")), wait=1.0)
go(SB, "list")
if not w.insp_dock.isVisible():
    w.act_inspector.trigger(); pump(0.5)
for f in (J("docs", "notes.md"), J("docs", "doc.pdf"), J("pics", "green.png"), J("pics", "photo.jpg"),
          J("media", "tone.wav"), J("archive.zip"), J("docs"), J("empty")):
    folder = os.path.dirname(f)
    step(f"inspector: {os.path.basename(f)}", lambda f=f, folder=folder: (go(folder), sel(f)), wait=1.2)
for f in (J("docs", "notes.md"), J("docs", "doc.pdf"), J("pics", "green.png")):
    step(f"quick look: {os.path.basename(f)}",
         lambda f=f: (go(os.path.dirname(f)), sel(f), w.toggle_quicklook(), pump(0.8), w.toggle_quicklook()), wait=0.5)
step("space on audio plays in pane", lambda: (go(J("media")), sel(J("media", "tone.wav")), w._space_pressed()), wait=0.8)

# ===== every Settings switch ======================================================================
d = dialogs.SettingsDialog(cfg, w)
keys = list(d._checks)
for key in keys:
    def flip(key=key):
        dd = dialogs.SettingsDialog(cfg, w)
        cb = dd._checks[key]
        cb.setChecked(not cb.isChecked())
        dd._save()
        pump(0.4)
        dd2 = dialogs.SettingsDialog(cfg, w)
        dd2._checks[key].setChecked(not dd2._checks[key].isChecked())
        dd2._save()
    step(f"setting on/off: {key}", flip, wait=0.3)
for combo in ("theme", "palette", "spacing", "toolbar_style", "backdrop", "backdrop_tint", "view_mode",
              "date_fmt", "shortcut_scheme", "win_e_opens", "accent"):
    def cycle(combo=combo):
        for i in range(getattr(dialogs.SettingsDialog(cfg, w), combo).count()):
            dd = dialogs.SettingsDialog(cfg, w)
            getattr(dd, combo).setCurrentIndex(i)
            dd._save(); pump(0.25)
    if hasattr(d, combo):
        step(f"setting choices: {combo}", cycle, wait=0.3)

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
