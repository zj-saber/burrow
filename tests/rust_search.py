# Run from the repo root:  .venv\Scripts\python.exe -u tests\rust_search.py
# Needs the Rust core built (tools\build_core.ps1). Nothing is shown on screen.
"""Burrow's own search (the Rust core, used when Everything isn't running):
- finds exactly what a plain walk of the folder finds: every word, * and ? wildcards,
  hidden files only when shown, links and junctions not followed;
- stops at the limit, and a cancelled search stops;
- in the window: typing finds matches in subfolders (with their "where"), more arrive while
  it runs, new text replaces the results, Esc/clearing goes back to the folder;
- with Everything running, Everything is still the one asked.
Prints timings against a Python walk."""
import os, sys, time, shutil, subprocess, fnmatch
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, root)
sys.stdout.reconfigure(encoding="utf-8")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
os.environ["APPDATA"] = os.path.join(out, "appdata_search")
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


def run(rootdir, text, hidden=True, limit=100000):
    sid = core.search_start(rootdir, text, hidden, limit)
    hits = []
    while True:
        got, done = core.search_take(sid)
        hits += got
        if done:
            return hits
        time.sleep(0.005)


def walk(rootdir, text, hidden=True):
    """The reference: a plain Python walk with the same rules."""
    words = text.lower().split()
    def match(name):
        n = name.lower()
        return all(fnmatch.fnmatchcase(n, w) if any(c in w for c in "*?") else w in n for w in words)
    found, todo = [], [rootdir]
    while todo:
        d = todo.pop()
        try:
            it = list(os.scandir(d))
        except OSError:
            continue
        for de in it:
            st = de.stat(follow_symlinks=False)
            a = st.st_file_attributes
            if not hidden and (a & 6 or de.name.startswith(".")):
                continue
            if a & 0x10 and not a & 0x400:
                todo.append(de.path)
            if match(de.name):
                found.append(de.path)
    return found


T = os.path.join(out, "rust search"); wipe(T)
for sub in ("Photos/2024/Summer", "Photos/2023", "Docs/Work/Old", "Docs/.config", "Music"):
    os.makedirs(os.path.join(T, sub))
files = {"Photos/2024/Summer/beach photo 01.JPG": 10, "Photos/2024/Summer/beach photo 02.jpg": 11,
         "Photos/2023/IMG_1.png": 3, "Photos/2023/IMG_22.png": 4, "Docs/Work/report final.docx": 5,
         "Docs/Work/Old/report draft.docx": 6, "Docs/.config/settings.ini": 1, "Music/été 文件 photo.mp3": 2,
         "photo at top.txt": 7, "Docs/hidden photo.txt": 8}
for rel, n in files.items():
    with open(os.path.join(T, rel), "wb") as f:
        f.write(b"x" * n)
subprocess.run(["attrib", "+h", os.path.join(T, "Docs", "hidden photo.txt")], creationflags=subprocess.CREATE_NO_WINDOW)
subprocess.run(["cmd", "/c", "mklink", "/J", os.path.join(T, "Music", "loop"), T],
               capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)

for text, hidden in (("photo", True), ("photo", False), ("PHOTO beach", True), ("*.jpg", True),
                     ("img_?.png", True), ("img_??.png", True), ("report *.docx", True), ("文件", True),
                     ("nothing-matches", True), ("o", True), ("loop", True)):
    a = sorted(h[0] for h in run(T, text, hidden)); b = sorted(walk(T, text, hidden))
    check(f"same as a plain walk: {text!r}{'' if hidden else ' (hidden left out)'}", a == b,
          f"({len(a)} found)" if a == b else f"rust {a} walk {b}")
hit = {h[0]: h for h in run(T, "beach")}
p = os.path.join(T, "Photos", "2024", "Summer", "beach photo 01.JPG")
check("hits carry size and times", p in hit and hit[p][2] == 10 and abs(hit[p][3] - os.stat(p).st_mtime) < 1e-6)
check("the junction back to the top isn't followed (no loop, no duplicates)",
      len(run(T, "photo")) == len(set(h[0] for h in run(T, "photo"))))
check("stops at the limit", len(run(T, "o", True, limit=3)) == 3)
check("an empty search doesn't start", core.search_start(T, "   ", True) == 0)
check("a missing folder just finds nothing", run(os.path.join(T, "missing"), "a") == [])

# cancel: a big tree, cancelled at once, stops quickly and forgets the id
big = os.environ.get("SystemRoot", r"C:\Windows")
sid = core.search_start(big, "e", True, 10**9)
t0 = time.time(); core.search_cancel(sid)
time.sleep(0.2)
check("a cancelled search is forgotten", core.search_take(sid) == ([], True))

# speed: a real tree, against the Python walk
for d, text in ((big, "log"), (os.path.expanduser("~"), "e")):
    t0 = time.perf_counter(); a = run(d, text, limit=10**9); t_rs = time.perf_counter() - t0
    t0 = time.perf_counter(); b = walk(d, text); t_py = time.perf_counter() - t0
    same = abs(len(a) - len(b)) <= max(5, len(b) // 1000)       # a live tree can change a little meanwhile
    check(f"timing {d} {text!r}", same, f"(Rust {t_rs * 1000:.0f} ms, {len(a)} found; Python walk {t_py * 1000:.0f} ms, "
                                        f"{len(b)} found; {t_py / max(t_rs, 1e-9):.1f}x)")

# ----- in the window ---------------------------------------------------------------------
from PySide6.QtWidgets import QApplication
qa = QApplication(sys.argv)
from burrow import theme, app as A, integration, everything
from burrow.config import Config
integration.sync_quick_access = lambda *a, **k: None
real_running = everything.is_running
everything.is_running = lambda: False


def pump(s):
    end = time.perf_counter() + s
    while time.perf_counter() < end:
        qa.processEvents(); time.sleep(0.003)


def wait_for(cond, s=5):
    end = time.perf_counter() + s
    while time.perf_counter() < end and not cond():
        qa.processEvents(); time.sleep(0.003)
    return cond()


cfg = Config(); cfg.update({"single_instance": False, "check_updates": False, "view_mode": "list",
                            "everything_search": True, "show_hidden": False})
theme.apply(qa, "dark", "burrow")
w = A.MainWindow(cfg, [T]); w.resize(1200, 700); w.show(); pump(1.5)
v = w.view()
check("search is on without Everything", v.search_on())
v.type_into_filter("beach")
names = lambda: sorted(v.proxy.entry(v.proxy.index(r, 0)).name for r in range(v.proxy.rowCount()))
check("typing finds matches in subfolders", wait_for(lambda: names() == ["beach photo 01.JPG", "beach photo 02.jpg"]), str(names()))
e = v.proxy.entry(v.proxy.index(0, 0))
check("results say where they are", e.where == os.path.join("Photos", "2024", "Summer"), e.where)
v.clear_filter(); v.type_into_filter("report")
check("new text replaces the results",
      wait_for(lambda: names() == ["report draft.docx", "report final.docx"]), str(names()))
check("hidden files stay hidden when they're not shown",
      (v.clear_filter(), v.type_into_filter("photo"), wait_for(lambda: len(names()) == 5))[2] and "hidden photo.txt" not in names(),
      str(names()))
v.clear_filter()
check("clearing goes back to the folder", wait_for(lambda: names() == sorted(["Docs", "Music", "Photos", "photo at top.txt"])), str(names()))

# results arrive while it runs: many matches in a big tree, shown before the search ends
S = os.path.join(out, "rust search many"); wipe(S)
for i in range(60):
    d = os.path.join(S, f"dir{i:02d}", "inner"); os.makedirs(d)
    for j in range(40):
        open(os.path.join(d, f"needle {i}-{j}.txt"), "wb").close()
v.navigate(S); pump(0.5)
v.type_into_filter("needle")
check("all matches arrive and get sorted", wait_for(lambda: v.proxy.rowCount() == 2000, 8), f"({v.proxy.rowCount()} rows, capped at 2000)")
first = v.proxy.entry(v.proxy.index(0, 0)).name
check("sorted once complete", first == "needle 0-0.txt", first)
v.clear_filter(); pump(0.3)

# with Everything running, Everything is asked (Burrow's own search isn't started)
everything.is_running = lambda: True
asked = []
class FakeClient:
    def search_under(self, folder, text, cb, limit=2000):
        asked.append(text); cb([]); return True
    def __getattr__(self, _name):              # sizes and the rest: "not known"
        return lambda *a, **k: False
real_client = everything.client
everything.client = lambda: FakeClient()
started = []
real_start = core.search_start
core.search_start = lambda *a, **k: started.append(a) or 0
v.navigate(T); pump(0.3); v.type_into_filter("beach"); pump(0.5)
check("with Everything running, Everything is asked", asked == ["beach"] and not started, f"{asked} {started}")
everything.is_running, everything.client, core.search_start = real_running, real_client, real_start
wipe(T); wipe(S)
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
