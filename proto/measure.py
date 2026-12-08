# Run from the repo root:  .venv\Scripts\python.exe -u proto\measure.py <folder with the built exes>
"""Compare the interface prototypes (and today's Burrow.exe) on a separate, invisible Windows
desktop: nothing ever appears on your screen or takes focus. For each app and folder, 5 runs
after a warm-up: time until ready for input, CPU to get there and settle, memory once settled,
CPU while sitting idle for 5 s. Also the size on disk, and a picture of each window
(proto\\shots\\<app>.png), taken off-screen with PrintWindow."""
import ctypes, os, sys, time, json, shutil, statistics, struct
from ctypes import wintypes as W
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8")
bin_dir = sys.argv[1]
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
shots = os.path.join(root, "proto", "shots"); os.makedirs(shots, exist_ok=True)

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
u32 = ctypes.WinDLL("user32", use_last_error=True)
g32 = ctypes.WinDLL("gdi32", use_last_error=True)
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
ENUMPROC = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
u32.EnumDesktopWindows.argtypes = [W.HANDLE, ENUMPROC, W.LPARAM]
u32.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.POINTER(W.DWORD)]
u32.PrintWindow.argtypes = [W.HWND, W.HDC, W.UINT]
u32.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u32.IsWindowVisible.argtypes = [W.HWND]
g32.CreateCompatibleDC.restype = W.HDC
g32.CreateCompatibleDC.argtypes = [W.HDC]
g32.CreateDIBSection.restype = W.HBITMAP
g32.CreateDIBSection.argtypes = [W.HDC, ctypes.c_void_p, W.UINT, ctypes.POINTER(ctypes.c_void_p), W.HANDLE, W.DWORD]
g32.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]
g32.DeleteObject.argtypes = [W.HGDIOBJ]
g32.DeleteDC.argtypes = [W.HDC]


def cpu_seconds(h):
    c, e, k, u = W.FILETIME(), W.FILETIME(), W.FILETIME(), W.FILETIME()
    k32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u))
    t = lambda f: (f.dwHighDateTime << 32 | f.dwLowDateTime) / 1e7
    return t(k) + t(u)


def main_window(desk, pid):
    found = []
    def cb(hwnd, _):
        p = W.DWORD(); u32.GetWindowThreadProcessId(hwnd, ctypes.byref(p))
        if p.value == pid and u32.IsWindowVisible(hwnd):
            r = W.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r))
            found.append(((r.right - r.left) * (r.bottom - r.top), hwnd, r))
        return True
    u32.EnumDesktopWindows(desk, ENUMPROC(cb), 0)
    return max(found, key=lambda f: f[0])[1:] if found else (None, None)


def snapshot(desk, pid, path):
    """Picture of the app's biggest window via PrintWindow (works off-screen), saved as PNG."""
    hwnd, r = main_window(desk, pid)
    if not hwnd:
        return False
    w, h = r.right - r.left, r.bottom - r.top
    bmi = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    bits = ctypes.c_void_p()
    dc = g32.CreateCompatibleDC(None)
    bmp = g32.CreateDIBSection(dc, bmi, 0, ctypes.byref(bits), None, 0)
    old = g32.SelectObject(dc, bmp)
    ok = u32.PrintWindow(hwnd, dc, 2)                       # PW_RENDERFULLCONTENT
    data = ctypes.string_at(bits, w * h * 4)
    g32.SelectObject(dc, old); g32.DeleteObject(bmp); g32.DeleteDC(dc)
    if not ok:
        return False
    from PySide6.QtGui import QImage
    QImage(data, w, h, w * 4, QImage.Format_RGB32).save(path)
    return True


def run_once(desk, desk_name, exe, folder, env, shot=None):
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
        time.sleep(2.0)
        code = W.DWORD(); k32.GetExitCodeProcess(pi.hProcess, ctypes.byref(code))
        if code.value != 259:
            raise RuntimeError(f"exited with code {code.value:#x}")
        settled = cpu_seconds(pi.hProcess)
        pmc = PMC(); pmc.cb = ctypes.sizeof(pmc)
        psapi.GetProcessMemoryInfo(pi.hProcess, ctypes.byref(pmc), pmc.cb)
        time.sleep(5.0)
        idle = cpu_seconds(pi.hProcess) - settled
        if shot:
            snapshot(desk, pi.dwProcessId, shot)
        return ready * 1000, settled * 1000, pmc.PrivateUsage / 2 ** 20, pmc.WorkingSetSize / 2 ** 20, idle * 1000
    finally:
        k32.TerminateProcess(pi.hProcess, 0); k32.WaitForSingleObject(pi.hProcess, 5000)
        k32.CloseHandle(pi.hProcess); k32.CloseHandle(pi.hThread)


def disk_size(exe):
    """The exe, plus everything beside it when it lives in its own folder (Burrow's dist)."""
    d = os.path.dirname(exe)
    if os.path.basename(d).lower() == "burrow":
        return sum(os.path.getsize(os.path.join(a, f)) for a, _, fs in os.walk(d) for f in fs)
    return os.path.getsize(exe)


apps = [(n, os.path.join(bin_dir, f"burrow-{n.lower()}.exe")) for n in ("Win32", "egui", "Slint")]
apps.append(("Burrow (Rust)", os.path.join(os.environ["LOCALAPPDATA"], "Temp", "bapp", "release", "Burrow.exe")))
apps.append(("Burrow today", os.path.join(root, "dist", "Burrow", "Burrow.exe")))
apps = [(n, e) for n, e in apps if os.path.isfile(e)]
appdata = os.path.join(out, "appdata_protos"); shutil.rmtree(appdata, ignore_errors=True)
os.makedirs(os.path.join(appdata, "Burrow"))
with open(os.path.join(appdata, "Burrow", "settings.json"), "w", encoding="utf-8") as f:
    json.dump({"single_instance": False, "check_updates": False, "run_in_background": False}, f)
folders = [("your user folder", os.path.expanduser("~"))]
big = os.path.join(out, "bigdirs", "n100000")
if os.path.isdir(big):
    folders.append(("100,000 files", big))

for name, exe in apps:
    print(f"{name:13} size on disk {disk_size(exe) / 2 ** 20:6.1f} MB", flush=True)
desk_name = f"burrow-protos-{os.getpid()}"
desk = u32.CreateDesktopW(desk_name, None, None, 0, 0x10000000, None)
results = {}
try:
    for label, folder in folders:
        for name, exe in apps:
            env = dict(os.environ); env.pop("QT_QPA_PLATFORM", None); env["APPDATA"] = appdata
            try:
                shot = os.path.join(shots, name.lower().replace(" ", "").replace("(", "-").replace(")", "") + ".png") if label == folders[0][0] else None
                run_once(desk, desk_name, exe, folder, env, shot)
                runs = [run_once(desk, desk_name, exe, folder, env) for _ in range(5)]
            except Exception as e:
                print(f"{label:18} {name:13}  FAILED: {e}", flush=True); continue
            med = [statistics.median(r[i] for r in runs) for i in range(5)]
            results[f"{label} / {name}"] = med
            print(f"{label:18} {name:13}  ready {med[0]:5.0f} ms   CPU {med[1]:5.0f} ms   private {med[2]:6.1f} MB"
                  f"   working set {med[3]:6.1f} MB   idle CPU (5 s) {med[4]:4.0f} ms", flush=True)
finally:
    u32.CloseDesktop(desk)
json.dump(results, open(os.path.join(out, "protos.json"), "w"), indent=1)
