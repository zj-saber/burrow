# Run from the repo root:  .venv\Scripts\python.exe -u tests\delete_as_admin.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. Set QT_QPA_PLATFORM=offscreen to
# keep its window off the screen.
"""Delete as administrator, tested without a real administrator prompt:
1. deleting a protected folder shows no Windows dialog and offers "Delete as administrator";
2. the administrator copy (Burrow --delete-elevated <list>) deletes and exits 0, with spaces in
   paths, run exactly as the prompt would start it; on a protected folder it reports 120;
3. declining the prompt (ShellExecuteEx says "cancelled") leaves things as they were.
Own APPDATA and sandbox; permanent deletes only."""
import os, sys, time, shutil, subprocess, getpass, json, tempfile
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_admindel")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
user = getpass.getuser()
SB = os.path.normpath(os.path.join(out, "admin del sb"))
subprocess.run(["icacls", SB, "/remove:d", user, "/T", "/C", "/Q"], capture_output=True)
shutil.rmtree(SB, ignore_errors=True)
locked = os.path.join(SB, "locked folder")
os.makedirs(locked); open(os.path.join(locked, "f.txt"), "w").write("x")
free = os.path.join(SB, "free folder"); os.makedirs(free); open(os.path.join(free, "g.txt"), "w").write("y")
subprocess.run(["icacls", locked, "/deny", f"{user}:(OI)(CI)(DE,DC)"], capture_output=True)
subprocess.run(["icacls", SB, "/deny", f"{user}:(DC)"], capture_output=True)
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication, QMessageBox
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration, fileops
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None
OFFERS = []
QMessageBox.warning = staticmethod(lambda *a, **k: (OFFERS.append(("warning", a[2] if len(a) > 2 else "")), QMessageBox.StandardButton.Yes)[1])
def fake_exec(self):
    OFFERS.append(("box", self.text(), [b.text() for b in self.buttons()]))
    return QMessageBox.StandardButton.Cancel           # "Cancel": no prompt in this test
QMessageBox.exec = fake_exec


def pump(s):
    end = time.perf_counter() + s
    while time.perf_counter() < end:
        qa.processEvents(); time.sleep(0.005)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


try:
    cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "confirm_delete_permanent": False})
    theme.apply(qa, "light", "burrow")
    w = A.MainWindow(cfg, [SB]); w.resize(1200, 700); w.show(); pump(2)
    v = w.view(); v.navigate(SB); pump(1)
    v.select_paths([locked]); pump(0.3)
    w.act_delete_perm.trigger()
    end = time.time() + 15
    while not OFFERS and time.time() < end:
        pump(0.1)
    box = [o for o in OFFERS if o[0] == "box"]
    check("protected folder: Burrow offers Delete as administrator",
          box and "administrator permission" in box[0][1] and "Delete as administrator" in box[0][2], str(OFFERS)[:200])
    check("…naming the folder", box and "locked folder" in box[0][1])
    check("…and nothing was deleted yet", os.path.exists(locked))
    check("progress cleared", not w._tasks)

    # 2. the administrator copy, run the way the prompt runs it (not elevated here)
    exe, args = fileops._self_command()
    def run_child(paths):
        fd, lf = tempfile.mkstemp(suffix=".json")
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump({"paths": paths, "permanent": True}, f)
        cmd = subprocess.list2cmdline([exe] + args + ["--delete-elevated", lf])
        r = subprocess.run(cmd, timeout=60)
        os.remove(lf)
        return r.returncode
    code = run_child([free])
    check("administrator copy deletes (paths with spaces)", code == 0 and not os.path.exists(free), f"(exit {code})")
    code = run_child([locked])
    check("administrator copy reports access denied when it lacks the right", code == 0x78 and os.path.exists(locked), f"(exit {code})")

    # 3. declining the prompt
    real = fileops._shell32.ShellExecuteExW
    class _Shell:
        def __getattr__(self, n): return getattr(real_shell, n)
    real_shell = fileops._shell32
    results = []
    import ctypes
    fileops._shell32 = type("S", (), {"ShellExecuteExW": staticmethod(lambda info: (ctypes.windll.kernel32.SetLastError(1223), 0)[1]),
                                       "SHFileOperationW": real_shell.SHFileOperationW})()
    fileops.delete_as_admin_async([locked], True, results.append)
    end = time.time() + 10
    while not results and time.time() < end:
        pump(0.1)
    fileops._shell32 = real_shell
    check("declined prompt reports 1223 and leaves the folder", results == [1223] and os.path.exists(locked), str(results))
    left = [n for n in os.listdir(tempfile.gettempdir()) if n.startswith("burrow-delete-")]
    check("no leftover job files", not left, str(left))
finally:
    subprocess.run(["icacls", SB, "/remove:d", user, "/T", "/C", "/Q"], capture_output=True)
    shutil.rmtree(SB, ignore_errors=True)
    print("sandbox cleaned:", not os.path.exists(SB))
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
