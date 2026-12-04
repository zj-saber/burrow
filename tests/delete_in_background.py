# Run from the repo root:  .venv\Scripts\python.exe -u tests\delete_in_background.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. Set QT_QPA_PLATFORM=offscreen to
# keep its window off the screen.
"""While a big delete runs, the window must keep answering: browse other folders meanwhile.
Own APPDATA and sandbox; permanent delete only (nothing goes to the real Recycle Bin)."""
import os, sys, time, shutil
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ["APPDATA"] = os.path.join(out, "appdata_delnav")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
SB = os.path.normpath(os.path.join(out, "delnav_sb"))
shutil.rmtree(SB, ignore_errors=True)
big = os.path.join(SB, "big")
for d in range(40):
    os.makedirs(os.path.join(big, f"d{d}"))
    for i in range(200):
        with open(os.path.join(big, f"d{d}", f"f{i}.txt"), "w") as f:
            f.write("x")
os.makedirs(os.path.join(SB, "other", "inner"))
open(os.path.join(SB, "other", "a.txt"), "w").write("a")
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication, QMessageBox
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None
QMessageBox.warning = staticmethod(lambda *a, **k: QMessageBox.StandardButton.Yes)


def pump(s):
    end = time.perf_counter() + s
    while time.perf_counter() < end:
        qa.processEvents(); time.sleep(0.002)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "confirm_delete_permanent": False})
theme.apply(qa, "light", "burrow")
w = A.MainWindow(cfg, [SB]); w.resize(1200, 700); w.show(); pump(2)
v = w.view(); v.navigate(SB); pump(1)
v.select_paths([big]); pump(0.3)
t0 = time.perf_counter()
w.act_delete_perm.trigger()
t_call = (time.perf_counter() - t0) * 1000
check("Delete returns at once", t_call < 150, f"({t_call:.0f} ms)")
check("progress shows in the bottom bar", any("Deleting" in t[0] for t in w._tasks.values()), str(list(w._tasks.values())))
# browse while it runs; record the longest the window went without answering
worst, last, browsed = 0.0, time.perf_counter(), []
targets = [os.path.join(SB, "other"), os.path.join(SB, "other", "inner"), SB, os.path.expanduser("~")]
i = 0
while os.path.exists(big) and time.perf_counter() - t0 < 60:
    if i < len(targets):
        v.navigate(targets[i]); browsed.append(targets[i]); i += 1
    a = time.perf_counter(); qa.processEvents(); b = time.perf_counter()
    worst = max(worst, b - last); last = b
    time.sleep(0.002)
took = time.perf_counter() - t0
pump(1.0)
check("deleted", not os.path.exists(big), f"(took {took:.1f} s)")
check("browsed other folders meanwhile", len(browsed) >= 2, f"({len(browsed)} folders)")
check("window never stalled over 100 ms", worst < 0.1, f"(longest stall {worst * 1000:.0f} ms)")
check("progress cleared", not w._tasks, str(list(w._tasks.values())))
v.navigate(SB); pump(1)
check("list no longer shows it", all(e.name != "big" for e in v.model.entries))
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
