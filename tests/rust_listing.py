# Run from the repo root:  .venv\Scripts\python.exe -u tests\rust_listing.py
# Needs the Rust core built (tools\build_core.ps1). Nothing is shown on screen.
"""Reading a folder with the Rust core gives exactly what the Python code gives:
- the same names, folders, sizes, attributes, hidden flags, extensions and (to the
  microsecond) times, for tricky names, hidden/system files, links, long paths and real
  Windows folders;
- the same errors (missing folder, access denied), as the same exception types;
- sort keys identical to model.natural_key, so rows added later sort in among them;
- and it's faster on big folders (timings printed)."""
import os, sys, time, shutil, subprocess, ctypes
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, root)
sys.stdout.reconfigure(encoding="utf-8")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from burrow import fastcore, model

ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


core = fastcore.lib()
if core is None:
    print("SKIP the Rust core isn't available:", fastcore.reason); sys.exit(0)

real_lib = fastcore.lib
def python_scan(path, hidden):
    fastcore.lib = lambda: None
    try:
        return model.scan_dir(path, hidden)
    finally:
        fastcore.lib = real_lib


def facts(entries):
    return {e.name: (e.path, e.is_dir, e.size, e.attrs, e.hidden, e.ext, e.is_drive, e.note, e.kind,
                     e.free, e.ejectable, e.where) for e in entries}


def same(path, hidden=True, label=None):
    a = model.scan_dir(path, hidden); b = python_scan(path, hidden)
    fa, fb = facts(a), facts(b)
    diff = [n for n in set(fa) | set(fb) if fa.get(n) != fb.get(n)]
    tb = {e.name: e for e in b}
    tdiff = [e.name for e in a if e.name in tb and any(
        abs((getattr(e, t) or 0) - (getattr(tb[e.name], t) or 0)) > 1e-6 for t in ("mtime", "ctime", "atime"))]
    kdiff = [e.name for e in a if e.nkey != model.natural_key(e.name)]
    order = [e.name for e in a] == [e.name for e in sorted(b, key=lambda e: e.nkey)]
    check(f"same listing: {label or path}", not diff and not tdiff and not kdiff and order,
          f"({len(a)} entries) " + (f"differ: {diff[:3]} times: {tdiff[:3]} keys: {kdiff[:3]} order ok: {order}"
                                    if diff or tdiff or kdiff or not order else ""))


# ----- a folder of awkward names -------------------------------------------------------
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
def wipe(p):
    def unlock(fn, path, _exc):
        os.chmod(path, 0o666); fn(path)
    if os.path.exists(p):
        shutil.rmtree("\\\\?\\" + p, onexc=unlock)


T = os.path.join(out, "rust listing"); wipe(T); os.makedirs(T)
names = ["plain.txt", "UPPER.TXT", "été 文件 😀.md", ".bashrc", "..double", "a.", "a.tar.gz", "noext",
         "file2.txt", "file10.txt", "file02.txt", "007 bond", "x²", "²", "٣ arabic three", "İstanbul.doc",
         "ΣΊΣΥΦΟΣ.pdf", "ß.txt", "Ⅻ roman", "space .txt", "trailing.dots..", "0", "00", "big.bin", "with,comma;and'quote"]
for n in names:
    with open(os.path.join(T, n), "wb") as f:
        f.write(b"x" * (len(n) * 37))
with open(os.path.join(T, "big.bin"), "wb") as f:
    f.seek(5 * 1024 ** 3 - 1); f.write(b"\0")          # sparse 5 GB: size beyond 32 bits
os.makedirs(os.path.join(T, "a folder.with.dots"))
os.makedirs(os.path.join(T, "Folder10")); os.makedirs(os.path.join(T, "folder9"))
for n, flag in (("hidden.txt", "+h"), ("system.txt", "+s"), ("readonly.txt", "+r")):
    open(os.path.join(T, n), "wb").close()
    subprocess.run(["attrib", flag, os.path.join(T, n)], creationflags=subprocess.CREATE_NO_WINDOW)
subprocess.run(["cmd", "/c", "mklink", "/J", os.path.join(T, "junction"), os.path.join(T, "folder9")],
               capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
deep = T
while len(deep) < 300:
    deep = os.path.join(deep, "a long folder name to pass the old limit")
os.makedirs("\\\\?\\" + deep)
open("\\\\?\\" + os.path.join(deep, "deep file.txt"), "wb").close()

same(T, True, "awkward names, hidden shown")
same(T, False, "awkward names, hidden left out")
same(os.path.dirname(deep), True, "a path past 260 characters")
same(deep, True, "the deepest folder")
E = os.path.join(T, "empty"); os.makedirs(E); same(E, True, "an empty folder")
for p in (os.environ.get("SystemRoot", r"C:\Windows"), os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32"),
          os.path.expanduser("~"), "C:\\", os.environ.get("TEMP")):
    same(p, True)

# ----- errors match ------------------------------------------------------------------
for p, label in ((os.path.join(T, "missing"), "a missing folder"),
                 (r"C:\System Volume Information", "access denied"),
                 (os.path.join(T, "plain.txt"), "a file, not a folder")):
    errs = []
    for fn in (model.scan_dir, python_scan):
        try:
            fn(p, True); errs.append(None)
        except OSError as ex:
            errs.append((type(ex).__name__, ex.winerror, ex.strerror))
    check(f"same error: {label}", errs[0] == errs[1], str(errs))

# ----- rows added later sort in among Rust's -------------------------------------------
check("natural_key in Python matches Rust on every name",
      all(e.nkey == model.natural_key(e.name) for e in model.scan_dir(T, True)))
check("'²' alone no longer breaks sorting", model.natural_key("²") == b"\x02" + "²".encode())
check("a name with an unpaired surrogate still sorts", isinstance(model.natural_key("a\udc80b"), bytes))

# ----- speed -------------------------------------------------------------------------
base = os.path.join(out, "bigdirs")
for n in (10_000, 100_000):
    d = os.path.join(base, f"n{n}")
    if not os.path.isdir(d):
        os.makedirs(d)
        for i in range(n):
            open(os.path.join(d, f"IMG_{i:06d} photo copy ({i % 7}).jpg"), "wb").close()
    def best(f, k=5):
        r = []
        for _ in range(k):
            t = time.perf_counter(); f(); r.append(time.perf_counter() - t)
        return min(r) * 1000
    def with_sort(fn):
        es = fn(d, False); es.sort(key=lambda e: e.nkey); return es
    t_py = best(lambda: with_sort(python_scan)); t_rs = best(lambda: with_sort(model.scan_dir))
    same(d, False, f"{n:,} files")
    check(f"faster on {n:,} files", t_rs < t_py, f"(Python {t_py:.0f} ms, Rust {t_rs:.0f} ms, {t_py / t_rs:.1f}x)")
wipe(T)
print("ALL OK" if ok else "SOME FAILED")
