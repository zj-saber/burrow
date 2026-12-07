# Run from the repo root:  .venv\Scripts\python.exe -u tests\rust_core.py
# Build the core first with tools\build_core.ps1 (build.ps1 does it too). Nothing is shown on screen.
"""The Rust core (core/ -> burrow/native/burrow_core.dll) loads and is safe to rely on:
- the version check and the text round trip work, non-ASCII, empty and large text included;
- a panic inside Rust comes back as an error code instead of crashing Burrow;
- it's safe from several threads at once;
- with the DLL missing, turned off or of another version, Burrow quietly uses its Python code."""
import os, sys, subprocess, threading
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, root)
sys.stdout.reconfigure(encoding="utf-8")
from burrow import fastcore

ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


def in_child(code, env=None):
    e = dict(os.environ); e.update(env or {})
    r = subprocess.run([sys.executable, "-c", f"import sys; sys.path.insert(0, {root!r}); " + code],
                       capture_output=True, text=True, encoding="utf-8", env=e,
                       creationflags=subprocess.CREATE_NO_WINDOW)
    return r.stdout.strip()


if not os.path.isfile(fastcore.DLL):
    print("SKIP the Rust core isn't built (run tools\\build_core.ps1)")
    sys.exit(0)

core = fastcore.lib()
check("loads", core is not None, fastcore.status())
check("ABI matches", core.abi() == fastcore.ABI)
check("has a version", bool(core.version()), core.version())
for t in ("", "plain", "Ünïcödé 文件夹 😀 \\\\server\\share", "x" * 1_000_000):
    check("text round trip", core.echo(t) == t, f"({len(t)} chars)")
check("a panic is caught, not a crash", core.panic_is_caught())

errs = []
def worker(n):
    try:
        for i in range(2000):
            s = f"thread {n} item {i} ✓"
            if core.echo(s) != s:
                errs.append(s)
    except Exception as ex:             # noqa: BLE001
        errs.append(repr(ex))
ts = [threading.Thread(target=worker, args=(n,)) for n in range(8)]
[t.start() for t in ts]; [t.join() for t in ts]
check("8 threads at once", not errs, str(errs[:2]))

check("turned off: Python code is used",
      in_child("from burrow import fastcore; print(fastcore.lib() is None, fastcore.reason)", {"BURROW_NO_CORE": "1"})
      .startswith("True"))
check("missing DLL: Python code is used",
      in_child("from burrow import fastcore; fastcore.DLL = fastcore.DLL + '.missing'; "
               "print(fastcore.lib() is None, fastcore.reason)") == "True not built")
check("other version: Python code is used",
      in_child("from burrow import fastcore; fastcore.ABI = 999; print(fastcore.lib() is None, fastcore.reason)")
      .startswith("True wrong version"))
print("ALL OK" if ok else "SOME FAILED")
