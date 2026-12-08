# Run from the repo root:  .venv\Scripts\python.exe -u tests\rust_sizes.py
# Needs the Rust core built (tools\build_core.ps1). Nothing is shown on screen.
"""Folder sizes from the Rust core (used when Everything isn't running):
- the same bytes, files and folders as a plain Python count, hidden files included, links
  and junctions not followed, unreadable folders skipped;
- a running total while it adds up, and cancelling stops it;
- the inspector shows a selected folder's size ("so far" first, then the total), and moving
  to another item stops the count; whole drives aren't added up;
- a copy's progress total is the same as before.
Prints timings against the Python count."""
import os, sys, time, shutil, subprocess
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, root)
sys.stdout.reconfigure(encoding="utf-8")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
os.environ["APPDATA"] = os.path.join(out, "appdata_sizes")
shutil.rmtree(os.environ["APPDATA"], ignore_errors=True)
from burrow import fastcore

ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


core = fastcore.lib()
if core is None:
    print("SKIP the Rust core isn't available:", fastcore.reason); sys.exit(0)


def wipe(p):
    def unlock(fn, path, _exc):
        os.chmod(path, 0o666); fn(path)
    if os.path.exists(p):
        shutil.rmtree("\\\\?\\" + p, onexc=unlock)


def rust(path):
    sid = core.size_start(path)
    while True:
        b, f, d, done = core.size_poll(sid)
        if done:
            return b, f, d
        time.sleep(0.002)


def python(path):
    """The reference: a plain walk, links not followed, hidden included."""
    b = f = d = 0
    todo = [path]
    while todo:
        p = todo.pop()
        try:
            it = list(os.scandir(p))
        except OSError:
            continue
        for de in it:
            st = de.stat(follow_symlinks=False)
            if st.st_file_attributes & 0x10:
                d += 1
                if not st.st_file_attributes & 0x400:
                    todo.append(de.path)
            else:
                f += 1; b += st.st_size
    return b, f, d


T = os.path.join(out, "rust sizes"); wipe(T)
for sub in ("a/b/c", "a/d", "e", "empty"):
    os.makedirs(os.path.join(T, sub))
sizes = {"one.bin": 1000, "a/two.bin": 2500, "a/b/c/three.bin": 12345, "a/d/.dot": 7, "e/hidden.bin": 99,
         "e/été 文件.txt": 42}
for rel, n in sizes.items():
    with open(os.path.join(T, rel), "wb") as fh:
        fh.write(b"x" * n)
with open(os.path.join(T, "sparse.bin"), "wb") as fh:
    fh.seek(5 * 1024 ** 3 - 1); fh.write(b"\0")
subprocess.run(["attrib", "+h", os.path.join(T, "e", "hidden.bin")], creationflags=subprocess.CREATE_NO_WINDOW)
subprocess.run(["cmd", "/c", "mklink", "/J", os.path.join(T, "e", "loop"), T],
               capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
want = sum(sizes.values()) + 5 * 1024 ** 3
check("adds up bytes, files and folders", rust(T) == python(T) and rust(T)[0] == want, f"{rust(T)} vs {python(T)}")
check("an empty folder", rust(os.path.join(T, "empty")) == (0, 0, 0))
check("a missing folder is 0", rust(os.path.join(T, "missing")) == (0, 0, 0))
check("dir_size gives the bytes", core.dir_size(T) == want)

for d in (os.environ.get("SystemRoot", r"C:\Windows"), os.path.expanduser("~")):
    t0 = time.perf_counter(); a = rust(d); t_rs = time.perf_counter() - t0
    t0 = time.perf_counter(); b = python(d); t_py = time.perf_counter() - t0
    close = abs(a[0] - b[0]) <= max(50 * 1024 ** 2, b[0] // 200) and abs(a[1] - b[1]) <= max(20, b[1] // 1000)
    check(f"timing {d}", close, f"(Rust {t_rs * 1000:.0f} ms: {a[0] / 1024 ** 3:.2f} GB, {a[1]:,} files; "
                                f"Python {t_py * 1000:.0f} ms: {b[0] / 1024 ** 3:.2f} GB, {b[1]:,} files; "
                                f"{t_py / max(t_rs, 1e-9):.1f}x)")

big = os.environ.get("SystemRoot", r"C:\Windows")
sid = core.size_start(big); time.sleep(0.15)
b1 = core.size_poll(sid); time.sleep(0.15); b2 = core.size_poll(sid)
check("a running total while it adds up", 0 < b1[0] <= b2[0] and not b1[3], f"{b1} {b2}")
core.size_cancel(sid)
check("cancelling forgets it", core.size_poll(sid) == (0, 0, 0, True))

# ----- copy progress total ---------------------------------------------------------------
from PySide6.QtWidgets import QApplication
qa = QApplication(sys.argv)
from burrow import fileops
job = fileops.CopyJob([], False)
real_lib = fastcore.lib
fastcore.lib = lambda: None
py_total = job._size(T)
fastcore.lib = real_lib
check("a copy's total is the same as before", job._size(T) == py_total == want, f"{job._size(T)} vs {py_total}")

# ----- the inspector -----------------------------------------------------------------------
from burrow import theme, app as A, integration, everything
from burrow.config import Config
from burrow.model import DirModel, Entry
integration.sync_quick_access = lambda *a, **k: None
everything.is_running = lambda: False


def wait_for(cond, s=10):
    end = time.perf_counter() + s
    while time.perf_counter() < end and not cond():
        qa.processEvents(); time.sleep(0.003)
    return cond()


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "view_mode": "list",
                            "everything_sizes": True, "show_hidden": True})
theme.apply(qa, "dark", "burrow")
w = A.MainWindow(cfg, [T]); w.resize(1300, 750); w.show(); wait_for(lambda: False, 1.0)
insp = w.inspector


def size_text():
    from PySide6.QtWidgets import QLabel, QFormLayout
    f = insp.form
    for r in range(f.rowCount()):
        k = f.itemAt(r, QFormLayout.ItemRole.LabelRole); v = f.itemAt(r, QFormLayout.ItemRole.FieldRole)
        if k and v and isinstance(k.widget(), QLabel) and k.widget().text() == "Size":
            return v.widget().text()
    return None


entry = lambda p: next(e for e in DirModel.fetch(os.path.dirname(p), True)[0]
                       if os.path.normcase(e.path) == os.path.normcase(p))
insp.show_entries([entry(os.path.join(T, "a"))], T)
check("the inspector shows a selected folder's size",
      wait_for(lambda: size_text() == f"{2500 + 12345 + 7} bytes" or (size_text() or "").startswith("14.5 KB")), size_text())

insp.show_entries([entry(big)], os.path.dirname(big))
saw_so_far = wait_for(lambda: "so far" in (size_text() or ""), 5)
check("a big folder shows a running total first", saw_so_far, size_text())
started = []
real_start = core.size_start
core.size_start = lambda *a, **k: started.append(a) or real_start(*a, **k)
insp.show_entries([entry(os.path.join(T, "e"))], T)
wait_for(lambda: False, 0.4)
check("moving to another item stops the count", size_text() is not None and "so far" not in size_text()
      and len(started) == 1, f"{size_text()} {started}")

started.clear()
insp.show_entries([], T); wait_for(lambda: False, 0.3)
check("the open folder itself isn't added up (nothing selected)", not started and size_text() is None,
      f"{started} {size_text()}")
insp.show_entries([], "C:\\"); wait_for(lambda: False, 0.3)
check("nor a whole drive when it's open", not started, str(started))

drive = Entry("C:", "C:\\", True, None, is_drive=True, kind="local")
started.clear()
insp.show_entries([drive], None); wait_for(lambda: False, 0.3)
check("a whole drive isn't added up", not started, str(started))
everything.is_running = lambda: True
asked = []
class FakeClient:
    def size_of(self, folder, cb):
        asked.append(folder); cb(123456); return True
    def __getattr__(self, _n):
        return lambda *a, **k: False
everything.client = lambda: FakeClient()
started.clear()
insp.show_entries([entry(os.path.join(T, "a"))], T); wait_for(lambda: False, 0.3)
check("with Everything running, Everything is asked", asked == [os.path.join(T, "a")] and not started
      and (size_text() or "").startswith("121 KB (123,456 bytes)"), f"{asked} {started} {size_text()}")
wipe(T)
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
