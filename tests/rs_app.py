# Run from the repo root after app\build.ps1:  .venv\Scripts\python.exe -u tests\rs_app.py
"""The Rust app (app\\, part 8 of core\\PROGRESS.md) on a separate, invisible Windows desktop:
its window never appears on your screen or takes focus. Opens a sandbox folder under
%TEMP%\\burrow-tests, then drives it with keys sent to its window: Enter opens the first
folder, Backspace goes back up (selecting the folder it came from), Alt+Left goes back.
The window title tells where it is. Also times startup and saves a picture of the window
to %TEMP%\\burrow-tests\\rs_app.png."""
import ctypes, os, sys, time, shutil, struct
from ctypes import wintypes as W
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8")
EXE = os.path.join(os.environ["LOCALAPPDATA"], "Temp", "bapp", "release", "Burrow.exe")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
u32 = ctypes.WinDLL("user32", use_last_error=True)
g32 = ctypes.WinDLL("gdi32", use_last_error=True)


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
u32.WaitForInputIdle.argtypes = [W.HANDLE, W.DWORD]
ENUMPROC = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
u32.EnumDesktopWindows.argtypes = [W.HANDLE, ENUMPROC, W.LPARAM]
u32.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.POINTER(W.DWORD)]
u32.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u32.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
u32.PrintWindow.argtypes = [W.HWND, W.HDC, W.UINT]
u32.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u32.IsWindowVisible.argtypes = [W.HWND]
u32.MapVirtualKeyW.argtypes = [W.UINT, W.UINT]
u32.VkKeyScanW.argtypes = [W.WCHAR]
u32.SendMessageTimeoutW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM, W.UINT, W.UINT, ctypes.POINTER(ctypes.c_size_t)]
k32.SetFileAttributesW.argtypes = [W.LPCWSTR, W.DWORD]
g32.CreateCompatibleDC.restype = W.HDC
g32.CreateCompatibleDC.argtypes = [W.HDC]
g32.CreateDIBSection.restype = W.HBITMAP
g32.CreateDIBSection.argtypes = [W.HDC, ctypes.c_void_p, W.UINT, ctypes.POINTER(ctypes.c_void_p), W.HANDLE, W.DWORD]
g32.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]
g32.DeleteObject.argtypes = [W.HGDIOBJ]
g32.DeleteDC.argtypes = [W.HDC]

ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


def window(desk, pid):
    found = []
    def cb(hwnd, _):
        p = W.DWORD(); u32.GetWindowThreadProcessId(hwnd, ctypes.byref(p))
        if p.value == pid and u32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True
    u32.EnumDesktopWindows(desk, ENUMPROC(cb), 0)
    return found[0] if found else None


def title(hwnd):
    b = ctypes.create_unicode_buffer(512); u32.GetWindowTextW(hwnd, b, 512); return b.value


def wait_title(hwnd, want, secs=3.0):
    t0 = time.time()
    while time.time() - t0 < secs:
        if title(hwnd) == want:
            return True
        time.sleep(0.05)
    return False


def key(hwnd, vk, alt=False):
    """A key press posted to the window (no focus or real keyboard needed)."""
    scan = u32.MapVirtualKeyW(vk, 0)
    ext = 1 << 24 if vk in (0x25, 0x26, 0x27, 0x28, 0x21, 0x22, 0x23, 0x24) else 0
    if alt:
        u32.PostMessageW(hwnd, 0x0104, 0x12, 1 | (u32.MapVirtualKeyW(0x12, 0) << 16) | (1 << 29))   # WM_SYSKEYDOWN Alt
        u32.PostMessageW(hwnd, 0x0104, vk, 1 | (scan << 16) | ext | (1 << 29))
        u32.PostMessageW(hwnd, 0x0105, vk, 1 | (scan << 16) | ext | (1 << 29) | (3 << 30))
        u32.PostMessageW(hwnd, 0x0101, 0x12, 1 | (u32.MapVirtualKeyW(0x12, 0) << 16) | (3 << 30))  # WM_KEYUP Alt
    else:
        u32.PostMessageW(hwnd, 0x0100, vk, 1 | (scan << 16) | ext)
        u32.PostMessageW(hwnd, 0x0101, vk, 1 | (scan << 16) | ext | (3 << 30))


def ctrl_key(hwnd, vk):
    scan = u32.MapVirtualKeyW(0x11, 0) << 16
    u32.PostMessageW(hwnd, 0x0100, 0x11, 1 | scan)
    key(hwnd, vk)
    u32.PostMessageW(hwnd, 0x0101, 0x11, 1 | scan | (3 << 30))


def type_text(hwnd, text):
    """Each character as a key press with its WM_CHAR (winit reads the text from the WM_CHAR
    that follows a key-down)."""
    for ch in text:
        vk = u32.VkKeyScanW(ch) & 0xFF
        scan = u32.MapVirtualKeyW(vk, 0) << 16
        u32.PostMessageW(hwnd, 0x0100, vk, 1 | scan)
        u32.PostMessageW(hwnd, 0x0102, ord(ch), 1 | scan)
        u32.PostMessageW(hwnd, 0x0101, vk, 1 | scan | (3 << 30))


def responsive(hwnd, ms=500):
    r = ctypes.c_size_t()
    return bool(u32.SendMessageTimeoutW(hwnd, 0, 0, 0, 0x0002, ms, ctypes.byref(r)))   # WM_NULL, abort if hung


PROBE = os.path.join(out, "rs_app_probe.txt")


def probe():
    try:
        lines = open(PROBE, encoding="utf-8").read().splitlines()
    except OSError:
        return {}
    d = dict(l.split("=", 1) for l in lines if "=" in l)
    return d if d.get("end") == "1" else {}             # half-written: try again


def wait_probe(cond, secs=3.0):
    t0 = time.time()
    while time.time() - t0 < secs:
        p = probe()
        if p and cond(p):
            return p
        time.sleep(0.05)
    return probe()


def go(hwnd, path):
    """F4 selects the address bar; type the path; Enter."""
    key(hwnd, 0x73); time.sleep(0.1)
    type_text(hwnd, path); time.sleep(0.1)
    key(hwnd, 0x0D)


def snapshot(hwnd, path):
    r = W.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    bits = ctypes.c_void_p(); dc = g32.CreateCompatibleDC(None)
    bmp = g32.CreateDIBSection(dc, struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, 0, 0, 0, 0, 0), 0,
                               ctypes.byref(bits), None, 0)
    old = g32.SelectObject(dc, bmp)
    done = u32.PrintWindow(hwnd, dc, 2)
    data = ctypes.string_at(bits, w * h * 4)
    g32.SelectObject(dc, old); g32.DeleteObject(bmp); g32.DeleteDC(dc)
    if done:
        from PySide6.QtGui import QImage
        QImage(data, w, h, w * 4, QImage.Format_RGB32).save(path)
    return bool(done)


if not os.path.isfile(EXE):
    print("SKIP no Burrow.exe (run app\\build.ps1)"); sys.exit(0)

sandbox = os.path.join(out, "rs_app_sandbox")
shutil.rmtree(sandbox, ignore_errors=True)
for d in ("alpha", "beta", "Gamma 10", "Gamma 9"):
    os.makedirs(os.path.join(sandbox, d))
os.makedirs(os.path.join(sandbox, "alpha", "inner"))
for f, data in (("notes.txt", b"hello"), ("photo.jpg", b"x" * 2048), ("report2.pdf", b""), ("report10.pdf", b"")):
    open(os.path.join(sandbox, f), "wb").write(data)

desk_name = f"burrow-rs-{os.getpid()}"
desk = u32.CreateDesktopW(desk_name, None, None, 0, 0x10000000, None)
check("hidden desktop created", bool(desk))
si = STARTUPINFO(); si.cb = ctypes.sizeof(si); si.lpDesktop = desk_name
pi = PROCESS_INFORMATION()
t0 = time.perf_counter()
if os.path.exists(PROBE):
    os.remove(PROBE)
env = dict(os.environ); env["BURROW_PROBE"] = PROBE
block = "".join(f"{k}={v}\0" for k, v in env.items()) + "\0"
created = k32.CreateProcessW(EXE, f'"{EXE}" "{sandbox}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block), os.path.dirname(EXE),
                             ctypes.byref(si), ctypes.byref(pi))
check("started on the hidden desktop", bool(created))
try:
    u32.WaitForInputIdle(pi.hProcess, 10000)
    ready = (time.perf_counter() - t0) * 1000
    hwnd = None
    for _ in range(40):
        hwnd = window(desk, pi.dwProcessId)
        if hwnd:
            break
        time.sleep(0.05)
    check("window open", hwnd is not None, f"(ready for input after {ready:.0f} ms)")
    if hwnd:
        check("title names the folder", wait_title(hwnd, "rs_app_sandbox — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x0D)                                            # Enter: opens "alpha", the first row
        check("Enter opens the first folder (folders first, natural order)", wait_title(hwnd, "alpha — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x08)                                            # Backspace: up
        check("Backspace goes up", wait_title(hwnd, "rs_app_sandbox — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x28); key(hwnd, 0x0D)                           # Down, Enter: "beta"
        check("Down then Enter opens the second folder", wait_title(hwnd, "beta — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x25, alt=True)                                  # Alt+Left: back
        check("Alt+Left goes back", wait_title(hwnd, "rs_app_sandbox — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x27, alt=True)                                  # Alt+Right: forward
        check("Alt+Right goes forward", wait_title(hwnd, "beta — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x08); time.sleep(0.2)
        key(hwnd, 0x0D)                                            # after Up "beta" is selected, Enter reopens it
        check("after going up, the folder it came from is selected", wait_title(hwnd, "beta — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox and p["current"] == "beta")
        check("probe: back in the sandbox with beta selected", p.get("current") == "beta", str(p.get("folder")))
        check("probe: 8 items in natural order", p.get("names") == "alpha|beta|Gamma 9|Gamma 10|notes.txt|photo.jpg|report2.pdf|report10.pdf", p.get("names"))

        # the folder is watched: changes made elsewhere show up, the selection stays
        open(os.path.join(sandbox, "added.txt"), "w").write("new")
        p = wait_probe(lambda p: "added.txt" in p["names"].split("|"))
        check("a file added elsewhere appears", "added.txt" in p.get("names", "").split("|"), p.get("names"))
        check("...and the selection stays on beta", p.get("current") == "beta", p.get("current"))
        os.remove(os.path.join(sandbox, "photo.jpg"))
        p = wait_probe(lambda p: "photo.jpg" not in p["names"].split("|"))
        check("a file deleted elsewhere goes away", "photo.jpg" not in p.get("names", "").split("|"), p.get("names"))
        os.makedirs(os.path.join(sandbox, "delta"))
        p = wait_probe(lambda p: "delta" in p["names"].split("|"))
        check("a folder made elsewhere appears among the folders", p.get("names", "").startswith("alpha|beta|delta|"), p.get("names"))

        # hidden files
        secret = os.path.join(sandbox, "secret.txt")
        open(secret, "w").write("s"); k32.SetFileAttributesW(secret, 0x2)
        time.sleep(0.6)
        check("a hidden file isn't listed", "secret.txt" not in probe().get("names", "").split("|"))
        ctrl_key(hwnd, ord("H"))
        p = wait_probe(lambda p: "secret.txt" in p["names"].split("|"))
        check("Ctrl+H shows hidden files", "secret.txt" in p.get("names", "").split("|") and p.get("hidden") == "1", p.get("hidden"))
        ctrl_key(hwnd, ord("H"))
        p = wait_probe(lambda p: "secret.txt" not in p["names"].split("|"))
        check("Ctrl+H again hides them", "secret.txt" not in p.get("names", "").split("|") and p.get("hidden") == "0")

        # a folder that never answers
        go(hwnd, r"\\192.0.2.1\share")
        time.sleep(0.5)
        check("the window keeps answering while a folder hangs", responsive(hwnd), "")
        # Windows may hang on the share for many seconds, or (if it already knows it's
        # unreachable) fail at once: either is fine, so long as the window never waits
        p = wait_probe(lambda p: p["loading"] == "1" or p["status"].startswith("Can't "), 1.5)
        check("...and the list says it's loading (or the share failed quickly)",
              p.get("loading") == "1" or p.get("status", "").startswith("Can't "),
              "(loading)" if p.get("loading") == "1" else repr(p.get("status")))
        alpha = os.path.join(sandbox, "alpha")
        go(hwnd, alpha)
        p = wait_probe(lambda p: p["folder"] == alpha)
        check("opening another folder meanwhile wins", p.get("folder") == alpha and p.get("loading") == "0", str(p.get("folder")))
        check("...showing its contents", p.get("names") == "inner", p.get("names"))
        check("...and its title", wait_title(hwnd, "alpha — Burrow"), repr(title(hwnd)))

        # the open folder is deleted
        inner = os.path.join(alpha, "inner")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == inner)
        check("Enter opens alpha's inner folder", p.get("folder") == inner, str(p.get("folder")))
        shutil.rmtree(inner)
        p = wait_probe(lambda p: p["folder"] == alpha, 4.0)
        check("a folder deleted while open moves the window to its parent", p.get("folder") == alpha, str(p.get("folder")))
        check("the hung folder never took over", probe().get("folder") == alpha and title(hwnd) == "alpha — Burrow", repr(title(hwnd)))
        pic = os.path.join(out, "rs_app.png")
        check("picture of the window saved", snapshot(hwnd, pic), pic)
    code = W.DWORD(); k32.GetExitCodeProcess(pi.hProcess, ctypes.byref(code))
    check("still running", code.value == 259, f"(exit code {code.value:#x})")
finally:
    k32.TerminateProcess(pi.hProcess, 0); k32.WaitForSingleObject(pi.hProcess, 5000)
    k32.CloseHandle(pi.hProcess); k32.CloseHandle(pi.hThread); u32.CloseDesktop(desk)
print("ALL OK" if ok else "SOME FAILED")
