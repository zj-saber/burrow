# Run from the repo root after build.ps1:  .venv\Scripts\python.exe -u tests\exe_hidden.py
"""Smoke test of the built dist\\Burrow\\Burrow.exe, run on a separate, invisible Windows desktop:
its windows never appear on your screen and never take focus (the packaged exe has no
offscreen mode). Own settings under %TEMP%\\burrow-tests. Checks that it starts, stays up,
loads the Rust core and writes no crash."""
import ctypes, os, sys, time, json, shutil
from ctypes import wintypes as W
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8")
EXE = os.path.join(root, "dist", "Burrow", "Burrow.exe")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
appdata = os.path.join(out, "appdata_exe"); shutil.rmtree(appdata, ignore_errors=True)
os.makedirs(os.path.join(appdata, "Burrow"))
with open(os.path.join(appdata, "Burrow", "settings.json"), "w", encoding="utf-8") as f:
    json.dump({"single_instance": False, "check_updates": False, "run_in_background": False}, f)

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
u32 = ctypes.WinDLL("user32", use_last_error=True)
psapi = ctypes.WinDLL("psapi", use_last_error=True)


class STARTUPINFO(ctypes.Structure):
    _fields_ = [("cb", W.DWORD), ("lpReserved", W.LPWSTR), ("lpDesktop", W.LPWSTR), ("lpTitle", W.LPWSTR),
                ("dwX", W.DWORD), ("dwY", W.DWORD), ("dwXSize", W.DWORD), ("dwYSize", W.DWORD),
                ("dwXCountChars", W.DWORD), ("dwYCountChars", W.DWORD), ("dwFillAttribute", W.DWORD),
                ("dwFlags", W.DWORD), ("wShowWindow", W.WORD), ("cbReserved2", W.WORD),
                ("lpReserved2", ctypes.c_void_p), ("hStdInput", W.HANDLE), ("hStdOutput", W.HANDLE),
                ("hStdError", W.HANDLE)]


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [("hProcess", W.HANDLE), ("hThread", W.HANDLE), ("dwProcessId", W.DWORD), ("dwThreadId", W.DWORD)]


u32.CreateDesktopW.restype = W.HANDLE
u32.CreateDesktopW.argtypes = [W.LPCWSTR, W.LPCWSTR, ctypes.c_void_p, W.DWORD, W.DWORD, ctypes.c_void_p]
k32.CreateProcessW.argtypes = [W.LPCWSTR, W.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, W.BOOL, W.DWORD,
                               ctypes.c_void_p, W.LPCWSTR, ctypes.POINTER(STARTUPINFO),
                               ctypes.POINTER(PROCESS_INFORMATION)]
psapi.EnumProcessModulesEx.argtypes = [W.HANDLE, ctypes.POINTER(W.HMODULE), W.DWORD, ctypes.POINTER(W.DWORD), W.DWORD]
psapi.GetModuleBaseNameW.argtypes = [W.HANDLE, W.HMODULE, W.LPWSTR, W.DWORD]


def modules(h):
    arr = (W.HMODULE * 1024)(); need = W.DWORD()
    if not psapi.EnumProcessModulesEx(h, arr, ctypes.sizeof(arr), ctypes.byref(need), 3):
        return []
    names = []
    for m in arr[:need.value // ctypes.sizeof(W.HMODULE)]:
        buf = ctypes.create_unicode_buffer(260)
        psapi.GetModuleBaseNameW(h, m, buf, 260); names.append(buf.value.lower())
    return names


ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


if not os.path.isfile(EXE):
    print("SKIP no dist\\Burrow\\Burrow.exe (run build.ps1)"); sys.exit(0)
desk_name = f"burrow-test-{os.getpid()}"
desk = u32.CreateDesktopW(desk_name, None, None, 0, 0x10000000, None)      # GENERIC_ALL
check("hidden desktop created", bool(desk))
env = dict(os.environ); env["APPDATA"] = appdata
env.pop("QT_QPA_PLATFORM", None)
block = "".join(f"{k}={v}\0" for k, v in env.items()) + "\0"
si = STARTUPINFO(); si.cb = ctypes.sizeof(si); si.lpDesktop = desk_name
pi = PROCESS_INFORMATION()
created = k32.CreateProcessW(EXE, f'"{EXE}"', None, None, False, 0x00000400,     # CREATE_UNICODE_ENVIRONMENT
                             ctypes.create_unicode_buffer(block), os.path.dirname(EXE),
                             ctypes.byref(si), ctypes.byref(pi))
check("started on the hidden desktop", bool(created), "" if created else str(ctypes.get_last_error()))
code = W.DWORD()
core_at = None
t0 = time.time()
while time.time() - t0 < 12:
    time.sleep(0.5)
    k32.GetExitCodeProcess(pi.hProcess, ctypes.byref(code))
    if code.value != 259:                                                     # STILL_ACTIVE
        break
    if core_at is None and "burrow_core.dll" in modules(pi.hProcess):
        core_at = time.time() - t0
check("still running after 12 s", code.value == 259, f"(exit code {code.value})")
check("loaded the Rust core", core_at is not None, f"(after {core_at:.1f} s)" if core_at else "")
k32.TerminateProcess(pi.hProcess, 0); k32.WaitForSingleObject(pi.hProcess, 5000)
k32.CloseHandle(pi.hProcess); k32.CloseHandle(pi.hThread); u32.CloseDesktop(desk)
log = os.path.join(appdata, "Burrow", "crash.log")
text = open(log, encoding="utf-8", errors="replace").read() if os.path.exists(log) else ""
check("no crash or error logged", not text.strip(), text[-500:])
print("ALL OK" if ok else "SOME FAILED")
