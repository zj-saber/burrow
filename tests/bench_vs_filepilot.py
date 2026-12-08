# Run from the repo root after build.ps1:  .venv\Scripts\python.exe -u tests\bench_vs_filepilot.py
"""Burrow.exe against File Pilot, side by side, on a separate invisible Windows desktop (no
window ever appears on your screen or takes focus). For each app and folder, 5 runs:
- ready: from launch (opening that folder) until the app first waits for input;
- CPU: processor time it used to get there and settle (2 s);
- memory: private bytes and working set once settled.
File Pilot's settings files are backed up first and put back afterwards. Skips File Pilot if
it isn't installed, or if it's already running (so your own window is never disturbed)."""
import ctypes, os, sys, time, json, shutil, statistics, winreg
from ctypes import wintypes as W
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
BURROW = os.path.join(root, "dist", "Burrow", "Burrow.exe")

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


class PMC(ctypes.Structure):
    _fields_ = [("cb", W.DWORD), ("PageFaultCount", W.DWORD), ("PeakWorkingSetSize", ctypes.c_size_t),
                ("WorkingSetSize", ctypes.c_size_t), ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPagedPoolUsage", ctypes.c_size_t), ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                ("QuotaNonPagedPoolUsage", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t), ("PrivateUsage", ctypes.c_size_t)]


u32.CreateDesktopW.restype = W.HANDLE
u32.CreateDesktopW.argtypes = [W.LPCWSTR, W.LPCWSTR, ctypes.c_void_p, W.DWORD, W.DWORD, ctypes.c_void_p]
k32.CreateProcessW.argtypes = [W.LPCWSTR, W.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, W.BOOL, W.DWORD,
                               ctypes.c_void_p, W.LPCWSTR, ctypes.POINTER(STARTUPINFO),
                               ctypes.POINTER(PROCESS_INFORMATION)]
u32.WaitForInputIdle.argtypes = [W.HANDLE, W.DWORD]
psapi.GetProcessMemoryInfo.argtypes = [W.HANDLE, ctypes.POINTER(PMC), W.DWORD]
k32.GetProcessTimes.argtypes = [W.HANDLE] + [ctypes.POINTER(W.FILETIME)] * 4


def cpu_seconds(h):
    c, e, k, u = W.FILETIME(), W.FILETIME(), W.FILETIME(), W.FILETIME()
    k32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u))
    t = lambda f: (f.dwHighDateTime << 32 | f.dwLowDateTime) / 1e7
    return t(k) + t(u)


def filepilot():
    for hive in (winreg.HKEY_CURRENT_USER, winreg.HKEY_LOCAL_MACHINE):
        try:
            base = winreg.OpenKey(hive, r"Software\Microsoft\Windows\CurrentVersion\Uninstall")
        except OSError:
            continue
        for i in range(winreg.QueryInfoKey(base)[0]):
            try:
                k = winreg.OpenKey(base, winreg.EnumKey(base, i))
                if "File Pilot" in winreg.QueryValueEx(k, "DisplayName")[0]:
                    exe = winreg.QueryValueEx(k, "DisplayIcon")[0].split(",")[0].strip('"')
                    if os.path.isfile(exe):
                        return exe
            except OSError:
                pass
    return None


def running(name):
    import subprocess
    r = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {name}", "/NH"], capture_output=True, text=True,
                       creationflags=subprocess.CREATE_NO_WINDOW)
    return name.lower() in r.stdout.lower()


def run_once(desk_name, exe, folder, env):
    block = "".join(f"{k}={v}\0" for k, v in env.items()) + "\0"
    si = STARTUPINFO(); si.cb = ctypes.sizeof(si); si.lpDesktop = desk_name
    pi = PROCESS_INFORMATION()
    t0 = time.perf_counter()
    if not k32.CreateProcessW(exe, f'"{exe}" "{folder}"', None, None, False, 0x400,
                              ctypes.create_unicode_buffer(block), os.path.dirname(exe), ctypes.byref(si), ctypes.byref(pi)):
        raise OSError(ctypes.get_last_error())
    try:
        u32.WaitForInputIdle(pi.hProcess, 20000)
        ready = time.perf_counter() - t0
        time.sleep(2.0)                                   # let it settle (lists, icons, thumbnails)
        pmc = PMC(); pmc.cb = ctypes.sizeof(pmc)
        psapi.GetProcessMemoryInfo(pi.hProcess, ctypes.byref(pmc), pmc.cb)
        return ready * 1000, cpu_seconds(pi.hProcess) * 1000, pmc.PrivateUsage / 2 ** 20, pmc.WorkingSetSize / 2 ** 20
    finally:
        k32.TerminateProcess(pi.hProcess, 0); k32.WaitForSingleObject(pi.hProcess, 5000)
        k32.CloseHandle(pi.hProcess); k32.CloseHandle(pi.hThread)


FP = filepilot()
fp_files = []
if FP:
    la, ra = os.environ["LOCALAPPDATA"], os.environ["APPDATA"]
    fp_files = [os.path.join(la, "Voidstar", "FilePilot", "FPilot-Session.json"),
                os.path.join(ra, "Voidstar", "FilePilot", "FPilot-Config.json"),
                os.path.join(ra, "Voidstar", "FilePilot", "FPilot-UserData.json")]
apps = [("Burrow", BURROW)] + ([("File Pilot", FP)] if FP else [])
if not os.path.isfile(BURROW):
    print("SKIP no dist\\Burrow\\Burrow.exe (run build.ps1)"); sys.exit(0)
if FP and running(os.path.basename(FP)):
    print("File Pilot is running: leaving it alone, timing Burrow only"); apps = apps[:1]; FP = None

bk = os.path.join(out, "filepilot-settings-backup")
if FP:
    shutil.rmtree(bk, ignore_errors=True); os.makedirs(bk)
    saved = {}
    for f in fp_files:
        if os.path.isfile(f):
            saved[f] = open(f, "rb").read()

appdata = os.path.join(out, "appdata_bench"); shutil.rmtree(appdata, ignore_errors=True)
os.makedirs(os.path.join(appdata, "Burrow"))
with open(os.path.join(appdata, "Burrow", "settings.json"), "w", encoding="utf-8") as f:
    json.dump({"single_instance": False, "check_updates": False, "run_in_background": False}, f)

big = os.path.join(out, "bigdirs")
folders = [("your user folder", os.path.expanduser("~")),
           ("System32 (4,700 items)", os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32"))]
for n in (10_000, 100_000):
    d = os.path.join(big, f"n{n}")
    if os.path.isdir(d):
        folders.append((f"{n:,} files", d))

desk_name = f"burrow-bench-{os.getpid()}"
desk = u32.CreateDesktopW(desk_name, None, None, 0, 0x10000000, None)
results = {}
try:
    for label, folder in folders:
        for app, exe in apps:
            env = dict(os.environ); env.pop("QT_QPA_PLATFORM", None)
            if app == "Burrow":
                env["APPDATA"] = appdata
            run_once(desk_name, exe, folder, env)                 # warm-up (disk cache)
            runs = [run_once(desk_name, exe, folder, env) for _ in range(5)]
            med = [statistics.median(r[i] for r in runs) for i in range(4)]
            results[(label, app)] = med
            print(f"{label:24} {app:10}  ready {med[0]:6.0f} ms   CPU {med[1]:6.0f} ms   "
                  f"private {med[2]:6.1f} MB   working set {med[3]:6.1f} MB", flush=True)
finally:
    u32.CloseDesktop(desk)
    if FP:
        changed = [f for f, data in saved.items() if not os.path.isfile(f) or open(f, "rb").read() != data]
        for f in changed:
            open(f, "wb").write(saved[f])
        print("File Pilot settings:", "put back " + ", ".join(os.path.basename(f) for f in changed) if changed else "unchanged")
