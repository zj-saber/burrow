# Run from the repo root:  .venv\Scripts\python.exe -u tests\slow_drive.py
# Own settings folder and sandbox under %TEMP%\burrow-tests. Nothing is shown on screen.
"""A drive that answers slowly (a USB disk spinning up) never freezes the window:
- the folder opens at once with "Loading…", the window keeps answering, the files appear when
  the drive does, and a quick folder still shows straight away (no flicker);
- checking the folder exists doesn't wait on the drive either;
- file icons by type match the icons Windows gives the real files."""
import os, sys, time, shutil
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
os.environ["APPDATA"] = os.path.join(out, "appdata_slow")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
SB = os.path.normpath(os.path.join(out, "slow drive")); shutil.rmtree(SB, ignore_errors=True)
slow = os.path.join(SB, "sleepy"); fast = os.path.join(SB, "quick")
for d in (slow, fast):
    os.makedirs(d)
    for n in ("song.mp3", "doc.pdf", "pack.zip", "notes.txt", "photo.jpg"):
        open(os.path.join(d, n), "wb").write(b"x")
sys.path.insert(0, root)
from PySide6.QtWidgets import QApplication
from PySide6.QtCore import QFileInfo, QSize
from PySide6.QtWidgets import QFileIconProvider
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration, model, places
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None

real_fetch = model.DirModel.fetch
real_isdir = os.path.isdir


def sleepy_fetch(path, hidden):
    if os.path.normcase(path).startswith(os.path.normcase(slow)):
        time.sleep(2.0)                    # the disk spinning up
    return real_fetch(path, hidden)


model.DirModel.fetch = staticmethod(sleepy_fetch)


def pump(s):
    end = time.perf_counter() + s
    while time.perf_counter() < end:
        qa.processEvents(); time.sleep(0.003)


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "view_mode": "list"})
theme.apply(qa, "dark", "burrow")
w = A.MainWindow(cfg, [SB]); w.resize(1200, 700); w.show(); pump(2)
v = w.view()

t0 = time.perf_counter(); v.navigate(fast); t_fast = (time.perf_counter() - t0) * 1000
check("a quick folder shows straight away", v.proxy.rowCount() == 5 and t_fast < 200, f"({t_fast:.0f} ms, {v.proxy.rowCount()} rows)")
pump(0.5)

t0 = time.perf_counter(); v.navigate(slow); t_call = (time.perf_counter() - t0) * 1000
check("a slow drive doesn't hold up opening the folder", t_call < 200, f"({t_call:.0f} ms)")
worst, last, saw_loading = 0.0, time.perf_counter(), False
while v.proxy.rowCount() == 0 and time.perf_counter() - t0 < 6:
    a = time.perf_counter(); qa.processEvents(); b = time.perf_counter()
    worst = max(worst, b - last); last = b
    saw_loading |= v.error_label.isVisible() and "Loading" in v.error_label.text()
    time.sleep(0.003)
took = time.perf_counter() - t0
check("the window kept answering while the drive woke", worst < 0.1, f"(longest pause {worst * 1000:.0f} ms)")
check("“Loading…” showed meanwhile", saw_loading)
check("the files appear when the drive answers", v.proxy.rowCount() == 5 and 1.9 < took < 4, f"({took:.1f} s)")
pump(0.3)
check("“Loading…” goes away", not v.error_label.isVisible() or "Loading" not in v.error_label.text())

# going elsewhere before the slow drive answers: its late answer is ignored
v.navigate(slow); pump(0.1); v.navigate(fast); pump(2.6)
check("a late answer doesn't replace the folder you moved to",
      os.path.normcase(v.path) == os.path.normcase(fast) and v.proxy.rowCount() == 5, v.path)

# existence check on a slow disk
os.path.isdir = lambda p: (time.sleep(2.0), real_isdir(p))[1] if "sleepy" in p else real_isdir(p)
t0 = time.perf_counter(); ok_nav = v.navigate(slow); t_ex = (time.perf_counter() - t0) * 1000
os.path.isdir = real_isdir
check("checking a slow folder exists doesn't wait", ok_nav and t_ex < 250, f"({t_ex:.0f} ms)")
pump(2.5)

# icons by type look like the real files' icons
prov = QFileIconProvider()
icons = model.icon_cache()
same = []
for n in ("song.mp3", "doc.pdf", "pack.zip", "notes.txt", "photo.jpg"):
    e = next(x for x in v.model.entries if x.name == n)
    a = icons.icon(e).pixmap(QSize(32, 32)).toImage()
    b = prov.icon(QFileInfo(e.path)).pixmap(QSize(32, 32)).toImage()
    same.append((n, a == b))
check("icons by type match the real files'", all(s for _n, s in same), str(same))
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
