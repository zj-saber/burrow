# Run from the repo root:  .venv\Scripts\python.exe -u tests\delete_failures.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. Set QT_QPA_PLATFORM=offscreen to
# keep its window off the screen. Nothing outside the sandbox is changed (the system file is
# only looked at).
"""When Windows won't delete something, Burrow says why and offers only what can help:
- a file open in another program: names the program, offers Try again (which then works);
- a folder your account may not delete: offers Delete as administrator;
- a Windows system file: recognised as protected (owned by TrustedInstaller);
- a network share: explained, and no administrator offer (it can't help there)."""
import os, sys, time, shutil, subprocess, getpass
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_delfail")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
user = getpass.getuser()
SB = os.path.normpath(os.path.join(out, "delete failures"))
subprocess.run(["icacls", SB, "/remove:d", user, "/T", "/C", "/Q"], capture_output=True)
shutil.rmtree(SB, ignore_errors=True)
os.makedirs(SB)
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication, QMessageBox
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration, whyfail, places
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None
BOXES = []
CLICK = {"label": None}


def fake_exec(self):
    BOXES.append({"text": self.text(), "info": self.informativeText(), "buttons": [b.text() for b in self.buttons()]})
    for b in self.buttons():
        if CLICK["label"] and b.text() == CLICK["label"]:
            b.click()
            break
    return 0


QMessageBox.exec = fake_exec


def pump(s):
    end = time.perf_counter() + s
    while time.perf_counter() < end:
        qa.processEvents(); time.sleep(0.005)


def wait_box(n, secs=20):
    end = time.time() + secs
    while len(BOXES) < n and time.time() < end:
        pump(0.1)
    return BOXES[n - 1] if len(BOXES) >= n else None


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


holder = None
try:
    cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "confirm_delete_permanent": False})
    theme.apply(qa, "light", "burrow")
    w = A.MainWindow(cfg, [SB]); w.resize(1200, 700); w.show(); pump(2)
    v = w.view()

    # 1. in use
    busy = os.path.join(SB, "busy folder"); os.makedirs(busy)
    f = os.path.join(busy, "open.txt"); open(f, "w").write("x")
    holder = subprocess.Popen([sys.executable, "-c", f"f=open(r'{f}');import time;time.sleep(60)"])
    time.sleep(0.8)
    v.navigate(SB); pump(1); v.select_paths([busy]); pump(0.3)
    CLICK["label"] = None
    w.act_delete_perm.trigger()
    b = wait_box(1)
    check("in use: Burrow explains", b and "in use by" in b["text"], str(b)[:300])
    check("…names the program", b and "python" in b["text"].lower(), str(b and b["text"])[:200])
    check("…offers Try again, not administrator", b and "Try again" in b["buttons"] and
          not any("administrator" in x for x in b["buttons"]), str(b and b["buttons"]))
    holder.kill(); holder.wait(); holder = None; time.sleep(0.3)
    CLICK["label"] = "Try again"
    v.select_paths([busy]); pump(0.2)
    w.act_delete_perm.trigger()
    wait_box(2)
    end = time.time() + 10
    while os.path.exists(busy) and time.time() < end:
        pump(0.2)
    check("Try again deletes it once the program is closed", not os.path.exists(busy))

    # 2. permission
    locked = os.path.join(SB, "locked folder"); os.makedirs(locked); open(os.path.join(locked, "g.txt"), "w").write("y")
    subprocess.run(["icacls", locked, "/deny", f"{user}:(OI)(CI)(DE,DC)"], capture_output=True)
    subprocess.run(["icacls", SB, "/deny", f"{user}:(DC)"], capture_output=True)
    CLICK["label"] = "Cancel"
    n = len(BOXES)
    v.refresh(); pump(0.6); v.select_paths([locked]); pump(0.3)
    w.act_delete_perm.trigger()
    b = wait_box(n + 1)
    check("permission: offers Delete as administrator", b and "Delete as administrator" in b["buttons"]
          and "administrator permission" in b["text"], str(b)[:300])
    check("…and keeps the folder", os.path.exists(locked))

    # 3. a Windows system file (only looked at)
    sysfile = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "notepad.exe")
    if os.path.exists(sysfile):
        why, who = whyfail.why(sysfile)
        check("system file: protected, owned by TrustedInstaller", why == "protected" and "TrustedInstaller" in (who or ""),
              f"({why}, {who})")

    # 4. network share (simulated: the sandbox is treated as remote)
    real = places.is_remote
    places.is_remote = lambda p: os.path.normcase(p).startswith(os.path.normcase(SB)) or real(p)
    try:
        why, _ = whyfail.why(locked)
        check("network share: recognised", why == "network", why)
        n = len(BOXES)
        w._explain_delete_failure([locked], True, 0x78)
        b = wait_box(n + 1)
        check("…explained, with no administrator offer", b and "network share" in b["text"]
              and not any("administrator" in x for x in b["buttons"]), str(b)[:300])
    finally:
        places.is_remote = real
finally:
    if holder is not None:
        holder.kill()
    subprocess.run(["icacls", SB, "/remove:d", user, "/T", "/C", "/Q"], capture_output=True)
    shutil.rmtree(SB, ignore_errors=True)
    print("sandbox cleaned:", not os.path.exists(SB))
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
