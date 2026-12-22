# Run from the repo root after app\build.ps1:  .venv\Scripts\python.exe -u tests\rs_app.py
"""The Rust app (app\\, part 8 of core\\PROGRESS.md) on a separate, invisible Windows desktop:
its window never appears on your screen or takes focus. Opens a sandbox folder under
%TEMP%\\burrow-tests, then drives it with keys sent to its window: Enter opens the first
folder, Backspace goes back up (selecting the folder it came from), Alt+Left goes back.
The window title tells where it is. Also times startup and saves a picture of the window
to %TEMP%\\burrow-tests\\rs_app.png."""
import ctypes, os, sys, time, shutil, struct, random, json, zipfile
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
u32.GetClassNameW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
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
        if p.value == pid and u32.IsWindowVisible(hwnd) and win_class(hwnd) == "Window Class":   # (not winit's own)
            found.append(hwnd)
        return True
    u32.EnumDesktopWindows(desk, ENUMPROC(cb), 0)
    return found[0] if found else None


def win_class(hwnd):
    b = ctypes.create_unicode_buffer(256); u32.GetClassNameW(hwnd, b, 256); return b.value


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
    sh = u32.MapVirtualKeyW(0x10, 0) << 16
    for ch in text:
        code = u32.VkKeyScanW(ch)
        vk, shift = code & 0xFF, bool(code & 0x100)             # ":" is Shift+";" and so on
        scan = u32.MapVirtualKeyW(vk, 0) << 16
        if shift:
            u32.PostMessageW(hwnd, 0x0100, 0x10, 1 | sh)
        u32.PostMessageW(hwnd, 0x0100, vk, 1 | scan)
        u32.PostMessageW(hwnd, 0x0102, ord(ch), 1 | scan)
        u32.PostMessageW(hwnd, 0x0101, vk, 1 | scan | (3 << 30))
        if shift:
            u32.PostMessageW(hwnd, 0x0101, 0x10, 1 | sh | (3 << 30))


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
    """F4 selects the address bar; type the path (again if a posted key went missing); Enter."""
    for _ in range(3):
        key(hwnd, 0x73)
        if wait_probe(lambda p: p["address_editing"] == "1", 2).get("address_editing") != "1":
            continue
        ctrl_key(hwnd, ord("A"))
        type_text(hwnd, path)
        if wait_probe(lambda p: p["address"] == path, 2).get("address") == path:
            break
    key(hwnd, 0x0D)


u32.GetDpiForWindow.argtypes = [W.HWND]
u32.GetClientRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
# the list's layout (logical px, as in app/ui/main.slint): sidebar 230 + 1, tabs 38, command bar 40,
# nav bar 44 + 1, column headers 28, rows 28 high; the Size/Type/Date columns are 90/170/140 wide
LIST_X, LIST_Y, ROW_H = 231, 151, 28
# the command bar's Sort button (its middle), and the nav bar's middle
SORT_X, BAR_Y, NAV_Y = 231 + 360, 38 + 6 + 16, 38 + 40 + 4 + 16
# tabs: 8 px in, 220 wide (while a few fit) with 2 px between, 32 high from 6 px down
TAB_X, TAB_W, TAB_Y = 239, 222, 22


def tab_xy(hwnd, i):
    return int((TAB_X + i * TAB_W + 110) * scale(hwnd)), int(TAB_Y * scale(hwnd))


def names_of(p):
    return p.get("names", "").split("|") if p.get("names") else []


def select(hwnd, name):
    """Clicks the row called `name`."""
    p = probe()
    click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index(name)))
    return wait_probe(lambda p: p["selected"] == name)


def clip_text():
    try:
        return open(CLIP, encoding="utf-8").read()
    except OSError:
        return ""


def middle_click(hwnd, x, y):
    mouse(hwnd, 0x0200, x, y)
    mouse(hwnd, 0x0207, x, y, 0x10)
    mouse(hwnd, 0x0208, x, y)


def ctrl_shift_key(hwnd, vk):
    c, sh = u32.MapVirtualKeyW(0x11, 0) << 16, u32.MapVirtualKeyW(0x10, 0) << 16
    u32.PostMessageW(hwnd, 0x0100, 0x11, 1 | c)
    u32.PostMessageW(hwnd, 0x0100, 0x10, 1 | sh)
    key(hwnd, vk)
    u32.PostMessageW(hwnd, 0x0101, 0x10, 1 | sh | (3 << 30))
    u32.PostMessageW(hwnd, 0x0101, 0x11, 1 | c | (3 << 30))


def scale(hwnd):
    """The app's own scale (it opens 1200 logical px wide); on an invisible desktop it can
    differ from the screen's DPI."""
    r = W.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r))
    return r.right / 1200


def row_y(hwnd, i):
    return int((LIST_Y + i * ROW_H + ROW_H / 2) * scale(hwnd))


def name_x(hwnd):
    return int((LIST_X + 4 + 8 + 16 + 8 + 6) * scale(hwnd))      # on a name's first letters


def beside_x(hwnd):
    r = W.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r))
    return r.right - int((140 + 85) * scale(hwnd))                # in the Type column


def mouse(hwnd, msg, x, y, flags=0):
    u32.PostMessageW(hwnd, msg, flags, (y << 16) | (x & 0xFFFF))


def click(hwnd, x, y, ctrl=False, shift=False):
    mods = (8 if ctrl else 0) | (4 if shift else 0)
    for vk, on in ((0x11, ctrl), (0x10, shift)):
        if on:
            u32.PostMessageW(hwnd, 0x0100, vk, 1 | (u32.MapVirtualKeyW(vk, 0) << 16))
    mouse(hwnd, 0x0200, x, y, mods)
    mouse(hwnd, 0x0201, x, y, mods | 1)
    mouse(hwnd, 0x0202, x, y, mods)
    for vk, on in ((0x11, ctrl), (0x10, shift)):
        if on:
            u32.PostMessageW(hwnd, 0x0101, vk, 1 | (u32.MapVirtualKeyW(vk, 0) << 16) | (3 << 30))


def drag(hwnd, x0, y0, x1, y1):
    mouse(hwnd, 0x0200, x0, y0)
    mouse(hwnd, 0x0201, x0, y0, 1)
    for k in range(1, 9):
        mouse(hwnd, 0x0200, x0 + (x1 - x0) * k // 8, y0 + (y1 - y0) * k // 8, 1)
        time.sleep(0.02)
    mouse(hwnd, 0x0202, x1, y1)


def ctrl_wheel(hwnd, x, y, notches):
    """Ctrl+wheel at a client point (+: away from you)."""
    c = u32.MapVirtualKeyW(0x11, 0) << 16
    pt = W.POINT(x, y); u32.ClientToScreen(hwnd, ctypes.byref(pt))
    u32.PostMessageW(hwnd, 0x0100, 0x11, 1 | c)
    mouse(hwnd, 0x0200, x, y, 8)
    for _ in range(abs(notches)):                                      # one message a notch, as a wheel sends
        u32.PostMessageW(hwnd, 0x020A, ((120 if notches > 0 else -120) & 0xFFFF) << 16 | 8, (pt.y << 16) | (pt.x & 0xFFFF))
    u32.PostMessageW(hwnd, 0x0101, 0x11, 1 | c | (3 << 30))


def tiles_of(p):
    """name -> (x, y, w, h) of the tiles in the probe."""
    out = {}
    for part in p.get("tile_rects", "").split("|"):
        if ":" in part:
            name, r = part.rsplit(":", 1)
            out[name] = tuple(int(v) for v in r.split(","))
    return out


def shift_key(hwnd, vk):
    scan = u32.MapVirtualKeyW(0x10, 0) << 16
    u32.PostMessageW(hwnd, 0x0100, 0x10, 1 | scan)
    key(hwnd, vk)
    u32.PostMessageW(hwnd, 0x0101, 0x10, 1 | scan | (3 << 30))


def right_click(hwnd, x, y):
    mouse(hwnd, 0x0200, x, y)
    mouse(hwnd, 0x0204, x, y, 2)                                       # WM_RBUTTONDOWN
    mouse(hwnd, 0x0205, x, y)                                          # WM_RBUTTONUP


def snapshot(hwnd, path):
    # this script doesn't follow the display's scaling, so Windows would give it a shrunk
    # rectangle (and the picture would miss the right part): this thread follows it for now
    u32.SetThreadDpiAwarenessContext.restype = ctypes.c_void_p
    u32.SetThreadDpiAwarenessContext.argtypes = [ctypes.c_void_p]
    before = u32.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))   # per-monitor aware (v2)
    try:
        return _snapshot(hwnd, path)
    finally:
        u32.SetThreadDpiAwarenessContext(ctypes.c_void_p(before))


def _snapshot(hwnd, path):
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
def _writable_again(fn, path, _exc):
    os.chmod(path, 0o777)        # a colored folder is Read-only (desktop.ini needs it); clear it, try again
    fn(path)
if os.path.isdir(sandbox):
    for root, dirs, _files in os.walk(sandbox):
        for d in dirs:
            os.chmod(os.path.join(root, d), 0o777)
shutil.rmtree(sandbox, onerror=_writable_again)
for d in ("alpha", "beta", "Gamma 10", "Gamma 9"):
    os.makedirs(os.path.join(sandbox, d))
os.makedirs(os.path.join(sandbox, "alpha", "inner"))
for f, data in (("notes.txt", b"hello"), ("photo.jpg", b"x" * 2048), ("report2.pdf", b""), ("report10.pdf", b"")):
    open(os.path.join(sandbox, f), "wb").write(data)

# its own settings (never yours): a few the app must leave alone, and the folder new tabs open
appdata = os.path.join(out, "rs_app_appdata")
shutil.rmtree(appdata, ignore_errors=True)
settings_file = os.path.join(appdata, "Burrow", "settings.json")
os.makedirs(os.path.dirname(settings_file))
beta = os.path.join(sandbox, "beta")
alpha = os.path.join(sandbox, "alpha")
json.dump({"theme": "dark", "new_tab_path": beta, "use_teracopy": False, "session_tabs": [sandbox + '\\' + "nowhere"],
           "recent_servers": ["\\\\testpc", "not a server"], "check_updates": False, "preview_pane": False}, open(settings_file, "w"))   # never GitHub
# folder sizes Everything gave last time (as the Python app keeps them): shown at once
json.dump({sandbox.lower(): {alpha.lower(): 123456}}, open(os.path.join(appdata, "Burrow", "sizes.json"), "w"))

# a network location (as Explorer's "Add a network location" makes it: a folder holding
# target.lnk) pointing at a share that doesn't exist: listed, never waited on
def share_link(share):
    name = share.encode() + b"\0"
    net = struct.pack("<5I", 0x14 + len(name), 0, 0x14, 0, 0x20000) + name
    head = 0x1C
    info = struct.pack("<7I", head + len(net) + 1, head, 2, 0, 0, head, head + len(net)) + net + b"\0"
    hdr = bytearray(0x4C); hdr[0] = 0x4C; hdr[0x14] = 2
    return bytes(hdr) + info
NET_LOC, NET_SHARE = "Test NAS media", "\\\\burrow-test-nas\\media"
loc_dir = os.path.join(appdata, "Microsoft", "Windows", "Network Shortcuts", NET_LOC)
os.makedirs(loc_dir, exist_ok=True)
open(os.path.join(loc_dir, "target.lnk"), "wb").write(share_link(NET_SHARE))
# the drives you map, as Windows remembers them (yours: read, never changed)
import winreg
try:
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Network") as nk:
        MAPPED = [winreg.EnumKey(nk, i).upper() for i in range(winreg.QueryInfoKey(nk)[0])]
except OSError:
    MAPPED = []

desk_name = f"burrow-rs-{os.getpid()}"
desk = u32.CreateDesktopW(desk_name, None, None, 0, 0x10000000, None)
check("hidden desktop created", bool(desk))
si = STARTUPINFO(); si.cb = ctypes.sizeof(si); si.lpDesktop = desk_name
pi = PROCESS_INFORMATION()
t0 = time.perf_counter()
if os.path.exists(PROBE):
    os.remove(PROBE)
# its own clipboard too: the real one is shared with your desktop, even from an invisible one
CLIP = os.path.join(out, "rs_app_clipboard.txt")
if os.path.exists(CLIP):
    os.remove(CLIP)
env = dict(os.environ); env["BURROW_PROBE"] = PROBE; env["APPDATA"] = appdata; env["BURROW_TEST_CLIPBOARD"] = CLIP
# a registry file and a Recycle Bin of the tests' own: yours are never read or touched
HIVE = os.path.join(out, "rs_app_hive.dat"); BIN = os.path.join(out, "rs_app_bin")
for f in (HIVE, HIVE + ".LOG1", HIVE + ".LOG2"):
    if os.path.exists(f):
        os.remove(f)
shutil.rmtree(BIN, ignore_errors=True)
env["BURROW_TEST_HIVE"] = HIVE; env["BURROW_TEST_RECYCLE"] = BIN
QA_LOG = os.path.join(out, "rs_app_qa.log")                       # Quick Access: what would be pinned (yours never is)
if os.path.exists(QA_LOG):
    os.remove(QA_LOG)
env["BURROW_QA_LOG"] = QA_LOG


def qa_lines(want, secs=6.0):
    t0 = time.time()
    lines = []
    while time.time() - t0 < secs:
        try:
            lines = open(QA_LOG, encoding="utf-8").read().splitlines()
        except OSError:
            lines = []
        if want in lines:
            break
        time.sleep(0.1)
    return lines
block = "".join(f"{k}={v}\0" for k, v in env.items()) + "\0"
created = k32.CreateProcessW(EXE, f'"{EXE}" "{sandbox}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block), os.path.dirname(EXE),
                             ctypes.byref(si), ctypes.byref(pi))
check("started on the hidden desktop", bool(created))
started = [pi]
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
        p = wait_probe(lambda p: p["dir_sizes"] == "alpha:123456")
        check("a folder's size remembered from Everything shows", p.get("dir_sizes") == "alpha:123456" and p.get("sizes", "").startswith("121 KB||"), f"{p.get('dir_sizes')} / {p.get('sizes')}")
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
        # a new address each run, so Windows can't already know it's unreachable
        go(hwnd, r'\\192.0.2.' + str(random.randint(1, 254)) + r'\share' + str(os.getpid()))
        time.sleep(0.5)
        check("the window keeps answering while a folder hangs", responsive(hwnd), "")
        # Windows may hang on the share for many seconds, or (if it already knows it's
        # unreachable) fail at once: either is fine, so long as the window never waits
        p = wait_probe(lambda p: p["loading"] == "1" or p["status"].startswith("Can't "), 1.5)
        check("...and the list says it's loading (or the share failed quickly)",
              p.get("loading") == "1" or p.get("status", "").startswith("Can't "),
              "(loading)" if p.get("loading") == "1" else repr(p.get("status")))
        # Backspace (up) while the share hangs: going up must win, and the share mustn't
        # take over when it finally answers or fails
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == out)
        check("going somewhere else meanwhile wins", p.get("folder") == out and p.get("loading") == "0", str(p.get("folder")))
        check("...with the folder it came from selected", p.get("current") == "rs_app_sandbox", p.get("current"))
        check("...and its title", wait_title(hwnd, "burrow-tests — Burrow"), repr(title(hwnd)))
        key(hwnd, 0x0D)                                                # back into the sandbox
        p = wait_probe(lambda p: p["folder"] == sandbox)
        alpha = os.path.join(sandbox, "alpha")
        key(hwnd, 0x24); key(hwnd, 0x0D)                               # Home, Enter: alpha
        p = wait_probe(lambda p: p["folder"] == alpha)
        check("...then into alpha", p.get("folder") == alpha and p.get("names") == "inner", p.get("names"))

        # the open folder is deleted
        inner = os.path.join(alpha, "inner")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == inner)
        check("Enter opens alpha's inner folder", p.get("folder") == inner, str(p.get("folder")))
        shutil.rmtree(inner)
        p = wait_probe(lambda p: p["folder"] == alpha, 4.0)
        check("a folder deleted while open moves the window to its parent", p.get("folder") == alpha, str(p.get("folder")))
        check("the hung share never took over", probe().get("folder") == alpha and title(hwnd) == "alpha — Burrow", repr(title(hwnd)))
        # ----- selection, type to filter, status bar (part 8.3)
        key(hwnd, 0x08)                                                # up from alpha
        rows = "alpha|beta|delta|Gamma 9|Gamma 10|added.txt|notes.txt|report2.pdf|report10.pdf"
        p = wait_probe(lambda p: p["folder"] == sandbox and p["names"] == rows)
        check("back in the sandbox: 9 rows", p.get("names") == rows, p.get("names"))
        check("alpha (where it came from) is selected", p.get("selected") == "alpha", p.get("selected"))
        check("status counts the items", p.get("status", "").startswith("9 items") and "1 selected" in p.get("status", ""), repr(p.get("status")))
        check("status shows the drive's free space", " free of " in p.get("status_right", ""), repr(p.get("status_right")))
        nx, bx = name_x(hwnd), beside_x(hwnd)
        click(hwnd, nx, row_y(hwnd, 6))
        p = wait_probe(lambda p: p["selected"] == "notes.txt")
        check("a click on a name selects it", p.get("selected") == "notes.txt" and p.get("current") == "notes.txt", p.get("selected"))
        click(hwnd, nx, row_y(hwnd, 8), ctrl=True)
        p = wait_probe(lambda p: p["selected"] == "notes.txt|report10.pdf")
        check("Ctrl+click adds one", p.get("selected") == "notes.txt|report10.pdf", p.get("selected"))
        check("...and the status bar says how many and how big", "2 selected · 5 B" in p.get("status", ""), repr(p.get("status")))
        click(hwnd, nx, row_y(hwnd, 6), ctrl=True)
        p = wait_probe(lambda p: p["selected"] == "report10.pdf")
        check("Ctrl+click on a selected one removes it", p.get("selected") == "report10.pdf", p.get("selected"))
        click(hwnd, nx, row_y(hwnd, 8), ctrl=True)                    # report10 again: the anchor
        click(hwnd, nx, row_y(hwnd, 5), shift=True)
        p = wait_probe(lambda p: p["selected"] == "added.txt|notes.txt|report2.pdf|report10.pdf")
        check("Shift+click selects the range from the last click", p.get("selected") == "added.txt|notes.txt|report2.pdf|report10.pdf", p.get("selected"))
        click(hwnd, bx, row_y(hwnd, 1))
        p = wait_probe(lambda p: p["selected"] == "beta")
        check("a click beside a name selects that row", p.get("selected") == "beta", p.get("selected"))
        click(hwnd, bx, row_y(hwnd, 14))
        p = wait_probe(lambda p: p["selected"] == "")
        check("a click on empty space below the rows clears the selection", p.get("selected") == "", p.get("selected"))
        drag(hwnd, bx, row_y(hwnd, 2) - 6, bx - 120, row_y(hwnd, 5) + 4)
        p = wait_probe(lambda p: p["selected"] == "delta|Gamma 9|Gamma 10|added.txt")
        check("dragging a box from beside the names selects the rows it crosses", p.get("selected") == "delta|Gamma 9|Gamma 10|added.txt", p.get("selected"))
        drag(hwnd, nx, row_y(hwnd, 7), nx, row_y(hwnd, 8))
        p = wait_probe(lambda p: p["selected"] == "report2.pdf", 1.0)
        check("dragging from a name draws no box (it selects that name)", p.get("selected") == "report2.pdf", p.get("selected"))
        key(hwnd, 0x24)                                                # Home
        shift_key(hwnd, 0x28); shift_key(hwnd, 0x28)                   # Shift+Down twice
        p = wait_probe(lambda p: p["selected"] == "alpha|beta|delta")
        check("Shift+Down extends the selection", p.get("selected") == "alpha|beta|delta" and p.get("current") == "delta", p.get("selected"))
        ctrl_key(hwnd, ord("A"))
        p = wait_probe(lambda p: p["selected"] == rows)
        check("Ctrl+A selects everything", p.get("selected") == rows and "9 selected" in p.get("status", ""), repr(p.get("status")))

        type_text(hwnd, "rep")
        p = wait_probe(lambda p: p["filter"] == "rep" and p["names"] == "report2.pdf|report10.pdf")
        check("typing filters the list by name", p.get("names") == "report2.pdf|report10.pdf", p.get("names"))
        check("...the first match is selected", p.get("selected") == "report2.pdf", p.get("selected"))
        check("...and the status bar says it's filtered", p.get("status", "").startswith("2 of 9 items (filtered)"), repr(p.get("status")))
        type_text(hwnd, "ort1")
        p = wait_probe(lambda p: p["names"] == "report10.pdf")
        check("more letters narrow it down", p.get("names") == "report10.pdf" and p.get("filter") == "report1", p.get("filter"))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["filter"] == "report")
        check("Backspace removes a letter (and doesn't go up)", p.get("filter") == "report" and p.get("folder") == sandbox and p.get("names") == "report2.pdf|report10.pdf", p.get("names"))
        check("...keeping the current row", p.get("current") == "report10.pdf", p.get("current"))
        type_text(hwnd, "zzz")
        p = wait_probe(lambda p: p["filter"] == "reportzzz")
        check("a filter nothing matches leaves the list empty", p.get("items") == "0", p.get("items"))
        key(hwnd, 0x1B)                                                # Esc
        p = wait_probe(lambda p: p["filter"] == "" and p["names"] == rows)
        check("Esc clears the filter", p.get("filter") == "" and p.get("names") == rows, p.get("names"))
        type_text(hwnd, "gam")
        p = wait_probe(lambda p: p["filter"] == "gam")
        key(hwnd, 0x28); key(hwnd, 0x0D)                               # Down, Enter: "Gamma 10"
        gamma = os.path.join(sandbox, "Gamma 10")
        p = wait_probe(lambda p: p["folder"] == gamma)
        check("Enter in a filtered list opens the chosen folder", p.get("folder") == gamma, str(p.get("folder")))
        check("...and the filter doesn't follow into it", p.get("filter") == "", repr(p.get("filter")))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox)
        y1 = row_y(hwnd, 1)
        for msg, flags in ((0x0200, 0), (0x0201, 1), (0x0202, 0), (0x0201, 1), (0x0202, 0)):
            mouse(hwnd, msg, nx, y1, flags)                            # (Slint clicks where the mouse last moved)
            time.sleep(0.04)
        p = wait_probe(lambda p: p["folder"] == os.path.join(sandbox, "beta"))
        check("a double-click opens a folder", p.get("folder") == os.path.join(sandbox, "beta"), str(p.get("folder")))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox)

        # ----- tabs (part 8.4)
        open(os.path.join(alpha, "in alpha.txt"), "wb").close()        # (its "inner" was deleted above)
        check("one tab at start: the folder given (not last time's)", p.get("tabs") == sandbox and p.get("active") == "0", p.get("tabs"))
        type_text(hwnd, "rep")
        p = wait_probe(lambda p: p["filter"] == "rep")
        click(hwnd, nx, row_y(hwnd, 1))
        p = wait_probe(lambda p: p["selected"] == "report10.pdf")
        ctrl_key(hwnd, 0x54)                                           # Ctrl+T
        p = wait_probe(lambda p: p["active"] == "1" and p["folder"] == beta)
        check("Ctrl+T opens a tab at the new-tab folder", p.get("tabs") == f"{sandbox}|{beta}" and p.get("folder") == beta, p.get("tabs"))
        check("...with no filter of its own", p.get("filter") == "", repr(p.get("filter")))
        ctrl_key(hwnd, 0x09)                                           # Ctrl+Tab
        p = wait_probe(lambda p: p["active"] == "0" and p["folder"] == sandbox)
        check("Ctrl+Tab goes back to the first tab", p.get("active") == "0" and p.get("folder") == sandbox, p.get("tabs"))
        check("...its filter and selection as they were", p.get("filter") == "rep" and p.get("selected") == "report10.pdf", f"{p.get('filter')} / {p.get('selected')}")
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["filter"] == "")
        middle_click(hwnd, nx, row_y(hwnd, 0))                         # "alpha"
        p = wait_probe(lambda p: p["tabs"].count("|") == 2)
        check("middle-click on a folder opens it in a tab behind this one", p.get("tabs") == f"{sandbox}|{alpha}|{beta}" and p.get("active") == "0" and p.get("folder") == sandbox, p.get("tabs"))
        click(hwnd, *tab_xy(hwnd, 1))
        p = wait_probe(lambda p: p["folder"] == alpha)
        check("clicking a tab shows it (its folder read only now)", p.get("active") == "1" and p.get("names") == "in alpha.txt", p.get("names"))
        ctrl_key(hwnd, 0x57)                                           # Ctrl+W
        p = wait_probe(lambda p: p["tabs"].count("|") == 1)
        check("Ctrl+W closes it; the tab to its right shows", p.get("tabs") == f"{sandbox}|{beta}" and p.get("active") == "1" and p.get("folder") == beta, p.get("tabs"))
        ctrl_shift_key(hwnd, 0x54)                                     # Ctrl+Shift+T
        p = wait_probe(lambda p: p["tabs"].count("|") == 2 and p["folder"] == alpha)
        check("Ctrl+Shift+T reopens it", p.get("tabs") == f"{sandbox}|{beta}|{alpha}" and p.get("active") == "2" and p.get("folder") == alpha, p.get("tabs"))
        middle_click(hwnd, *tab_xy(hwnd, 1))
        p = wait_probe(lambda p: p["tabs"].count("|") == 1)
        check("middle-click on a tab closes it", p.get("tabs") == f"{sandbox}|{alpha}" and p.get("active") == "1" and p.get("folder") == alpha, p.get("tabs"))
        ctrl_shift_key(hwnd, 0x09)                                     # Ctrl+Shift+Tab
        p = wait_probe(lambda p: p["active"] == "0" and p["folder"] == sandbox)
        check("Ctrl+Shift+Tab goes to the tab before", p.get("active") == "0" and p.get("folder") == sandbox, p.get("active"))
        go(hwnd, beta)
        p = wait_probe(lambda p: p["folder"] == beta)
        key(hwnd, 0x25, alt=True)                                      # Alt+Left: back
        p = wait_probe(lambda p: p["folder"] == sandbox)
        check("each tab keeps its own history", p.get("folder") == sandbox and p.get("tabs") == f"{sandbox}|{alpha}", p.get("tabs"))

        # ----- files (part 8.5)
        notes, delta = os.path.join(sandbox, "notes.txt"), os.path.join(sandbox, "delta")
        select(hwnd, "notes.txt")
        ctrl_key(hwnd, 0x43)                                           # Ctrl+C
        p = wait_probe(lambda p: p["status"].startswith("Copied"))
        check("Ctrl+C puts the file on the clipboard", clip_text() == f"copy\n{notes}" and p.get("status") == "Copied 1 item", repr(clip_text()))
        ctrl_key(hwnd, 0x56)                                           # Ctrl+V
        p = wait_probe(lambda p: "notes - Copy.txt" in names_of(p))
        check("Ctrl+V in the same folder makes “notes - Copy.txt”", "notes - Copy.txt" in names_of(p) and
              open(os.path.join(sandbox, "notes - Copy.txt"), "rb").read() == b"hello", p.get("names"))
        select(hwnd, "beta"); key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == beta)
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: "notes.txt" in names_of(p))
        check("pasting into another folder copies it there", names_of(p) == ["notes.txt"], p.get("names"))
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: p["dialog"] != "")
        check("pasting it again asks: Replace, Skip or Keep both", p.get("dialog") == "Replace or skip|1 item with the same name already exists in “beta”.|Replace,Skip these,Keep both,Cancel", p.get("dialog"))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_dialog.png"))
        key(hwnd, 0x0D)                                                # Enter: Keep both (the default)
        p = wait_probe(lambda p: "notes (2).txt" in names_of(p))
        check("Keep both makes “notes (2).txt”", sorted(names_of(p)) == ["notes (2).txt", "notes.txt"], p.get("names"))
        open(notes, "w").write("hello again")
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: p["dialog"] != "")
        key(hwnd, 0x25); key(hwnd, 0x25); key(hwnd, 0x0D)              # Left, Left: Replace
        t0 = time.time()
        def text_of(path):
            try:
                return open(path).read()
            except OSError:
                return None                                            # still being written
        while time.time() - t0 < 3 and text_of(os.path.join(beta, "notes.txt")) != "hello again":
            time.sleep(0.05)
        p = wait_probe(lambda p: p["dialog"] == "")
        check("Replace replaces it", text_of(os.path.join(beta, "notes.txt")) == "hello again" and len(names_of(p)) == 2, p.get("names"))
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: p["dialog"] != "")
        key(hwnd, 0x1B)                                                # Esc: Cancel
        p = wait_probe(lambda p: p["dialog"] == "")
        time.sleep(0.4)
        p = probe()
        check("Esc cancels (nothing copied)", p.get("dialog") == "" and len(names_of(p)) == 2, p.get("names"))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox)
        select(hwnd, "notes - Copy.txt")
        ctrl_key(hwnd, 0x58)                                           # Ctrl+X
        p = wait_probe(lambda p: "cut" in p["status"])
        check("Ctrl+X marks it to be moved", clip_text().startswith("cut\n"), repr(clip_text()))
        check("...drawn faded, with a note", p.get("dim_rows") == "notes - Copy.txt" and p.get("status") == "1 item cut — Ctrl+V to paste, Esc to cancel",
              f"{p.get('dim_rows')} / {p.get('status')}")
        select(hwnd, "delta"); key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == delta)
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: "notes - Copy.txt" in names_of(p))
        check("cut and paste moves it", "notes - Copy.txt" in names_of(p) and not os.path.exists(os.path.join(sandbox, "notes - Copy.txt")), p.get("names"))
        check("...and empties the clipboard", clip_text() == "", repr(clip_text()))
        check("...and nothing's faded any more", p.get("cut") == "0" and p.get("dim_rows") == "", f"{p.get('cut')} {p.get('dim_rows')}")
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox)
        select(hwnd, "notes.txt")
        ctrl_key(hwnd, 0x58)
        wait_probe(lambda p: p["cut"] == "1")
        key(hwnd, 0x1B)                                                # Esc: not cut after all
        p = wait_probe(lambda p: p["cut"] == "0")
        check("Esc cancels a cut", p.get("cut") == "0" and p.get("dim_rows") == "" and clip_text() == "" and p.get("status") == "Cut cancelled",
              f"{p.get('dim_rows')} {clip_text()!r} {p.get('status')}")
        select(hwnd, "added.txt")
        key(hwnd, 0x71)                                                # F2
        p = wait_probe(lambda p: p["editing"] == "added.txt")
        check("F2 renames in place", p.get("editing") == "added.txt", p.get("editing"))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_rename.png"))
        type_text(hwnd, "renamed")                                     # replaces "added" (the extension stays)
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: "renamed.txt" in names_of(p))
        check("typing a name and Enter renames it (the extension kept)", "renamed.txt" in names_of(p) and "added.txt" not in names_of(p), p.get("names"))
        check("...and it stays selected", p.get("selected") == "renamed.txt" and p.get("editing") == "", p.get("selected"))
        key(hwnd, 0x71)
        p = wait_probe(lambda p: p["editing"] == "renamed.txt")
        type_text(hwnd, "zzz")
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["editing"] == "")
        time.sleep(0.3)
        p = probe()
        check("Esc leaves the name as it was", "renamed.txt" in names_of(p) and "zzz.txt" not in names_of(p), p.get("names"))
        ctrl_shift_key(hwnd, 0x4E)                                     # Ctrl+Shift+N
        p = wait_probe(lambda p: p["editing"] == "New folder")
        check("Ctrl+Shift+N makes a folder and starts renaming it", os.path.isdir(os.path.join(sandbox, "New folder")) and p.get("editing") == "New folder", p.get("editing"))
        type_text(hwnd, "made")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: "made" in names_of(p))
        made = os.path.join(sandbox, "made")
        check("...named as typed", os.path.isdir(made) and p.get("selected") == "made", p.get("names"))
        key(hwnd, 0x2E)                                                # Delete
        p = wait_probe(lambda p: p["dialog"] != "")
        check("Delete asks first", p.get("dialog") == "Delete|Move “made” to the Recycle Bin?|Delete,Cancel", p.get("dialog"))
        key(hwnd, 0x1B)                                                # (nothing goes to your Recycle Bin)
        p = wait_probe(lambda p: p["dialog"] == "")
        check("...and Esc keeps it", os.path.isdir(made), p.get("dialog"))
        shift_key(hwnd, 0x2E)                                          # Shift+Delete
        p = wait_probe(lambda p: p["dialog"] != "")
        check("Shift+Delete asks, Cancel first", p.get("dialog") == "Delete permanently|Permanently delete “made”?|Delete,Cancel", p.get("dialog"))
        key(hwnd, 0x25); key(hwnd, 0x0D)                               # Left: Delete
        p = wait_probe(lambda p: "made" not in names_of(p))
        check("...and deletes it for good", not os.path.exists(made) and "made" not in names_of(p), p.get("names"))
        big = os.path.join(out, "rs_app_big.bin")
        with open(big, "wb") as f:
            f.write(os.urandom(1 << 20) * 192)                           # 192 MB: long enough to see the pill
        open(CLIP, "w", encoding="utf-8").write(f"copy\n{big}\n{os.path.join(out, 'no such file.txt')}")
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: p["dialog"] != "")
        check("a file that's gone is named before copying", p.get("dialog") == "Copy|Some items can't be transferred:|OK", p.get("dialog"))
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["last_task"].startswith("Copying"), 5)
        check("the pill shows the copy", p.get("last_task", "").startswith("Copying 1 item"), p.get("last_task"))
        p = wait_probe(lambda p: p["task"] == "" and "rs_app_big.bin" in names_of(p), 30)
        copied = os.path.join(sandbox, "rs_app_big.bin")
        check("...and goes when it's done", p.get("task") == "" and os.path.getsize(copied) == os.path.getsize(big), p.get("task"))
        os.remove(big); os.remove(copied)
        p = wait_probe(lambda p: "rs_app_big.bin" not in names_of(p))

        # right-click menus (Burrow's own, kept short)
        select(hwnd, "notes.txt")
        p = probe()
        right_click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index("notes.txt")))
        p = wait_probe(lambda p: p["menu"] != "")
        menu = p.get("menu", "")
        check("right-click on a file opens its menu",
              menu.startswith("open,open_with,|,cut,copy,copy_path,|,rename,delete,") and menu.endswith(",|,shelf_add,checksums,explorer,properties"), menu)
        check("...with Add to archive (an archiver is always there: Windows' own tar)", ",compress," in menu and "extract" not in menu, menu)
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_menu.png"))
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["menu"] == "")
        check("Esc closes the menu", p.get("menu") == "" and p.get("selected") == "notes.txt", p.get("menu"))
        rows_now = names_of(p)
        right_click(hwnd, name_x(hwnd), row_y(hwnd, rows_now.index("beta")))
        p = wait_probe(lambda p: p["menu"] != "")
        check("right-click on another row selects just that row", p.get("selected") == "beta" and p.get("current") == "beta", p.get("selected"))
        check("...and a folder's menu has Open in new tab and new window, not Open with", p.get("menu", "").startswith("open,open_tab,open_window,|,cut,"), p.get("menu"))
        check("...and Tags and Folder color", ",|,tags,folder_color,|,shelf_add,explorer,properties" in p.get("menu", ""), p.get("menu"))

        # Folder color (keyboard: down to it, Right, the first color, Enter): Explorer's too
        def color_menu(pick_keys):
            p = probe()
            if p.get("menu", "") == "":
                right_click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index("beta")))
                p = wait_probe(lambda p: p["menu"] != "")
            shown = [m for m in p.get("menu", "").split(",") if m != "|" and not m.startswith("!")]
            for _ in range(shown.index("folder_color") + 1):
                key(hwnd, 0x28)
            key(hwnd, 0x27)
            p = wait_probe(lambda p: " > " in p["menu"])
            sub_line = p.get("menu", "").split(" > ")[1]
            for vk in pick_keys:
                key(hwnd, vk)
            return sub_line
        beta_dir = os.path.join(sandbox, "beta")
        def bookmarked_beta(want, what):
            """Bookmarks beta for a moment: the sidebar shows its color and tags as the list does."""
            for _ in range(3):
                go(hwnd, beta_dir)
                if wait_probe(lambda p: p["folder"] == beta_dir, 4).get("folder") == beta_dir:
                    break
            ctrl_key(hwnd, 0x42)
            p = wait_probe(lambda p: p["bookmarks"] == "beta" and p.get("side_marks") == want, 6)
            check(what, p.get("side_marks") == want, f"{p.get('bookmarks')} {p.get('side_marks')}")
            time.sleep(0.2); snapshot(hwnd, os.path.join(out, f"rs_app_side_{want.replace(':', '_')}.png"))
            ctrl_key(hwnd, 0x42)
            wait_probe(lambda p: p["bookmarks"] == "")
            for _ in range(3):
                go(hwnd, sandbox)
                if wait_probe(lambda p: p["folder"] == sandbox and "beta" in p["names"].split("|"), 4).get("folder") == sandbox:
                    break
        sub_line = color_menu([0x0D])                                  # Red
        check("...its submenu: the ten colors, then Default", sub_line.startswith("color_0,color_1,") and sub_line.endswith("color_9,|,color_default"), sub_line)
        p = wait_probe(lambda p: p.get("colored") == "beta:Red", 6)
        check("a folder colored Red shows red in the list", p.get("colored") == "beta:Red" and "Red" in p.get("status", ""), f"{p.get('colored')} / {p.get('status')}")
        ini = os.path.join(beta_dir, "desktop.ini")
        ini_text = open(ini, "rb").read().decode("utf-16") if os.path.exists(ini) else ""
        check("...through its desktop.ini, as Explorer reads it", "IconResource=" in ini_text and "red.ico,0" in ini_text.lower()
              and os.path.exists(os.path.join(os.environ["LOCALAPPDATA"], "Burrow", "FolderIcons", "red.ico")), ini_text.strip())
        bookmarked_beta("beta:c:0", "...and a bookmark of it shows its color in the sidebar")
        sub_line = color_menu([0x26, 0x0D])                            # Up (wraps to Default), Enter
        check("...the menu ticks the folder's color", sub_line.startswith("color_0*,"), sub_line)
        p = wait_probe(lambda p: p.get("colored") == "" and "default" in p.get("status", ""), 6)
        check("Default takes the color away again", p.get("colored") == "" and not os.path.exists(ini), f"{p.get('colored')} ini {os.path.exists(ini)}")

        # color tags (as the Python app's, in tags.json): right-click ▸ Tags ▸ Red
        def sub_menu(which, pick_keys):
            p = probe()
            if p.get("menu", "") == "":
                right_click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index("beta")))
                p = wait_probe(lambda p: p["menu"] != "")
            shown = [m for m in p.get("menu", "").split(",") if m != "|" and not m.startswith("!")]
            for _ in range(shown.index(which) + 1):
                key(hwnd, 0x28)
            key(hwnd, 0x27)
            p = wait_probe(lambda p: " > " in p["menu"])
            line = p.get("menu", "").split(" > ")[1]
            for vk in pick_keys:
                key(hwnd, vk)
            return line
        sub_line = sub_menu("tags", [0x0D])                            # Red
        check("Tags: the seven tags, then Remove all tags", sub_line.startswith("tag_red,tag_orange,") and sub_line.endswith("tag_gray,|,!tag_clear"), sub_line)
        p = wait_probe(lambda p: p.get("tagged") == "beta:red", 6)
        check("...Red puts a red dot on the folder", p.get("tagged") == "beta:red", p.get("tagged"))
        check("...and the sidebar's Tags lists Red, with how many", p.get("tags_side") == "Red  ·  1", p.get("tags_side"))
        bookmarked_beta("beta:-:1", "...and a bookmark of it shows its tag's dot in the sidebar")
        tags_file = os.path.join(appdata, "Burrow", "tags.json")
        for _ in range(30):
            try:
                tj = json.load(open(tags_file, encoding="utf-8"))
                if tj.get("items"):
                    break
            except (OSError, ValueError):
                tj = {}
            time.sleep(0.1)
        check("...kept in tags.json, as the Python app keeps them", tj.get("items") == {beta_dir: ["red"]}, str(tj))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_tags.png"))
        go(hwnd, "::tag:red")
        p = wait_probe(lambda p: p["folder"] == "::tag:red" and p["names"] == "beta", 6)
        check("a tag's place lists everything with that tag", p.get("folder") == "::tag:red" and p.get("names") == "beta", f"{p.get('folder')}: {p.get('names')}")
        check("...titled with the tag", wait_title(hwnd, "Tag: Red — Burrow"), repr(title(hwnd)))
        for _ in range(3):                                             # (the Enter can go missing: again)
            go(hwnd, sandbox)
            p = wait_probe(lambda p: p["folder"] == sandbox and "beta" in p["names"].split("|"), 4)
            if p.get("folder") == sandbox:
                break
        sub_line = sub_menu("tags", [0x26, 0x0D])                      # Up (wraps to Remove all tags), Enter
        check("...the menu ticks the tags it has", sub_line.startswith("tag_red*,"), sub_line)
        p = wait_probe(lambda p: p.get("tagged") == "" and p["folder"] == sandbox and "beta" in p["names"].split("|"), 6)
        check("Remove all tags takes them off", p.get("tagged") == "" and p.get("tags_side") == "", f"{p.get('tagged')} / {p.get('tags_side')}")
        right_click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index("beta")))
        p = wait_probe(lambda p: p["menu"] != "")
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["menu"] == "")
        empty_y = row_y(hwnd, len(rows_now))                            # just below the last row
        right_click(hwnd, beside_x(hwnd), empty_y)
        p = wait_probe(lambda p: p["menu"] != "")
        check("right-click on empty space clears the selection and shows the folder's menu",
              p.get("selected") == "" and p.get("menu") == "paste,paste_tc,paste_builtin,|,new_folder,new_file,|,refresh,hidden,|,terminal,explorer,properties", p.get("menu"))
        # click "Show hidden files": entries are 28 high, separators 9, from 4 px into the menu
        s = scale(hwnd)
        click(hwnd, beside_x(hwnd) + int(40 * s), empty_y + int((4 + 28 * 3 + 9 + 28 * 2 + 9 + 28 + 14) * s))
        p = wait_probe(lambda p: p["hidden"] == "1")
        check("a click on an entry runs it (Show hidden files)", p.get("hidden") == "1" and p.get("menu") == "", p.get("hidden"))
        ctrl_key(hwnd, 0x48)
        p = wait_probe(lambda p: p["hidden"] == "0")
        open(CLIP, "w", encoding="utf-8").write("")
        right_click(hwnd, beside_x(hwnd), empty_y)
        p = wait_probe(lambda p: p["menu"] != "")
        check("...Paste is greyed with nothing to paste", p.get("menu", "").startswith("!paste,!paste_tc,!paste_builtin,|"), p.get("menu"))
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["menu"] == "")
        select(hwnd, "report2.pdf")
        shift_key(hwnd, 0x79)                                          # Shift+F10
        p = wait_probe(lambda p: p["menu"] != "")
        check("Shift+F10 opens the menu for the selection", p.get("menu", "").startswith("open,open_with,") and p.get("selected") == "report2.pdf", p.get("menu"))
        for _ in range(4):
            key(hwnd, 0x28)                                            # Down: Open with, Cut, Copy, Copy path
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["menu"] == "")
        time.sleep(0.2)
        check("Down and Enter choose an entry (Copy path)", clip_text() == "text\n" + os.path.join(sandbox, "report2.pdf"), repr(clip_text()))
        select(hwnd, "notes.txt")
        ctrl_shift_key(hwnd, 0x43)                                     # Ctrl+Shift+C
        p = wait_probe(lambda p: clip_text().endswith("notes.txt"))
        check("Ctrl+Shift+C copies the path", clip_text() == "text\n" + os.path.join(sandbox, "notes.txt"), repr(clip_text()))

        # the address bar: crumbs, typing with suggestions, a file's path
        p = probe()
        want = "|".join(sandbox.split("\\"))
        check("the address bar shows the path as crumbs", p.get("crumbs") == want and p.get("toolbar") == "1", p.get("crumbs"))
        key(hwnd, 0x73)                                                # F4
        p = wait_probe(lambda p: p["address_editing"] == "1")
        check("F4 makes it a text field", p.get("address_editing") == "1", p.get("address_editing"))
        want_c = os.path.join(sandbox, "alpha").lower()
        for _ in range(3):                                             # a posted Shift can go missing: type again
            type_text(hwnd, os.path.join(sandbox, "al"))
            p = wait_probe(lambda p: p["completions"].lower() == want_c)
            if p.get("completions", "").lower() == want_c:
                break
            ctrl_key(hwnd, ord("A")); key(hwnd, 0x2E)                  # Ctrl+A, Delete
        check("typing suggests the folders it could go on to", p.get("completions", "").lower() == os.path.join(sandbox, "alpha").lower(), p.get("completions"))
        key(hwnd, 0x28); key(hwnd, 0x0D)                               # Down, Enter
        p = wait_probe(lambda p: p["folder"] == alpha)
        check("Down picks one and Enter goes there", p.get("folder") == alpha and p.get("address_editing") == "0", p.get("folder"))
        key(hwnd, 0x73)
        p = wait_probe(lambda p: p["address_editing"] == "1")
        type_text(hwnd, "zz")
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["address_editing"] == "0")
        check("Esc puts the crumbs back and stays put", p.get("address_editing") == "0" and p.get("folder") == alpha, p.get("folder"))
        go(hwnd, os.path.join(sandbox, "notes.txt"))
        p = wait_probe(lambda p: p["folder"] == sandbox and p["selected"] == "notes.txt")
        check("a file's path opens its folder with the file selected", p.get("folder") == sandbox and p.get("selected") == "notes.txt", p.get("selected"))

        # the command bar's Sort menu
        s = scale(hwnd)
        click(hwnd, int(SORT_X * s), int(BAR_Y * s))
        p = wait_probe(lambda p: p["menu"] != "")
        check("the toolbar's Sort button opens its menu", p.get("menu") == "sort_0*,sort_3,sort_2,sort_1,|,sort_asc*,sort_desc,|,folders_first*,group", p.get("menu"))
        for _ in range(4):
            key(hwnd, 0x28)                                            # Name, Date, Type, Size
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["menu"] == "")
        click(hwnd, int(SORT_X * s), int(BAR_Y * s))
        p = wait_probe(lambda p: p["menu"] != "")
        check("...and sorts by what's chosen", p.get("menu", "").startswith("sort_0,sort_3,sort_2,sort_1*,"), p.get("menu"))
        key(hwnd, 0x28); key(hwnd, 0x0D)                               # back to Name
        p = wait_probe(lambda p: p["menu"] == "")

        # Sort > Group by: headings among the rows, each a line of its own
        def group_by(downs):
            click(hwnd, int(SORT_X * s), int(BAR_Y * s))
            wait_probe(lambda p: p["menu"] != "")
            for _ in range(8):
                key(hwnd, 0x28)                                        # ... Folders first, Group by
            key(hwnd, 0x0D)
            m = wait_probe(lambda p: " > " in p["menu"]).get("menu", "")
            for _ in range(downs):
                key(hwnd, 0x28)
            key(hwnd, 0x0D)
            wait_probe(lambda p: p["menu"] == "")
            return m

        plain = names_of(probe())
        m = group_by(4)                                                # None, Name, modified, created, Type
        p = wait_probe(lambda p: p["group"] == "type")
        heads = [h.rsplit(":", 1) for h in p.get("heads", "").split("|") if h]
        check("Sort > Group by > Type groups the list", m.endswith(" > group_none*,|,group_name,group_modified,group_created,group_type,group_kind,group_size")
              and p.get("group") == "type" and heads and heads[0][0] == "Folders" and sum(int(n) for _, n in heads) == len(names_of(p))
              and sorted(names_of(p)) == sorted(plain), f"{m} {p.get('heads')}")
        folders = int(heads[0][1]) if heads else 0
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_groups.png"))
        first_file = names_of(p)[folders]
        click(hwnd, name_x(hwnd), row_y(hwnd, folders + 2))            # (after two headings)
        p = wait_probe(lambda p: p["selected"] == first_file)
        check("...a click lands on the row under the mouse, past the headings", p.get("selected") == first_file, p.get("selected"))
        key(hwnd, 0x26)
        p = wait_probe(lambda p: p["current"] == names_of(p)[folders - 1])
        check("...and the arrows step over them", p.get("current") == names_of(p)[folders - 1], p.get("current"))
        click(hwnd, name_x(hwnd), row_y(hwnd, folders + 1))
        p = wait_probe(lambda p: p["selected"] == "")
        check("...a heading isn't an item", p.get("selected") == "", p.get("selected"))
        group_by(2)
        p = wait_probe(lambda p: p["group"] == "modified")
        check("...by date, the newest first", p.get("heads", "").startswith("Today:"), p.get("heads"))
        time.sleep(1.2)
        v = json.load(open(settings_file, encoding="utf-8")).get("view", {})
        check("...kept in the shared layout", v.get("group_by") == "modified", str(v))
        group_by(0)
        p = wait_probe(lambda p: p["group"] == "none")
        check("...and None: the plain list again", p.get("heads") == "" and names_of(p) == plain, "|".join(names_of(p)))

        # the column headers: the shared layout, sorting, mixed, their menu, resizing, moving,
        # a folder's own layout
        HDR_Y = int((LIST_Y - 14) * s)

        def edges(p):
            """column -> (left, right) in the header, logical px (the columns after Name sit
            against the right end)."""
            cols = [c.split(":") for c in p.get("header", "").split("|") if c]
            x = 1200 - 4 - sum(float(w) for _, w in cols)
            out = {}
            for k, w in cols:
                out[k] = (x, x + float(w))
                x += float(w)
            return out

        def header_menu(downs):
            right_click(hwnd, int((LIST_X + 40) * s), HDR_Y)
            m = wait_probe(lambda p: p["menu"] != "").get("menu", "")
            for _ in range(downs):
                key(hwnd, 0x28)
            key(hwnd, 0x0D)
            wait_probe(lambda p: p["menu"] == "")
            return m

        def saved():
            time.sleep(1.2)                                            # written a moment after a change
            return json.load(open(settings_file, encoding="utf-8"))

        p = probe()
        check("the header has the shared layout, Details + Dates (Status only in synced folders)", p.get("header") == "size:90|type:150|created:140|modified:140", p.get("header"))
        e = edges(p)
        click(hwnd, int((e["modified"][0] + 40) * s), HDR_Y)
        p = wait_probe(lambda p: p["sort"] == "modified")
        click(hwnd, int((e["modified"][0] + 40) * s), HDR_Y)
        p = wait_probe(lambda p: p["sort"] == "modified desc")
        check("a click on a header sorts by it, another the other way", p.get("sort") == "modified desc", p.get("sort"))
        click(hwnd, int((LIST_X + 40) * s), HDR_Y)
        p = wait_probe(lambda p: p["sort"] == "name")
        click(hwnd, int(SORT_X * s), int(BAR_Y * s))
        wait_probe(lambda p: p["menu"] != "")
        for _ in range(7):
            key(hwnd, 0x28)                                            # ... Ascending, Descending, Folders first
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folders_first"] == "0")
        click(hwnd, int((LIST_X + 40) * s), HDR_Y)                     # Name, the other way
        p = wait_probe(lambda p: p["sort"] == "name desc")
        n = names_of(p)
        check("Folders first off: folders sort in among the files", n[:2] == ["report10.pdf", "report2.pdf"] and n[-1] == "alpha"
              and n.index("notes.txt") < n.index("Gamma 10"), "|".join(n))
        v = saved().get("view", {})
        check("...kept in the shared layout", v.get("folders_first") is False and v.get("sort_desc") is True, str(v))
        click(hwnd, int((LIST_X + 40) * s), HDR_Y)
        p = wait_probe(lambda p: p["sort"] == "name")
        click(hwnd, int(SORT_X * s), int(BAR_Y * s))
        wait_probe(lambda p: p["menu"] != "")
        for _ in range(7):
            key(hwnd, 0x28)
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folders_first"] == "1")
        check("...and on again: folders on top", names_of(p)[:2] == ["alpha", "beta"], "|".join(names_of(p)))

        m = header_menu(6)                                             # Size, Type, ... Extension
        check("a right-click on the header shows its menu", m == "!col_name*,col_size*,col_type*,col_modified*,col_created*,col_accessed,col_ext,col_attrs,col_status*,col_length,col_dimensions,col_bitrate,col_git,|,folders_first*,fit_columns,|,layout_all,layout_here", m)
        p = wait_probe(lambda p: p["header"].endswith("|ext:80"))
        check("...and a column ticked there shows", p.get("header", "").endswith("|ext:80"), p.get("header"))

        e = edges(p)
        x0 = int((e["size"][0] + 1) * s)
        drag(hwnd, x0, HDR_Y, x0 - int(40 * s), HDR_Y)
        p = wait_probe(lambda p: p["header"].startswith("size:130|"))
        check("dragging a column's edge makes it wider", p.get("header", "").startswith("size:130|") and p.get("sort") == "name", f"{p.get('header')} {p.get('sort')}")
        e = edges(p)
        drag(hwnd, int((e["modified"][0] + 60) * s), HDR_Y, int((e["size"][0] + 10) * s), HDR_Y)
        p = wait_probe(lambda p: p["header"].startswith("modified:"))
        check("dragging a column moves it", p.get("header") == "modified:140|size:130|type:150|created:140|ext:80" and p.get("col_drop") == "false", p.get("header"))
        check("...all of it kept for every folder", saved().get("view", {}).get("columns") == ["name", "status", "modified", "size", "type", "created", "ext"], str(saved().get("view", {}).get("columns")))

        header_menu(14)                                                # Fit columns to content
        p = wait_probe(lambda p: not p["header"].startswith("modified:140|size:130"))
        check("Fit columns to content: each as wide as its widest item", not p.get("header", "").startswith("modified:140|size:130"), p.get("header"))
        header_menu(14)
        p = wait_probe(lambda p: p["header"].startswith("modified:140|size:130"))
        check("...and off: your widths come back", p.get("header", "").startswith("modified:140|size:130"), p.get("header"))

        header_menu(16)                                                # Save layout for this folder
        p = wait_probe(lambda p: p["own_layout"] == "1" and "layout" in p["status"])
        header_menu(6)                                                 # Extension off, here only
        p = wait_probe(lambda p: "ext:" not in p["header"])
        check("a folder can have its own layout", p.get("own_layout") == "1" and "ext:" not in p.get("header", "") and sandbox.lower() in saved().get("folder_layouts", {}), p.get("header"))
        go(hwnd, alpha)
        p = wait_probe(lambda p: p["folder"] == alpha and "ext:" in p["header"])
        check("...other folders keep the shared one", p.get("own_layout") == "0" and p.get("header", "").endswith("|ext:80"), p.get("header"))
        go(hwnd, sandbox)
        p = wait_probe(lambda p: p["folder"] == sandbox and p["own_layout"] == "1" and "ext:" not in p["header"])
        check("...and it comes back with the folder", "ext:" not in p.get("header", "") and p.get("own_layout") == "1",
              f"{p.get('header')} own={p.get('own_layout')} folder={p.get('folder')} saved={list(saved().get('folder_layouts', {}))} status={p.get('status')}")
        m = header_menu(17)                                            # Use the shared layout here
        p = wait_probe(lambda p: p["own_layout"] == "0")
        check("'Use the shared layout here' undoes it", m.endswith(",layout_here,layout_shared") and p.get("header", "").endswith("|ext:80")
              and sandbox.lower() not in saved().get("folder_layouts", {}), p.get("header"))
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_header.png"))
        header_menu(6)                                                 # Extension off again
        p = wait_probe(lambda p: "ext:" not in p["header"] and "layout" not in p["status"], 8)   # (and the message gone)
        check("...sorted by name, folders first, all along", p.get("sort") == "name" and p.get("folders_first") == "1", f"{p.get('sort')} {p.get('folders_first')}")

        # ☰: the menus, one submenu deep
        r = W.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r))
        click(hwnd, r.right - int(24 * s), int(NAV_Y * s))
        p = wait_probe(lambda p: p["menu"] != "")
        check("☰ opens the menus", p.get("menu") == "file,edit,view_menu,go,tools", p.get("menu"))
        key(hwnd, 0x28); key(hwnd, 0x27)                               # Down, Right
        p = wait_probe(lambda p: " > " in p["menu"])
        check("Right opens File", p.get("menu", "").startswith("file,edit,view_menu,go,tools > new_tab,"), p.get("menu"))
        key(hwnd, 0x25)                                                # Left
        p = wait_probe(lambda p: " > " not in p["menu"])
        check("Left closes it again", p.get("menu") == "file,edit,view_menu,go,tools", p.get("menu"))
        key(hwnd, 0x28); key(hwnd, 0x28); key(hwnd, 0x27)              # View
        p = wait_probe(lambda p: " > " in p["menu"])
        check("...View has the bars", "toolbar*,menubar,fullscreen" in p.get("menu", ""), p.get("menu"))
        for _ in range(10):
            key(hwnd, 0x28)                                            # Thumbnails, River, Columns, sidebar, preview pane, hidden files, flat, usage map, Refresh, Toolbar
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["toolbar"] == "0")
        check("View ▸ Toolbar hides the command bar", p.get("toolbar") == "0" and p.get("menu") == "", p.get("menu"))
        click(hwnd, r.right - int(56 * s), int((NAV_Y - 40) * s))       # the chevron (the row moved up)
        p = wait_probe(lambda p: p["toolbar"] == "1")
        check("...and the chevron brings it back", p.get("toolbar") == "1", p.get("toolbar"))
        click(hwnd, r.right - int(24 * s), int(NAV_Y * s))             # ☰ ▸ Tools ▸ About Burrow
        wait_probe(lambda p: p["menu"] != "")
        for _ in range(5):
            key(hwnd, 0x28)
        key(hwnd, 0x27)
        p = wait_probe(lambda p: " > " in p["menu"])
        check("☰ ▸ Tools ends with About Burrow", p.get("menu", "").endswith(" > terminal,explorer,properties,|,tool_rename,tool_dupes,tool_compare,tool_checksums,|,integrate_folders,integrate_win_e,|,settings,about,update"), p.get("menu"))
        for _ in range(10):                                             # (Settings… comes before About)
            key(hwnd, 0x28)
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["dialog"].startswith("About Burrow|"))
        check("...which says which build this is", p.get("dialog", "").startswith("About Burrow|Burrow nightly 20"), p.get("dialog"))
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_about.png"))
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["dialog"] == "")

        # Git: the branch in the status bar; the Git column (header menu) shows each file's state
        import subprocess, tempfile, shutil as _sh
        gitexe = _sh.which("git") or (r"C:\Program Files\Git\cmd\git.exe" if os.path.exists(r"C:\Program Files\Git\cmd\git.exe") else None)
        if gitexe:
            repo = tempfile.mkdtemp(prefix="rs_app_repo_")
            g = lambda *a: subprocess.run([gitexe, "-c", "user.name=t", "-c", "user.email=t@t", *a], cwd=repo, capture_output=True, creationflags=0x08000000)
            g("-c", "init.defaultBranch=main", "init")
            open(os.path.join(repo, "kept.txt"), "w").write("one\n"); open(os.path.join(repo, "same.txt"), "w").write("same\n")
            g("add", "."); g("commit", "-m", "first")
            open(os.path.join(repo, "kept.txt"), "w").write("two\n"); open(os.path.join(repo, "fresh.txt"), "w").write("new\n")
            os.makedirs(os.path.join(repo, "sub")); open(os.path.join(repo, "sub", "x.txt"), "w").write("x\n")
            for _ in range(3):
                go(hwnd, repo)
                if wait_probe(lambda p: p["folder"] == repo).get("folder") == repo:
                    break
            p = wait_probe(lambda p: p.get("git_branch") == "main", 5)
            check("In a Git working tree the status bar names the branch", p.get("git_branch") == "main", f"{p.get('git_branch')} in {p.get('folder')}")
            header_menu(12)                                            # the Git column on
            p = wait_probe(lambda p: p.get("git_marks", "") != "", 8)
            check("...and the Git column shows each file's state", p.get("git_marks") == "fresh.txt=New|kept.txt=Modified|sub=New" and "git:" in p.get("header", ""),
                  f"{p.get('git_marks')} / {p.get('header')}")
            time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_git.png"))
            header_menu(12)                                            # and off
            wait_probe(lambda p: "git:" not in p["header"])
        else:
            print("  (no git here: Git checks skipped)")
        for _ in range(3):
            go(hwnd, sandbox)
            if wait_probe(lambda p: p["folder"] == sandbox).get("folder") == sandbox:
                break

        # keys
        p = select(hwnd, "notes.txt")
        ctrl_key(hwnd, 0x49)                                           # Ctrl+I
        p = wait_probe(lambda p: "notes.txt" not in p["selected"].split("|") and p["selected"] != "")
        check("Ctrl+I inverts the selection", "notes.txt" not in p.get("selected", "").split("|") and len(p.get("selected", "").split("|")) == len(names_of(p)) - 1, p.get("selected"))
        key(hwnd, 0x42, alt=True)                                      # Alt+B
        p = wait_probe(lambda p: p["sidebar"] == "0")
        check("Alt+B hides the sidebar", p.get("sidebar") == "0", p.get("sidebar"))
        key(hwnd, 0x42, alt=True)
        p = wait_probe(lambda p: p["sidebar"] == "1")
        check("...and shows it again", p.get("sidebar") == "1", p.get("sidebar"))

        # the sidebar's sections: bookmarks (Ctrl+B), network (computers opened lately), cloud
        here = os.path.basename(sandbox)
        p = probe()
        check("no bookmarks yet", p.get("bookmarks") == "", p.get("bookmarks"))
        check("Network lists the computers opened lately", p.get("network", "").endswith("testpc"), p.get("network"))
        check("...and no network drive under This PC", all(":" in d for d in p.get("side_drives", "").split("|")), p.get("side_drives"))
        net = p.get("network", "").split("|")
        check("...network locations under Network", NET_LOC in net, p.get("network"))
        check("...and every drive you mapped, named after its share", all(any(n.endswith(f"({l}:)") and "\\\\" in n for n in net) for l in MAPPED),
              f"{MAPPED} / {p.get('network')}")
        print("     (cloud folders here:", p.get("cloud") or "none", ")")
        ctrl_key(hwnd, 0x42)                                           # Ctrl+B
        p = wait_probe(lambda p: p["bookmarks"] != "")
        check("Ctrl+B bookmarks the folder", p.get("bookmarks") == here and p.get("status", "").startswith("Bookmarked"), f"{p.get('bookmarks')} / {p.get('status')}")
        ctrl_key(hwnd, 0x42)
        p = wait_probe(lambda p: p["bookmarks"] == "")
        check("...and again takes the bookmark away", p.get("bookmarks") == "", p.get("bookmarks"))
        ctrl_key(hwnd, 0x42)                                           # kept for the restart below
        wait_probe(lambda p: p["bookmarks"] != "")
        p = wait_probe(lambda p: p["drive_used"] != "", 5)
        used = dict((d[:3], float(d[3:])) for d in p.get("drive_used", "").split("|") if d)
        check("local drives show how full they are", 0 < used.get("C:\\", -1) < 1, p.get("drive_used"))
        reads = int(p.get("drive_reads") or 0)
        check("the window watches for drives", p.get("drive_watch") == "1", p.get("drive_watch"))
        res = ctypes.c_ulonglong()                                     # WM_DEVICECHANGE: a drive arrived (sent: it can't be posted)
        # DEV_BROADCAST_VOLUME for an unused letter (Q:), as Windows sends for a stick: size, DBT_DEVTYP_VOLUME, reserved, unit mask, flags
        vol = (ctypes.c_uint32 * 4)(20, 2, 0, 1 << 16); vol_buf = ctypes.create_string_buffer(bytes(vol) + b"\0\0\0\0", 20)
        u32.SendMessageTimeoutW.argtypes = [W.HWND, W.UINT, ctypes.c_size_t, ctypes.c_void_p, W.UINT, W.UINT, ctypes.POINTER(ctypes.c_ulonglong)]
        sent = u32.SendMessageTimeoutW(hwnd, 0x0219, 0x8000, ctypes.addressof(vol_buf), 2, 2000, ctypes.byref(res))   # SMTO_ABORTIFHUNG
        if not sent:
            print("     (WM_DEVICECHANGE not sent:", k32.GetLastError(), ")")
        p = wait_probe(lambda p: int(p["drive_reads"] or 0) > reads, 5)
        check("a drive plugged in: the drives are read again", int(p.get("drive_reads") or 0) == reads + 1, f"{reads} -> {p.get('drive_reads')}")
        print("     (drives here that can be ejected:", p.get("drive_eject") or "none", ")")

        # bookmarks dragged into a new order
        alpha_dir = os.path.join(sandbox, "alpha")
        go(hwnd, alpha_dir)
        wait_probe(lambda p: p["folder"] == alpha_dir)
        ctrl_key(hwnd, 0x42)
        p = wait_probe(lambda p: p["bookmarks"] == f"{here}|alpha")
        k = scale(hwnd)
        drag(hwnd, int(60 * k), int(121 * k), int(60 * k), int(78 * k))   # the second above the first (under Home)
        p = wait_probe(lambda p: p["bookmarks"] == f"alpha|{here}")
        check("a bookmark dragged above another goes there", p.get("bookmarks") == f"alpha|{here}" and p.get("folder") == alpha_dir,
              f"{p.get('bookmarks')} in {p.get('folder')}")
        lines = qa_lines(f"pin {alpha_dir}|{sandbox}")
        check("bookmarks are pinned in Explorer's Quick Access too, in their order", f"order {alpha_dir}|{sandbox}" in lines and f"pin {alpha_dir}|{sandbox}" in lines, str(lines[-3:]))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_sidebar.png"))

        # a click on a sidebar heading folds its section away (remembered, as in the Python app)
        click(hwnd, int(60 * k), int(56 * k))                          # BOOKMARKS
        p = wait_probe(lambda p: p.get("folded") == "bookmarks")
        check("a click on a sidebar heading folds that section", p.get("folded") == "bookmarks", p.get("folded"))
        time.sleep(0.6)
        for _ in range(30):
            sv = json.load(open(settings_file, encoding="utf-8"))
            if sv.get("sidebar_collapsed") == ["bookmarks"]:
                break
            time.sleep(0.1)
        check("...remembered in the settings the Python app reads", sv.get("sidebar_collapsed") == ["bookmarks"], str(sv.get("sidebar_collapsed")))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_sidebar_folded.png"))
        click(hwnd, int(60 * k), int(56 * k))
        p = wait_probe(lambda p: p.get("folded") == "")
        check("...and another click brings it back", p.get("folded") == "", p.get("folded"))
        ctrl_key(hwnd, 0x42)                                           # only the sandbox's again
        wait_probe(lambda p: p["bookmarks"] == here)
        lines = qa_lines(f"unpin {alpha_dir}")
        check("...and a bookmark taken away is unpinned there", f"unpin {alpha_dir}" in lines, str(lines[-3:]))

        # Home (the sidebar's first entry): your folders, and your drives with their space
        click(hwnd, int(60 * k), int(22 * k))
        p = wait_probe(lambda p: p.get("folder") == "::drives" and p.get("home_drives", "") != "", 6.0)
        check("Home in the sidebar opens the Home page", p.get("folder") == "::drives" and p.get("home_shown") == "1", f"{p.get('folder')} {p.get('home_shown')}")
        check("...titled Home", wait_title(hwnd, "Home — Burrow"), repr(title(hwnd)))
        drives = p.get("home_drives", "").split("|")
        sysd = os.environ.get("SystemDrive", "C:") + "\\"
        mine = [d for d in drives if d.upper().startswith(sysd.upper() + ":")]
        check("...lists the system drive with how full it is and its free space",
              len(mine) == 1 and mine[0].split(":")[2] != "-" and " free of " in mine[0], p.get("home_drives"))
        check("...and your folders (Documents, Downloads…)", "Documents" in p.get("home_folders", "").split("|"), p.get("home_folders"))
        cloud = [c for c in probe().get("cloud", "").split("|") if c]
        check("...with your cloud folders among them", all(c in p.get("home_folders", "").split("|") for c in cloud), f"{cloud} / {p.get('home_folders')}")
        check("...the network location, with its share", any(d.startswith(NET_SHARE + ":-:" + NET_SHARE) for d in drives), p.get("home_drives"))
        for l in MAPPED:
            p = wait_probe(lambda p: any(d.upper().startswith(f"{l}:\\:") and (" free of " in d or "Not connected" in d)
                                         for d in p.get("home_drives", "").split("|")), 6.0)
            mine = [d for d in p.get("home_drives", "").split("|") if d.upper().startswith(f"{l}:\\:")]
            check(f"...and the mapped drive {l}: with how full it is (or not connected)", len(mine) == 1 and (" free of " in mine[0] or "Not connected" in mine[0]), mine)
        check("...and stays responsive meanwhile", responsive(hwnd), "")
        p = probe()
        check("...in the address bar by name", p.get("address") == "Home", p.get("address"))
        check("...with the drive count below", p.get("status", "").endswith("drive") or p.get("status", "").endswith("drives"), p.get("status"))
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_home.png"))
        go(hwnd, sysd)
        wait_probe(lambda p: p["folder"].upper() == sysd.upper())
        key(hwnd, 0x08)                                                # Backspace: up from a drive
        p = wait_probe(lambda p: p["folder"] == "::drives")
        check("up from a drive goes Home", p.get("folder") == "::drives", p.get("folder"))
        key(hwnd, 0x0D)                                                # Enter: nothing to open, nothing breaks
        go(hwnd, "This PC")
        p = wait_probe(lambda p: p["folder"] == "::drives")
        check("typing This PC goes Home too", p.get("folder") == "::drives", p.get("folder"))
        go(hwnd, alpha_dir)                                            # where the bookmarks left it
        wait_probe(lambda p: p["folder"] == alpha_dir)

        # a folder seen before shows as it was left
        go(hwnd, sandbox)                                              # (a Backspace here raced the address bar)
        p = wait_probe(lambda p: p["folder"] == sandbox and "delta" in p["names"].split("|"), 5)
        select(hwnd, "delta")
        go(hwnd, alpha_dir)
        wait_probe(lambda p: p["folder"] == alpha_dir)
        key(hwnd, 0x25, alt=True)                                      # Alt+Left: back
        p = wait_probe(lambda p: p["folder"] == sandbox)
        check("back in a folder, what was selected there is again", p.get("current") == "delta" and p.get("selected") == "delta", f"{p.get('current')} / {p.get('selected')}")
        wait_probe(lambda p: not p["status"].startswith("Bookmark"), 8)

        # the preview pane (Alt+P): the current item, in Details view
        p = select(hwnd, "notes.txt")
        key(hwnd, 0x50, alt=True)                                      # Alt+P
        p = wait_probe(lambda p: p["preview"] == "notes.txt", 4)
        check("Alt+P shows the preview pane, with the current file", p.get("preview") == "notes.txt", p.get("preview"))
        first = open(os.path.join(sandbox, "notes.txt")).read().splitlines()[0]
        p = wait_probe(lambda p: p["preview_text"] == first, 4)
        check("...a text file shows its first lines", p.get("preview_text") == first, p.get("preview_text"))
        key(hwnd, 0x20)
        p = wait_probe(lambda p: p["big"] == "1" and p["big_text"] == first, 4)
        check("...and so does Space", p.get("big_text") == first, f"{p.get('big')} {p.get('big_text')!r}")
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_big_text.png"))
        key(hwnd, 0x1B)
        wait_probe(lambda p: p["big"] == "0")
        p = select(hwnd, "alpha")
        p = wait_probe(lambda p: p["preview"] == "alpha", 4)
        check("...a folder too, with its big icon", p.get("preview") == "alpha" and int(p.get("preview_px", "0")) >= 48, f"{p.get('preview')} {p.get('preview_px')}px")
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_pane.png"))
        key(hwnd, 0x50, alt=True)
        p = wait_probe(lambda p: p["preview"] == "")
        check("...and Alt+P closes it", p.get("preview") == "", p.get("preview"))

        # the command palette: every menu entry and a few settings, by name
        ctrl_shift_key(hwnd, ord("P"))
        p = wait_probe(lambda p: p["palette"] == "1")
        items = p.get("palette_items", "").split("|")
        check("Ctrl+Shift+P opens the command palette, with the menus' entries", p.get("palette") == "1"
              and {"new_tab", "preview_pane", "hidden", "sort_asc", "col_size", "about", "set:check_updates"} <= set(items) and "palette" not in items, p.get("palette_items"))
        type_text(hwnd, "prev pane")
        p = wait_probe(lambda p: p["palette_items"] == "preview_pane")
        check("...typing narrows it", p.get("palette_items") == "preview_pane", p.get("palette_items"))
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["palette"] == "0" and p["preview"] != "", 4)
        check("...and Enter runs it (the preview pane shows)", p.get("palette") == "0" and p.get("preview") != "", f"{p.get('palette')} {p.get('preview')}")
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        type_text(hwnd, "preview pane"); wait_probe(lambda p: p["palette_items"] == "preview_pane"); key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["palette"] == "0" and p["preview"] == "", 4)
        check("...again: it hides", p.get("preview") == "", p.get("preview"))
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        type_text(hwnd, "folder sizes everything")
        p0 = wait_probe(lambda p: p["palette_items"] == "set:everything_sizes")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["status"].startswith("Folder sizes from Everything"), 4)
        check("...settings too: Enter turns one off", p.get("status") == "Folder sizes from Everything: off",
              f"{p.get('status')} | items before Enter: {p0.get('palette_items')} | palette {p.get('palette')}")
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        type_text(hwnd, "folder sizes everything"); wait_probe(lambda p: p["palette_items"] == "set:everything_sizes"); key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["status"] == "Folder sizes from Everything: on", 4)
        check("...and on again", p.get("status") == "Folder sizes from Everything: on", p.get("status"))
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_palette.png"))
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["palette"] == "0")
        check("...and Esc closes it", p.get("palette") == "0", p.get("palette"))
        wait_probe(lambda p: not p["status"].startswith("Folder sizes"), 8)   # the message gone

        # Undo (Ctrl+Z): a rename, a delete to the Recycle Bin (the tests' own), a move
        select(hwnd, "renamed.txt")
        key(hwnd, 0x71)
        wait_probe(lambda p: p["editing"] == "renamed.txt")
        type_text(hwnd, "undo-me"); key(hwnd, 0x0D)
        p = wait_probe(lambda p: "undo-me.txt" in names_of(p))
        check("a rename can be undone", p.get("undo_next") == "Undo rename", p.get("undo_next"))
        ctrl_key(hwnd, ord("Z"))
        p = wait_probe(lambda p: "renamed.txt" in names_of(p) and "undo-me.txt" not in names_of(p))
        check("...Ctrl+Z gives back the old name", "renamed.txt" in names_of(p) and p.get("status", "").startswith("Undone"), f"{p.get('names')} / {p.get('status')}")
        select(hwnd, "renamed.txt")
        key(hwnd, 0x2E)
        wait_probe(lambda p: p["dialog"] != "")
        key(hwnd, 0x0D)                                                # Delete (to the tests' bin)
        p = wait_probe(lambda p: "renamed.txt" not in names_of(p) and p["undo_next"].startswith("Undo delete"), 5)
        binned = [f for f in os.listdir(BIN)] if os.path.isdir(BIN) else []
        check("a delete to the Recycle Bin can be undone", p.get("undo_next") == "Undo delete (1 item)" and len(binned) == 2, f"{p.get('undo_next')} {binned}")
        ctrl_key(hwnd, ord("Z"))
        p = wait_probe(lambda p: "renamed.txt" in names_of(p), 5)
        check("...Ctrl+Z brings it back out", os.path.exists(os.path.join(sandbox, "renamed.txt")) and os.listdir(BIN) == [], f"{p.get('names')} {os.listdir(BIN)}")
        select(hwnd, "renamed.txt")
        ctrl_key(hwnd, 0x58)
        wait_probe(lambda p: p["cut"] == "1")
        delta_dir = os.path.join(sandbox, "delta")
        select(hwnd, "delta"); key(hwnd, 0x0D)
        wait_probe(lambda p: p["folder"] == delta_dir)
        ctrl_key(hwnd, 0x56)
        p = wait_probe(lambda p: "renamed.txt" in names_of(p) and p["undo_next"].startswith("Undo move"), 5)
        check("a move can be undone", p.get("undo_next") == "Undo move (1 item)", p.get("undo_next"))
        ctrl_key(hwnd, ord("Z"))
        p = wait_probe(lambda p: "renamed.txt" not in names_of(p), 5)
        check("...Ctrl+Z moves it back", os.path.exists(os.path.join(sandbox, "renamed.txt")) and not os.path.exists(os.path.join(delta_dir, "renamed.txt")), p.get("names"))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == sandbox and "renamed.txt" in names_of(p))
        check("...and the undo is used up", not p.get("undo_next", "").startswith("Undo move"), p.get("undo_next"))

        # settings from the palette: theme, dates, where new tabs open
        for words, status in (("theme as windows", "Theme as Windows"), ("theme dark", "Theme dark")):   # (dark: as it was)
            ctrl_shift_key(hwnd, ord("P"))
            wait_probe(lambda p: p["palette"] == "1")
            type_text(hwnd, words)
            wait_probe(lambda p: p["palette_items"].count("|") == 0 and p["palette_items"] != "")
            key(hwnd, 0x0D)
            p = wait_probe(lambda p: p["status"] == status, 4)
            check(f"the palette sets: {status}", p.get("status") == status, p.get("status"))
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        type_text(hwnd, "dates like")
        p = wait_probe(lambda p: p["palette_items"].count("pick:date_format") == 5)
        check("...five date formats to pick from", p.get("palette_items", "").count("pick:date_format") == 5, p.get("palette_items"))
        key(hwnd, 0x1B)
        wait_probe(lambda p: p["palette"] == "0")

        # color themes, text size and spacing (the Python app's settings)
        def pick(words, status):
            ctrl_shift_key(hwnd, ord("P"))
            wait_probe(lambda p: p["palette"] == "1")
            type_text(hwnd, words)
            wait_probe(lambda p: p["palette_items"].count("|") == 0 and p["palette_items"] != "")
            key(hwnd, 0x0D)
            return wait_probe(lambda p: p["status"] == status, 4)
        p = pick("colors sepia", "Colors: Sepia")
        check("the palette picks a color theme (Sepia, dark)", p.get("theme_base") == "#30271c" and p.get("theme_accent") == "#c49a5e", f"{p.get('theme_base')} {p.get('theme_accent')}")
        p = pick("colors oled", "Colors: OLED black (always dark)")
        check("...OLED is black", p.get("theme_base") == "#000000", p.get("theme_base"))
        p = pick("text size larger", "Text size Larger")
        check("...text size", p.get("text_scale") == "1.25", p.get("text_scale"))
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_theme_oled.png"))
        p = pick("roomy spacing", "Roomy spacing")
        check("...roomy spacing", p.get("roomy") == "1", p.get("roomy"))
        for _ in range(30):
            sv = json.load(open(settings_file, encoding="utf-8"))
            if sv.get("spacing") == "roomy":
                break
            time.sleep(0.1)
        check("...kept where the Python app reads them", sv.get("palette") == "oled" and sv.get("text_size") == 125 and sv.get("spacing") == "roomy",
              f"{sv.get('palette')} {sv.get('text_size')} {sv.get('spacing')}")
        pick("roomy spacing", "Standard spacing")
        pick("text size standard", "Text size Standard")
        p = pick("colors burrow", "Colors: Burrow (cool blue)")
        check("...and back to Burrow's own", p.get("theme_base") == "#151618" and p.get("text_scale") == "1" and p.get("roomy") == "0",
              f"{p.get('theme_base')} {p.get('text_scale')} {p.get('roomy')}")

        # a delete that fails says which program has the file open
        locked = os.path.join(sandbox, "locked.txt")
        open(locked, "w").write("busy")
        k32.CreateFileW.restype = W.HANDLE
        held = k32.CreateFileW(locked, 0x80000000, 0, None, 3, 0, None)   # GENERIC_READ, no sharing
        key(hwnd, 0x74)                                                # F5
        wait_probe(lambda p: "locked.txt" in names_of(p))
        select(hwnd, "locked.txt")
        shift_key(hwnd, 0x2E)
        wait_probe(lambda p: p["dialog"].startswith("Delete permanently"))
        key(hwnd, 0x25); key(hwnd, 0x0D)                               # Left: Delete
        p = wait_probe(lambda p: p["dialog"].startswith("Delete|"), 8)
        check("a file another program holds: the delete says which one", p.get("dialog", "").startswith("Delete|Windows couldn't delete 1 item")
              and "python" in p.get("dialog_detail", "").lower(), f"{p.get('dialog')} / {p.get('dialog_detail')}")
        key(hwnd, 0x0D)
        k32.CloseHandle(held)
        os.remove(locked)
        wait_probe(lambda p: p["dialog"] == "")

        # Windows integration, in the tests' own registry file
        def integrate(words, field, done):
            for _ in range(3):                                         # (a posted key can go missing: again)
                if probe().get("palette") == "1":
                    key(hwnd, 0x1B); wait_probe(lambda p: p["palette"] == "0")
                ctrl_shift_key(hwnd, ord("P"))
                if wait_probe(lambda p: p["palette"] == "1").get("palette") != "1":
                    continue
                type_text(hwnd, words)
                if wait_probe(lambda p: p["palette_items"].count("integrate_") == 1).get("palette_items", "").count("integrate_") != 1:
                    continue
                key(hwnd, 0x0D)
                p = wait_probe(lambda p: done(p[field]), 4)
                if done(p.get(field, "")):
                    return p
            return probe()
        for words, field, want in (("open folders in burrow", "open_folders", '" "%V"'), ("win+e opens", "win_e", '" --new-tab')):
            p = integrate(words, field, lambda v: v != "-")
            check(f"Tools ▸ {words}: Windows gets Burrow's command", p.get(field, "").lower() == f'"{EXE.lower()}{want.lower()}', p.get(field))
            p = integrate(words, field, lambda v: v == "-")
            check("...and again takes it away", p.get(field) == "-", p.get(field))
        wait_probe(lambda p: not p["status"].startswith(("Folders", "Win+E")), 8)
        wait_probe(lambda p: not p["status"].startswith("Bookmark"), 8)   # the message gone
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_toolbar.png"))

        # search: typing looks in the subfolders too (Burrow's own search: Everything's window
        # isn't on this desktop)
        deep = os.path.join(beta, "deep")
        os.makedirs(os.path.join(deep, "needles"), exist_ok=True)
        open(os.path.join(deep, "needle.txt"), "w").write("n")
        ctrl_key(hwnd, 0x46)                                           # Ctrl+F
        p = wait_probe(lambda p: p["find_open"] == "1")
        check("Ctrl+F opens the search bar", p.get("find_open") == "1", p.get("find_open"))
        type_text(hwnd, "needle")
        p = wait_probe(lambda p: p["searched"] == "1" and p["searching"] == "0", 6)
        check("typing searches the subfolders", p.get("names") == "needles|needle.txt" and p.get("places") == os.path.join("beta", "deep") + "|" + os.path.join("beta", "deep"), f"{p.get('names')} / {p.get('places')}")
        check("...the status bar says what it found", p.get("status", "").startswith("2 found"), p.get("status"))
        key(hwnd, 0x0D)                                                # Enter: the folder found opens
        p = wait_probe(lambda p: p["folder"] == os.path.join(deep, "needles"))
        check("Enter on a folder found opens it", p.get("folder") == os.path.join(deep, "needles") and p.get("filter") == "" and p.get("searched") == "0", p.get("folder"))
        key(hwnd, 0x25, alt=True)
        p = wait_probe(lambda p: p["folder"] == sandbox)
        type_text(hwnd, "needle")
        p = wait_probe(lambda p: p["searched"] == "1" and p["searching"] == "0", 6)
        key(hwnd, 0x1B)                                                # Esc: the folder again
        p = wait_probe(lambda p: p["searched"] == "0" and "alpha" in p["names"].split("|") and p["find_open"] == "0")
        check("Esc brings the folder back", p.get("filter") == "" and p.get("names", "").startswith("alpha|beta|"), p.get("names"))

        # Thumbnails and River: pictures of a folder's photos (a wide one, a tall one, a square)
        from PySide6.QtGui import QImage, QColor
        pics = os.path.join(out, "rs_app_pics")
        shutil.rmtree(pics, ignore_errors=True)
        os.makedirs(os.path.join(pics, "sub"))
        for name, w, h, col in (("wide.jpg", 400, 200, "#d04030"), ("tall.jpg", 200, 400, "#3070d0"), ("square.png", 300, 300, "#30a050")):
            img = QImage(w, h, QImage.Format_RGB32); img.fill(QColor(col)); img.save(os.path.join(pics, name))
        open(os.path.join(pics, "notes.txt"), "w").write("n")
        go(hwnd, pics)
        p = wait_probe(lambda p: p["folder"] == pics)
        # Space: the current file, big; the arrows go on through the list; Space or Esc closes
        select(hwnd, "square.png")
        key(hwnd, 0x20)
        p = wait_probe(lambda p: p["big"] == "1" and int(p["big_px"] or 0) >= 300, 5)
        check("Space shows the current file big", p.get("big") == "1" and p.get("big_name") == "square.png" and int(p.get("big_px") or 0) >= 300,
              f"{p.get('big')} {p.get('big_name')} {p.get('big_px')}")
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_big.png"))
        key(hwnd, 0x28)
        p = wait_probe(lambda p: p["big_name"] == "tall.jpg" and int(p["big_px"] or 0) > 0, 5)
        check("...Down shows the next one", p.get("big_name") == "tall.jpg" and p.get("current") == "tall.jpg", f"{p.get('big_name')} {p.get('current')}")
        key(hwnd, 0x20)
        p = wait_probe(lambda p: p["big"] == "0")
        check("...Space closes it", p.get("big") == "0", p.get("big"))
        key(hwnd, 0x20); wait_probe(lambda p: p["big"] == "1"); key(hwnd, 0x1B)
        p = wait_probe(lambda p: p["big"] == "0")
        check("...and so does Esc", p.get("big") == "0" and p.get("current") == "tall.jpg", p.get("big"))

        # Space, more: zooming into a big photo, Office files without Office, a PDF
        looks = os.path.join(out, "rs_app_look"); shutil.rmtree(looks, ignore_errors=True); os.makedirs(looks)
        img = QImage(3000, 2000, QImage.Format_RGB32); img.fill(QColor("#806040")); img.save(os.path.join(looks, "big.png"))
        def office(name, parts):
            with zipfile.ZipFile(os.path.join(looks, name), "w", zipfile.ZIP_DEFLATED) as z:
                for n, x in parts.items():
                    z.writestr(n, x)
        office("report.docx", {"word/document.xml": '<w:document xmlns:w="w"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>'
                                '<w:r><w:t>Quarterly report</w:t></w:r></w:p><w:p><w:r><w:t>Sales went up &amp; costs down.</w:t></w:r></w:p></w:body></w:document>'})
        office("sheet.xlsx", {"xl/workbook.xml": '<workbook><sheets><sheet name="Prices" sheetId="1" r:id="rId1"/></sheets></workbook>',
                              "xl/_rels/workbook.xml.rels": '<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>',
                              "xl/sharedStrings.xml": '<sst><si><t>Apples</t></si><si><t>Pears</t></si></sst>',
                              "xl/worksheets/sheet1.xml": '<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>3</v></c></row>'
                                                          '<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>5</v></c></row></sheetData></worksheet>'})
        office("deck.pptx", {"ppt/slides/slide1.xml": '<p:sld><a:p><a:r><a:t>Welcome</a:t></a:r></a:p></p:sld>',
                             "ppt/slides/slide2.xml": '<p:sld><a:p><a:r><a:t>Thanks</a:t></a:r></a:p></p:sld>'})
        pdf = (b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj "
               b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n")
        open(os.path.join(looks, "mini.pdf"), "wb").write(pdf)
        go(hwnd, looks)
        p = wait_probe(lambda p: p["folder"] == looks)
        select(hwnd, "big.png")
        key(hwnd, 0x20)
        p = wait_probe(lambda p: p["big"] == "1" and int(p["big_px"] or 0) >= 1600, 6)
        check("Space: a big photo shows at 1600 px", int(p.get("big_px") or 0) == 1600, p.get("big_px"))
        r = W.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r))
        pt = W.POINT(r.right // 2, r.bottom // 2); u32.ClientToScreen(hwnd, ctypes.byref(pt))
        mouse(hwnd, 0x0200, r.right // 2, r.bottom // 2)
        for _ in range(2):
            u32.PostMessageW(hwnd, 0x020A, (120 & 0xFFFF) << 16, (pt.y << 16) | (pt.x & 0xFFFF))   # the wheel, away from you
        p = wait_probe(lambda p: int(p["big_px"] or 0) > 1600, 8)
        check("...the wheel zooms in, and it's made again sharper", int(p.get("big_px") or 0) == 3000, p.get("big_px"))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_big_zoom.png"))
        for name, want, prose in (("deck.pptx", "SLIDE 1", True), ("mini.pdf", None, None), ("report.docx", "QUARTERLY REPORT", True), ("sheet.xlsx", "Prices", False)):
            key(hwnd, 0x28)                                            # big, deck, mini, report, sheet (by name)
            p = wait_probe(lambda p, n=name: p["big_name"] == n and (p["big_text"] != "" or p["big_previewer"] != "0" or n == "mini.pdf"), 6)
            if want:
                check(f"...{name} without Office: its text", p.get("big_text") == want or p.get("big_previewer") == "2", f"{p.get('big_text')!r} previewer {p.get('big_previewer')}")
            else:
                p = wait_probe(lambda p: p["big_name"] == "mini.pdf" and p["big_previewer"] != "1", 10)
                check("...a PDF goes to Windows' previewer (shown, or the page's picture if it can't here)", p.get("big_name") == "mini.pdf" and p.get("big_previewer") in ("0", "2"),
                      f"previewer {p.get('big_previewer')} px {p.get('big_px')}")
            if name == "report.docx":
                time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_big_docx.png"))
        key(hwnd, 0x1B)
        wait_probe(lambda p: p["big"] == "0")
        # richer previews: an archive's contents, and code in colors
        with zipfile.ZipFile(os.path.join(looks, "pack.zip"), "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("docs/readme.md", "hello " * 200); z.writestr("a.txt", "x")
        open(os.path.join(looks, "settings.json"), "w", encoding="utf-8").write('{\n  "name": "Burrow",\n  "size": 12\n}\n')
        for name, want, colored in (("pack.zip", "ZIP archive  ·  2 files, 1 folder", "1"), ("settings.json", "{", "1")):
            p = wait_probe(lambda p, n=name: n in p["names"].split("|"), 5)
            select(hwnd, name)
            key(hwnd, 0x20)
            p = wait_probe(lambda p, n=name, w=want: p["big"] == "1" and p["big_name"] == n and p["big_text"] == w and p["big_colored"] == colored, 8)
            check(f"Space: {name} shows {'what is inside' if name.endswith('.zip') else 'its text'}, in colors", p.get("big_text") == want and p.get("big_colored") == colored,
                  f"{p.get('big_name')} {p.get('big_text')!r} colored {p.get('big_colored')}")
            time.sleep(0.2); snapshot(hwnd, os.path.join(out, f"rs_app_big_{name.replace('.', '_')}.png"))
            key(hwnd, 0x1B)
            wait_probe(lambda p: p["big"] == "0")

        # archives as folders: Enter on pack.zip opens it, its folders open, Up comes back out
        arc = "::arc:" + os.path.join(looks, "pack.zip") + "|"
        select(hwnd, "pack.zip")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == arc and p["names"] == "docs|a.txt", 6)
        check("an archive opens as a folder (Enter on pack.zip)", p.get("folder") == arc and p.get("names") == "docs|a.txt", f"{p.get('folder')}: {p.get('names')}")
        check("...titled with the archive's name", wait_title(hwnd, "pack.zip — Burrow"), repr(title(hwnd)))
        select(hwnd, "docs")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p["folder"] == arc + "docs" and p["names"] == "readme.md", 5)
        check("...its folders open too", p.get("names") == "readme.md", f"{p.get('folder')}: {p.get('names')}")
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_archive.png"))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == arc, 5)
        check("...Up goes to the archive's top", p.get("folder") == arc, p.get("folder"))
        key(hwnd, 0x08)
        p = wait_probe(lambda p: p["folder"] == looks, 5)
        check("...and then out to its folder", p.get("folder") == looks, p.get("folder"))

        # flat view: every file under a folder in one list, each with its subfolder
        flatdir = os.path.join(out, "rs_app_flat"); shutil.rmtree(flatdir, ignore_errors=True)
        for rel in ("c.txt", os.path.join("a", "b.txt"), os.path.join("d", "e", "f.txt")):
            os.makedirs(os.path.dirname(os.path.join(flatdir, rel)), exist_ok=True)
            open(os.path.join(flatdir, rel), "w").write(rel)
        go(hwnd, "::flat:" + flatdir)
        p = wait_probe(lambda p: p["folder"] == "::flat:" + flatdir and p["names"] == "b.txt|c.txt|f.txt", 6)
        check("flat view lists every file under the folder, no folders", p.get("names") == "b.txt|c.txt|f.txt", f"{p.get('folder')}: {p.get('names')}")
        check("...titled with the folder", wait_title(hwnd, "All files in rs_app_flat — Burrow"), repr(title(hwnd)))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_flat.png"))
        key(hwnd, 0x26, alt=True)                                      # Alt+Up: back to the folder
        p = wait_probe(lambda p: p["folder"] == flatdir, 5)
        check("...and Up goes back to the folder itself", p.get("folder") == flatdir and p.get("names") == "a|d|c.txt", f"{p.get('folder')}: {p.get('names')}")
        # the disk usage map: the folder's items as tiles, biggest first (d: 9 bytes, a: 7, c.txt: 5)
        go(hwnd, "::usage:" + flatdir)
        p = wait_probe(lambda p: p["folder"] == "::usage:" + flatdir and p.get("usage") == "d|a|c.txt", 8)
        check("disk usage map: tiles biggest first", p.get("usage") == "d|a|c.txt", f"{p.get('folder')}: {p.get('usage')}")
        check("...titled Disk usage of the folder", wait_title(hwnd, "Disk usage of rs_app_flat — Burrow"), repr(title(hwnd)))
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_usage.png"))
        go(hwnd, "::usage:" + os.path.join(flatdir, "d"))
        p = wait_probe(lambda p: p.get("usage") == "e", 5)
        check("...a folder's own map", p.get("usage") == "e", p.get("usage"))
        go(hwnd, looks)
        wait_probe(lambda p: p["folder"] == looks, 5)

        # the tools (☰ ▸ Tools; here by the palette): each in a window of its own
        tl = os.path.join(out, "rs_app_tools"); shutil.rmtree(tl, ignore_errors=True)
        ren, dup, lft, rgt = (os.path.join(tl, d) for d in ("ren", "dup", "L", "R"))
        for d in (ren, os.path.join(dup, "sub"), lft, rgt):
            os.makedirs(d)
        for n in ("IMG_001.jpg", "IMG_002.jpg", "notes.txt"):
            open(os.path.join(ren, n), "w").write(n)
        data = b"same" * 50000
        open(os.path.join(dup, "a.bin"), "wb").write(data); open(os.path.join(dup, "sub", "b.bin"), "wb").write(data)
        open(os.path.join(dup, "c.bin"), "wb").write(data[:-1] + b"x")
        open(os.path.join(rgt, "both.txt"), "w").write("old"); os.utime(os.path.join(rgt, "both.txt"), (time.time() - 3600, time.time() - 3600))
        open(os.path.join(lft, "both.txt"), "w").write("new!"); open(os.path.join(lft, "new.txt"), "w").write("n"); open(os.path.join(rgt, "old.txt"), "w").write("o")
        def tool_window(words, name):
            ctrl_shift_key(hwnd, ord("P"))
            wait_probe(lambda p: p["palette"] == "1")
            type_text(hwnd, words)
            wait_probe(lambda p: p["palette_items"].count("|") == 0 and p["palette_items"] != "")
            key(hwnd, 0x0D)
            for _ in range(60):
                hs = []
                u32.EnumDesktopWindows(desk, ENUMPROC(lambda h, _: hs.append(h) or True), 0)
                for h in hs:
                    pid = W.DWORD(); u32.GetWindowThreadProcessId(h, ctypes.byref(pid))
                    if pid.value == pi.dwProcessId and u32.IsWindowVisible(h) and title(h) == name:
                        return h
                time.sleep(0.05)
            return None
        # Settings: a drop-down over the top right (the gear, Ctrl+, or ☰ ▸ Tools ▸ Settings…)
        ctrl_shift_key(hwnd, ord("P"))
        wait_probe(lambda p: p["palette"] == "1")
        type_text(hwnd, "tools settings")
        wait_probe(lambda p: p["palette_items"].count("|") == 0 and p["palette_items"] != "")
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p.get("settings_open") == "1")
        rows = p.get("settings_rows", "").split("|")
        check("Settings opens as a drop-down, showing what's set", "theme=2" in rows and "palette=0" in rows and "spacing=0" in rows
              and "text_size=1" in rows and "run_in_background=0" in rows and p.get("settings_current") == "theme", f"{p.get('settings_rows')} at {p.get('settings_current')}")
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_settings.png"))
        type_text(hwnd, "teracopy close")
        p = wait_probe(lambda p: p.get("settings_rows") == "teracopy_close=0")
        check("...typing narrows it to the settings that match", p.get("settings_rows") == "teracopy_close=0", p.get("settings_rows"))
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: p.get("settings_rows") == "teracopy_close=1")
        check("...Enter flips a switch at once", p.get("settings_rows") == "teracopy_close=1", p.get("settings_rows"))
        for _ in range(30):
            sv = json.load(open(settings_file, encoding="utf-8"))
            if sv.get("teracopy_close") is True:
                break
            time.sleep(0.1)
        check("...and it's saved", sv.get("teracopy_close") is True, str(sv.get("teracopy_close")))
        key(hwnd, 0x0D)
        wait_probe(lambda p: p.get("settings_rows") == "teracopy_close=0")
        ctrl_key(hwnd, ord("A")); key(hwnd, 0x08)                      # the search cleared: every setting
        p = wait_probe(lambda p: p.get("settings_rows", "").startswith("theme=2|"))
        key(hwnd, 0x28)                                                # Down: Colors
        p = wait_probe(lambda p: p.get("settings_current") == "palette")
        check("...Down moves to the next setting", p.get("settings_current") == "palette", p.get("settings_current"))
        key(hwnd, 0x27)                                                # Right: the next palette
        p = wait_probe(lambda p: "palette=1" in p.get("settings_rows", "").split("|"))
        check("...Right moves a choice on", "palette=1" in p.get("settings_rows", "").split("|"), p.get("settings_rows"))
        key(hwnd, 0x25)                                                # Left: back
        p = wait_probe(lambda p: "palette=0" in p.get("settings_rows", "").split("|"))
        check("...Left moves it back", "palette=0" in p.get("settings_rows", "").split("|"), p.get("settings_rows"))
        key(hwnd, 0x1B)
        p = wait_probe(lambda p: p.get("settings_open") == "0")
        check("...Esc closes it", p.get("settings_open") == "0", p.get("settings_open"))
        # bulk rename: the selected items, "IMG_" taken out, Enter; Ctrl+Z undoes it
        go(hwnd, ren)
        p = wait_probe(lambda p: p["folder"] == ren)
        ctrl_key(hwnd, ord("A")); wait_probe(lambda p: p["selected"].count("|") == 2)
        th = tool_window("bulk rename", "Bulk rename")
        p = wait_probe(lambda p: p["rename_open"] == "1")
        check("Bulk rename opens its window, with the folder's items", th is not None and p.get("rename_rows", "").count(">") == 3, p.get("rename_rows"))
        if th:
            for _ in range(3):                                         # (keys lost under load: again)
                time.sleep(0.3)
                type_text(th, "IMG_")
                p = wait_probe(lambda p: "IMG_001.jpg>001.jpg" in p["rename_rows"], 4)
                if "IMG_001.jpg>001.jpg" in p.get("rename_rows", ""):
                    break
                ctrl_key(th, ord("A")); key(th, 0x08)                  # what got through, cleared
            check("...shows the new names as they're typed", "IMG_001.jpg>001.jpg" in p.get("rename_rows", "") and p.get("rename_ok") == "1", p.get("rename_rows"))
            time.sleep(0.2); snapshot(th, os.path.join(out, "rs_app_tool_rename.png"))
            key(th, 0x0D)                                              # Enter
            p = wait_probe(lambda p: p["rename_open"] == "0" and "001.jpg" in p["names"], 5)
            check("...Enter renames, and the window closes", sorted(os.listdir(ren)) == ["001.jpg", "002.jpg", "notes.txt"], str(sorted(os.listdir(ren))))
            for _ in range(2):                                         # (a key posted as the tool closes can go missing)
                ctrl_key(hwnd, ord("Z"))
                p = wait_probe(lambda p: "IMG_001.jpg" in p["names"], 5)
                if "IMG_001.jpg" in p.get("names", ""):
                    break
            check("...and Ctrl+Z gives the old names back", sorted(os.listdir(ren)) == ["IMG_001.jpg", "IMG_002.jpg", "notes.txt"], str(sorted(os.listdir(ren))))
        # find duplicates: Enter finds; the copy that isn't the oldest is ticked; Ctrl+D to the Recycle Bin
        for _ in range(3):                                             # (a key lost under load: again)
            go(hwnd, dup)
            if wait_probe(lambda p: p["folder"] == dup).get("folder") == dup:
                break
        th = tool_window("find duplicates", "Find duplicates")
        p = wait_probe(lambda p: p["dupes_open"] == "1")
        # (on this folder: were it still on ren, its 3 items would hold no copies)
        check("Find duplicates opens its window, on the folder that's open", th is not None and p.get("dupes_open") == "1" and p.get("dupes_folder") == dup,
              f"on {p.get('dupes_folder')}, the list on {p.get('folder')}")
        if th:
            time.sleep(0.3)
            key(th, 0x0D)
            p = wait_probe(lambda p: p["dupes_busy"] == "0" and p["dupes_groups"] != "0", 8)
            check("...finds the one file with a copy (not the one that only starts the same)", p.get("dupes_groups") == "1" and p.get("dupes_ticked") == "1",
                  f"{p.get('dupes_groups')} groups, {p.get('dupes_ticked')} ticked: {p.get('dupes_status')} (in {p.get('dupes_folder')})")
            time.sleep(0.2); snapshot(th, os.path.join(out, "rs_app_tool_dupes.png"))
            ctrl_key(th, ord("D"))
            p = wait_probe(lambda p: p["dupes_groups"] == "0", 6)
            left = [os.path.exists(os.path.join(dup, "a.bin")), os.path.exists(os.path.join(dup, "sub", "b.bin"))]
            check("...Ctrl+D sends the extra copy to the Recycle Bin, one stays", left.count(True) == 1 and os.path.exists(os.path.join(dup, "c.bin")), str(left))
            key(th, 0x1B)
            p = wait_probe(lambda p: p["dupes_open"] == "0")
            check("...and Esc closes it", p.get("dupes_open") == "0", p.get("dupes_status"))
        # checksums: SHA-256 of the selected file; a pasted MD5 switches to MD5 and matches;
        # opened on a checksum list it checks the files the list names
        sums = os.path.join(tl, "sums"); os.makedirs(sums, exist_ok=True)
        open(os.path.join(sums, "abc.txt"), "wb").write(b"abc"); open(os.path.join(sums, "other.txt"), "wb").write(b"x")
        abc256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        open(os.path.join(sums, "SHA256SUMS"), "w").write(f"{abc256}  abc.txt\n{abc256} *other.txt\n{abc256}  gone.bin\n")
        open(CLIP, "w").write("")
        for _ in range(3):
            go(hwnd, sums)
            if wait_probe(lambda p: p["folder"] == sums).get("folder") == sums:
                break
        select(hwnd, "abc.txt")
        th = tool_window("checksums", "Checksums")
        p = wait_probe(lambda p: p["sums_open"] == "1" and p["sums_busy"] == "0" and abc256 in p["sums_rows"], 6)
        check("Checksums opens on the selected file and reads its SHA-256", th is not None and p.get("sums_rows") == f"abc.txt={abc256}" and p.get("sums_algo") == "SHA-256",
              f"{p.get('sums_rows')} ({p.get('sums_algo')}): {p.get('sums_status')}")
        if th:
            time.sleep(0.3)
            type_text(th, "900150983CD24FB0D6963F7D28E17F72")
            p = wait_probe(lambda p: p["sums_algo"] == "MD5" and p["sums_busy"] == "0" and p["sums_status"].startswith("Matches"), 6)
            check("...a pasted MD5 switches to MD5 and says which file it matches", p.get("sums_status") == "Matches abc.txt", f"{p.get('sums_algo')}: {p.get('sums_status')}")
            time.sleep(0.2); snapshot(th, os.path.join(out, "rs_app_tool_checksums.png"))
            key(th, 0x1B)
            p = wait_probe(lambda p: p["sums_open"] == "0")
            check("...and Esc closes it", p.get("sums_open") == "0", p.get("sums_status"))
        select(hwnd, "SHA256SUMS")
        th = tool_window("checksums", "Checksums")
        p = wait_probe(lambda p: p["sums_open"] == "1" and p["sums_busy"] == "0" and "other.txt=" in p["sums_rows"] and abc256 in p["sums_rows"], 6)
        check("Opened on a checksum list, it checks the files it names", p.get("sums_status") == "1 OK · 1 don't match · 1 missing" and "gone.bin=missing" in p.get("sums_rows", ""),
              f"{p.get('sums_rows')}: {p.get('sums_status')}")
        if th:
            key(th, 0x1B); wait_probe(lambda p: p["sums_open"] == "0")
        # the shelf: Add to shelf from two folders, then Copy shelf here and Move shelf here
        def ctx_pick(name, item_id):
            p = select(hwnd, name)
            right_click(hwnd, name_x(hwnd), row_y(hwnd, names_of(p).index(name)))
            p = wait_probe(lambda p: p["menu"] != "")
            shown = [m for m in p.get("menu", "").split(",") if m != "|" and not m.startswith("!")]
            if item_id not in shown:
                key(hwnd, 0x1B); wait_probe(lambda p: p["menu"] == "")
                return p.get("menu", "")
            for _ in range(shown.index(item_id) + 1):
                key(hwnd, 0x28)
            key(hwnd, 0x0D)
            wait_probe(lambda p: p["menu"] == "")
            return p.get("menu", "")
        shelf_to = os.path.join(tl, "shelfto"); os.makedirs(shelf_to, exist_ok=True)
        ctx_pick("abc.txt", "shelf_add")
        p = wait_probe(lambda p: p["shelf"] == "abc.txt")
        for _ in range(3):
            go(hwnd, dup)
            if wait_probe(lambda p: p["folder"] == dup).get("folder") == dup:
                break
        ctx_pick("c.bin", "shelf_add")
        p = wait_probe(lambda p: p["shelf"] == "abc.txt|c.bin")
        check("Add to shelf puts files from two folders on the shelf", p.get("shelf") == "abc.txt|c.bin", p.get("shelf"))
        menu = ctx_pick("c.bin", "")
        check("...and their menu then offers Remove from shelf", ",shelf_add," in menu, menu)   # (same id, other label)
        for _ in range(3):
            go(hwnd, shelf_to)
            if wait_probe(lambda p: p["folder"] == shelf_to).get("folder") == shelf_to:
                break
        time.sleep(0.2); snapshot(hwnd, os.path.join(out, "rs_app_shelf.png"))
        right_click(hwnd, beside_x(hwnd), row_y(hwnd, 2))
        p = wait_probe(lambda p: p["menu"] != "")
        check("The folder's menu offers Copy shelf here and Move shelf here", p.get("menu", "").replace("!", "").startswith("paste,paste_tc,paste_builtin,shelf_copy_here,shelf_move_here,|,"), p.get("menu"))
        shown = [m for m in p.get("menu", "").split(",") if m != "|" and not m.startswith("!")]
        for _ in range(shown.index("shelf_copy_here") + 1):
            key(hwnd, 0x28)
        key(hwnd, 0x0D)
        p = wait_probe(lambda p: sorted(names_of(p)) == ["abc.txt", "c.bin"], 8)
        check("...Copy shelf here copies them, and they stay on the shelf",
              sorted(os.listdir(shelf_to)) == ["abc.txt", "c.bin"] and os.path.exists(os.path.join(sums, "abc.txt")) and p.get("shelf") == "abc.txt|c.bin", f"{sorted(os.listdir(shelf_to))} {p.get('shelf')}")
        shelf_mv = os.path.join(tl, "shelfmv"); os.makedirs(shelf_mv, exist_ok=True)
        for _ in range(3):
            go(hwnd, shelf_mv)
            if wait_probe(lambda p: p["folder"] == shelf_mv).get("folder") == shelf_mv:
                break
        right_click(hwnd, beside_x(hwnd), row_y(hwnd, 2))
        p = wait_probe(lambda p: p["menu"] != "")
        shown = [m for m in p.get("menu", "").split(",") if m != "|" and not m.startswith("!")]
        if "shelf_move_here" in shown:
            for _ in range(shown.index("shelf_move_here") + 1):
                key(hwnd, 0x28)
            key(hwnd, 0x0D)
        else:
            key(hwnd, 0x1B)
        p = wait_probe(lambda p: sorted(names_of(p)) == ["abc.txt", "c.bin"] and p["shelf"] == "", 8)
        check("...Move shelf here moves them, and the shelf empties",
              sorted(os.listdir(shelf_mv)) == ["abc.txt", "c.bin"] and not os.path.exists(os.path.join(sums, "abc.txt")) and p.get("shelf") == "", f"{sorted(os.listdir(shelf_mv))} {p.get('shelf')}")
        # saved workspaces: Go ▸ Save workspace keeps this window's tabs; then Forget is offered
        def palette_run(words):
            ctrl_shift_key(hwnd, ord("P"))
            wait_probe(lambda p: p["palette"] == "1")
            type_text(hwnd, words)
            p = wait_probe(lambda p: p["palette_items"].count("|") == 0 and p["palette_items"] != "")
            key(hwnd, 0x0D)
            wait_probe(lambda p: p["palette"] == "0")
            return p.get("palette_items", "")
        palette_run("save workspace")
        p = wait_probe(lambda p: p.get("workspace_showing", "") != "", 4)
        check("Go ▸ Save workspace keeps this window's tabs, named after their folders",
              p.get("workspace_showing") != "" and p.get("workspaces") == p.get("workspace_showing") and p.get("status", "").startswith("Saved workspace"),
              f"{p.get('workspaces')} / {p.get('workspace_showing')}: {p.get('status')}")
        items = palette_run("forget workspace")
        p = wait_probe(lambda p: p.get("workspaces", "x") == "", 4)
        check("...and Forget workspace takes it away", p.get("workspaces") == "" and p.get("workspace_showing") == "", f"{items}: {p.get('workspaces')}")
        # compare & sync: this tab's folder against the next tab's; update the right; Ctrl+S
        ctrl_key(hwnd, 0x09); wait_probe(lambda p: p["active"] == "1")
        go(hwnd, rgt); wait_probe(lambda p: p["folder"] == rgt)
        ctrl_key(hwnd, 0x09); wait_probe(lambda p: p["active"] == "0")
        go(hwnd, lft); wait_probe(lambda p: p["folder"] == lft)
        th = tool_window("compare", "Compare & sync")
        check("Compare & sync opens its window", th is not None and wait_probe(lambda p: p["cmp_open"] == "1").get("cmp_open") == "1")
        if th:
            time.sleep(0.3)
            key(th, 0x0D)
            p = wait_probe(lambda p: p["cmp_busy"] == "0" and p["cmp_rows"] != "", 6)
            check("...shows what differs, and what Sync will do", p.get("cmp_rows") == "both.txt:left newer:→|new.txt:only left:→|old.txt:only right:", f"{p.get('cmp_rows')} / {p.get('cmp_status')}")
            time.sleep(0.2); snapshot(th, os.path.join(out, "rs_app_tool_compare.png"))
            ctrl_key(th, ord("S"))
            p = wait_probe(lambda p: p["cmp_confirming"] == "1", 4)
            check("...Ctrl+S first says what Sync will do, and changes nothing yet", p.get("cmp_confirming") == "1"
                  and open(os.path.join(rgt, "both.txt")).read() != "new!", p.get("cmp_confirming"))
            ctrl_key(th, ord("S"))
            p = wait_probe(lambda p: p["cmp_busy"] == "0" and p["cmp_rows"] == "old.txt:only right:", 8)
            check("...and Ctrl+S again syncs: the right gets what's new or newer", open(os.path.join(rgt, "both.txt")).read() == "new!" and os.path.exists(os.path.join(rgt, "new.txt"))
                  and os.path.exists(os.path.join(rgt, "old.txt")), p.get("cmp_rows"))
            key(th, 0x1B)
            wait_probe(lambda p: p["cmp_open"] == "0")
        ctrl_key(hwnd, 0x09); wait_probe(lambda p: p["active"] == "1")
        go(hwnd, alpha); wait_probe(lambda p: p["folder"] == alpha)
        ctrl_key(hwnd, 0x09); wait_probe(lambda p: p["active"] == "0")

        go(hwnd, pics)
        p = wait_probe(lambda p: p["folder"] == pics)
        ctrl_shift_key(hwnd, ord("7"))                                 # Ctrl+Shift+7
        p = wait_probe(lambda p: p["view"] == "thumbs" and p["tiles"] == "5")
        check("Ctrl+Shift+7 shows Thumbnails", p.get("view") == "thumbs" and p.get("tiles") == "5", f"{p.get('view')} {p.get('tiles')}")
        p = wait_probe(lambda p: p["thumbs_shown"] == "3", 8)
        check("...with the photos' pictures (the others keep their icons)", p.get("thumbs_shown") == "3", p.get("thumbs_shown"))
        tl = tiles_of(p)
        check("...in a grid of equal tiles", len({r[2:] for r in tl.values()}) == 1 and tl.get("sub", (9, 9))[:2] == (4, 4), p.get("tile_rects"))
        sq = tl.get("square.png", (0, 0, 0, 0))
        click(hwnd, int((LIST_X + sq[0] + sq[2] / 2) * s), int((LIST_Y - 28 + sq[1] + sq[3] / 2) * s))
        p = wait_probe(lambda p: p["selected"] == "square.png")
        check("a click on a tile selects it", p.get("selected") == "square.png", p.get("selected"))
        key(hwnd, 0x27)                                                # Right
        p = wait_probe(lambda p: p["current"] == "tall.jpg")
        check("Right moves to the next tile", p.get("current") == "tall.jpg" and p.get("selected") == "tall.jpg", p.get("current"))
        key(hwnd, 0x24); key(hwnd, 0x0D)                               # Home, Enter: the folder opens
        p = wait_probe(lambda p: p["folder"] == os.path.join(pics, "sub"))
        check("Enter on a folder's tile opens it (still in Thumbnails)", p.get("folder") == os.path.join(pics, "sub") and p.get("view") == "thumbs", p.get("folder"))
        key(hwnd, 0x25, alt=True)
        p = wait_probe(lambda p: p["folder"] == pics)
        ctrl_shift_key(hwnd, ord("8"))                                 # Ctrl+Shift+8: River
        p = wait_probe(lambda p: p["view"] == "river" and abs(tiles_of(p).get("wide.jpg", (0, 0, 1, 1))[2] / tiles_of(p).get("wide.jpg", (0, 0, 1, 1))[3] - 2) < 0.1)
        tl = tiles_of(p)
        wide, tall = tl.get("wide.jpg", (0, 0, 1, 1)), tl.get("tall.jpg", (0, 0, 1, 1))
        check("River: each picture as wide as its shape", p.get("view") == "river" and abs(wide[2] / wide[3] - 2) < 0.1 and abs(tall[2] / tall[3] - 0.5) < 0.1, p.get("tile_rects"))
        h0 = wide[3]
        ctrl_wheel(hwnd, int((LIST_X + 300) * s), int((LIST_Y + 100) * s), 2)
        p = wait_probe(lambda p: p["icon_px"] == "24")
        check("Ctrl+wheel makes them bigger", p.get("icon_px") == "24" and tiles_of(p).get("wide.jpg", (0, 0, 0, 0))[3] > h0, f"{p.get('icon_px')} {p.get('tile_rects')}")
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_river.png"))
        ctrl_shift_key(hwnd, ord("7"))
        p = wait_probe(lambda p: p["view"] == "thumbs" and p["thumbs_shown"] == "3")
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_thumbs.png"))
        ctrl_wheel(hwnd, int((LIST_X + 300) * s), int((LIST_Y + 100) * s), -2)
        p = wait_probe(lambda p: p["icon_px"] == "16")
        ctrl_shift_key(hwnd, ord("6"))
        p = wait_probe(lambda p: p["view"] == "list" and p["tiles"] == "0")
        check("Ctrl+Shift+6 goes back to the list", p.get("view") == "list" and p.get("tiles") == "0" and p.get("icon_px") == "16", f"{p.get('view')} {p.get('icon_px')}")

        # Columns view: the folders leading here, this one's column, a peek or a preview
        open(os.path.join(pics, "sub", "inside.txt"), "w").write("i")
        ctrl_shift_key(hwnd, ord("L"))                                 # Ctrl+Shift+L
        p = wait_probe(lambda p: p["view"] == "columns" and p["columns"].endswith(">rs_app_pics"))
        cols = p.get("columns", "").split("|")
        check("Ctrl+Shift+L shows Columns: the drives, then each folder on the way here", p.get("view") == "columns" and cols[0].startswith("drives>") and cols[0].endswith("(C:)")
              and cols[-1] == os.path.dirname(pics) + ">rs_app_pics" and len(cols) == len(pics.split(os.sep)), p.get("columns"))
        key(hwnd, 0x24)                                                # Home: the folder "sub"
        p = wait_probe(lambda p: p["current"] == "sub" and p["peek"] == "inside.txt")
        check("a folder selected shows what's in it in the next column", p.get("peek") == "inside.txt", p.get("peek"))
        key(hwnd, 0x28)                                                # Down: notes.txt
        p = wait_probe(lambda p: p["preview"] == "notes.txt", 8)        # (a busy PC: thumbnails of the photos load too)
        check("a file selected shows a preview", p.get("preview") == "notes.txt" and p.get("peek") == "", p.get("preview"))
        key(hwnd, 0x28)                                                # square.png: its picture
        p = wait_probe(lambda p: p["preview"] == "square.png" and p["preview_picture"] == "1", 8)
        check("...with the picture for a photo", p.get("preview") == "square.png" and p.get("preview_picture") == "1", f"{p.get('preview')} {p.get('preview_picture')}")
        for _ in range(3):                                             # Home (a posted key can go missing)
            key(hwnd, 0x24)
            if wait_probe(lambda p: p["current"] == "sub").get("current") == "sub":
                break
        key(hwnd, 0x27)                                                # Right: into "sub"
        p = wait_probe(lambda p: p["folder"] == os.path.join(pics, "sub") and p["columns"].endswith(">sub") and p["current"] == "inside.txt")
        check("Right goes into the folder; its column follows", p.get("folder") == os.path.join(pics, "sub") and p.get("columns", "").endswith(pics + ">sub")
              and p.get("current") == "inside.txt", f"{p.get('folder')} {p.get('current')}")
        key(hwnd, 0x25)                                                # Left: back out, "sub" selected
        p = wait_probe(lambda p: p["folder"] == pics and p["current"] == "sub")
        check("Left comes back out with the folder selected", p.get("folder") == pics and p.get("current") == "sub", f"{p.get('folder')} {p.get('current')}")
        p = wait_probe(lambda p: p["peek"] == "inside.txt")
        r2 = W.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r2))
        ncols = len(p.get("columns", "").split("|"))
        area = r2.right / s - LIST_X
        main_x = ncols * 231 - max(0, (ncols + 2) * 231 - area)
        click(hwnd, int((LIST_X + main_x + 231 + 60) * s), int((LIST_Y - 28 + ROW_H / 2) * s))
        p = wait_probe(lambda p: p["folder"] == os.path.join(pics, "sub"))
        check("a click in the peek opens that folder with what was clicked selected", p.get("folder") == os.path.join(pics, "sub") and p.get("selected") == "inside.txt", f"{p.get('folder')} {p.get('selected')}")
        time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_columns.png"))
        key(hwnd, 0x25); p = wait_probe(lambda p: p["folder"] == pics); key(hwnd, 0x24); key(hwnd, 0x28); key(hwnd, 0x28)
        p = wait_probe(lambda p: p["preview_picture"] == "1", 6); time.sleep(0.3); snapshot(hwnd, os.path.join(out, "rs_app_preview.png"))
        ctrl_shift_key(hwnd, ord("6"))
        p = wait_probe(lambda p: p["view"] == "list" and p["columns"] == "")
        check("...and back to the list: the columns go", p.get("view") == "list" and p.get("columns") == "" and p.get("peek") == "", p.get("columns"))
        for _ in range(3):                                             # a posted Shift can go missing ("C;"): type again
            go(hwnd, sandbox)
            p = wait_probe(lambda p: p["folder"] == sandbox)
            if p.get("folder") == sandbox:
                break
            key(hwnd, 0x1B); time.sleep(0.2)                           # Esc: out of the address

        click(hwnd, bx, row_y(hwnd, 14))
        drag(hwnd, bx, row_y(hwnd, 0) - 4, bx - 60, row_y(hwnd, 3))
        time.sleep(0.3)
        pic = os.path.join(out, "rs_app.png")
        check("picture of the window saved", snapshot(hwnd, pic), pic)
        code = W.DWORD(); k32.GetExitCodeProcess(pi.hProcess, ctypes.byref(code))
        check("still running", code.value == 259, f"(exit code {code.value:#x})")

        # closing saves the session and the window's place; the next start (no folder given)
        # brings them back
        key(hwnd, 0x42, alt=True)                                      # Alt+B: the sidebar hidden (kept too)
        wait_probe(lambda p: p["sidebar"] == "0")
        r0 = W.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r0))
        u32.SetWindowPos(hwnd, None, r0.left + 30, r0.top + 20, r0.right - r0.left - 80, r0.bottom - r0.top - 50, 0x0014)   # SWP_NOZORDER | SWP_NOACTIVATE
        time.sleep(0.3)
        moved = W.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(moved))
        u32.PostMessageW(hwnd, 0x0010, 0, 0)                           # WM_CLOSE
        check("closing the window ends the app", k32.WaitForSingleObject(pi.hProcess, 5000) == 0)
        saved = json.load(open(settings_file, encoding="utf-8"))
        check("tabs saved in settings.json", saved.get("session_tabs") == [sandbox, alpha] and saved.get("session_current") == 0, str(saved.get("session_tabs")))
        check("...hidden files setting saved, the others left alone", saved.get("show_hidden") is False and saved.get("theme") == "dark" and saved.get("new_tab_path") == beta, str(saved))
        os.remove(PROBE)
        pi2 = PROCESS_INFORMATION()
        k32.CreateProcessW(EXE, f'"{EXE}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block), os.path.dirname(EXE),
                           ctypes.byref(si), ctypes.byref(pi2))
        started.append(pi2)
        u32.WaitForInputIdle(pi2.hProcess, 10000)
        h2 = None
        for _ in range(40):
            h2 = window(desk, pi2.dwProcessId)
            if h2:
                break
            time.sleep(0.05)
        p = wait_probe(lambda p: p["folder"] == sandbox)
        check("the next start restores the tabs", p.get("tabs") == f"{sandbox}|{alpha}" and p.get("active") == "0" and p.get("folder") == sandbox, p.get("tabs"))
        check("...with the sidebar still hidden", p.get("sidebar") == "0" and saved.get("sidebar_shown") is False, p.get("sidebar"))
        check("...and the bookmark kept", p.get("bookmarks") == os.path.basename(sandbox)
              and saved.get("bookmarks") == [{"name": os.path.basename(sandbox), "path": sandbox}], str(saved.get("bookmarks")))
        key(h2, 0x42, alt=True)
        back = W.RECT(); u32.GetWindowRect(h2, ctypes.byref(back))
        check("...and the window where it was, as big as it was", (back.left, back.top, back.right, back.bottom) == (moved.left, moved.top, moved.right, moved.bottom)
              and saved.get("rs_window", [0] * 5)[4] == 0, f"{(back.left, back.top, back.right, back.bottom)} vs {(moved.left, moved.top, moved.right, moved.bottom)} {saved.get('rs_window')}")
        ctrl_key(h2, 0x09)
        p = wait_probe(lambda p: p["folder"] == alpha)
        check("...the other tab is read when first shown", p.get("folder") == alpha and p.get("names") == "in alpha.txt", p.get("names"))
        ctrl_key(h2, 0x57)
        p = wait_probe(lambda p: p["tabs"] == sandbox)
        ctrl_key(h2, 0x57)                                             # the last tab: closes the window
        check("Ctrl+W on the last tab closes the window", k32.WaitForSingleObject(pi2.hProcess, 5000) == 0)
        saved = json.load(open(settings_file, encoding="utf-8"))
        check("...and that tab is the one restored next time", saved.get("session_tabs") == [sandbox], str(saved.get("session_tabs")))

        # updates, offline: a copy of Burrow is told of a newer nightly by a file of ours (never
        # GitHub), shows Update, and Tools ▸ Update to … swaps its exe and starts the new one
        import zipfile, hashlib
        upd = os.path.join(out, "rs_update"); shutil.rmtree(upd, ignore_errors=True)
        os.makedirs(os.path.join(upd, "app")); os.makedirs(os.path.join(upd, "zip", "Burrow")); os.makedirs(os.path.join(upd, "appdata", "Burrow"))
        app_exe = os.path.join(upd, "app", "Burrow.exe"); shutil.copy(EXE, app_exe)
        new_exe = os.path.join(upd, "zip", "Burrow", "Burrow.exe"); shutil.copy(EXE, new_exe)
        open(new_exe, "ab").write(b"BURROW-UPDATE-TEST")              # runs the same, but it's told apart
        zpath = os.path.join(upd, "Burrow-nightly-2099-01-01-windows-x64.zip")
        with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED) as z:
            z.write(new_exe, "Burrow/Burrow.exe")
        feed = os.path.join(upd, "feed.json")
        json.dump([{"tag_name": "nightly-2099-01-01", "prerelease": True, "target_commitish": "f" * 40, "published_at": "2099-01-01T00:00:00Z",
                    "assets": [{"name": os.path.basename(zpath), "browser_download_url": "file:///" + zpath.replace(os.sep, "/"),
                                "digest": "sha256:" + hashlib.sha256(open(zpath, "rb").read()).hexdigest()}]}], open(feed, "w"))
        json.dump({"session_tabs": [sandbox], "check_updates": True, "preview_pane": False}, open(os.path.join(upd, "appdata", "Burrow", "settings.json"), "w"))
        env3 = dict(env); env3["APPDATA"] = os.path.join(upd, "appdata"); env3["BURROW_UPDATE_FEED"] = feed
        block3 = "".join(f"{k}={v}\0" for k, v in env3.items()) + "\0"
        os.remove(PROBE)
        pi3 = PROCESS_INFORMATION()
        k32.CreateProcessW(app_exe, f'"{app_exe}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block3), os.path.dirname(app_exe),
                           ctypes.byref(si), ctypes.byref(pi3))
        started.append(pi3)
        u32.WaitForInputIdle(pi3.hProcess, 10000)
        h3 = None
        for _ in range(40):
            h3 = window(desk, pi3.dwProcessId)
            if h3:
                break
            time.sleep(0.05)
        p = wait_probe(lambda p: p["update"] != "", 12)
        check("a newer nightly brings the Update button", p.get("update") == "nightly-2099-01-01", p.get("update"))
        time.sleep(0.2); snapshot(h3, os.path.join(out, "rs_app_update.png"))
        r = W.RECT(); u32.GetClientRect(h3, ctypes.byref(r))
        click(h3, r.right - int(24 * s), int(NAV_Y * s))               # ☰ ▸ Tools ▸ Update to …
        wait_probe(lambda p: p["menu"] != "")
        for _ in range(5):
            key(h3, 0x28)
        key(h3, 0x27)
        p = wait_probe(lambda p: " > " in p["menu"])
        check("...and Tools ▸ Update to it", p.get("menu", "").endswith(",about,update"), p.get("menu"))
        for _ in range(11):
            key(h3, 0x28)
        key(h3, 0x0D)
        check("...which closes this Burrow", k32.WaitForSingleObject(pi3.hProcess, 20000) == 0)
        check("...puts the new Burrow.exe in its place", open(app_exe, "rb").read().endswith(b"BURROW-UPDATE-TEST"))
        if os.path.exists(PROBE):
            os.remove(PROBE)
        p = wait_probe(lambda p: p["folder"] == sandbox, 10)
        check("...and starts it, with the tabs", p.get("folder") == sandbox, p.get("folder"))
        t0 = time.time()
        while os.path.exists(app_exe + ".old") and time.time() - t0 < 5:
            time.sleep(0.1)
        check("...which removes the old one", not os.path.exists(app_exe + ".old"))
        def close_all(desk):                                         # the new Burrow isn't one we started
            hs = []
            u32.EnumDesktopWindows(desk, ENUMPROC(lambda h, _: hs.append(h) or True), 0)
            for h in hs:
                pid = W.DWORD(); u32.GetWindowThreadProcessId(h, ctypes.byref(pid))
                k32.OpenProcess.restype = W.HANDLE
                hp = k32.OpenProcess(0x0001 | 0x00100000 | 0x1000, False, pid.value)   # TERMINATE | SYNCHRONIZE | QUERY_LIMITED_INFORMATION
                name = ctypes.create_unicode_buffer(600); n = W.DWORD(600)
                if hp and k32.QueryFullProcessImageNameW(hp, 0, name, ctypes.byref(n)) and os.path.normcase(name.value) == os.path.normcase(app_exe):
                    k32.TerminateProcess(hp, 0); k32.WaitForSingleObject(hp, 5000)
                if hp:
                    k32.CloseHandle(hp)
        close_all(desk)

        # the hand-off, a dry run: a Python Burrow installed as install.ps1 does (a folder of our
        # own, and Settings ▸ Apps' entry in a registry file of our own), updated by the Python
        # app's own updater code to a Rust zip; then the Rust Burrow starts there
        import winreg, types
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        from burrow import updater
        ho = os.path.join(out, "rs_handoff"); shutil.rmtree(ho, ignore_errors=True)
        inst = os.path.join(ho, "Programs", "Burrow"); internal = os.path.join(inst, "_internal")
        os.makedirs(os.path.join(internal, "PySide6")); os.makedirs(os.path.join(ho, "appdata", "Burrow")); os.makedirs(os.path.join(ho, "zip", "Burrow"))
        for f in ("Burrow.exe", "uninstall.ps1", os.path.join("_internal", "base_library.zip"), os.path.join("_internal", "python314.dll"),
                  os.path.join("_internal", "PySide6", "QtCore.pyd")):
            open(os.path.join(inst, f), "wb").write(b"python burrow " * 1000)
        json.dump({"session_tabs": [sandbox], "check_updates": False, "preview_pane": False, "theme": "dark", "single_instance": False},
                  open(os.path.join(ho, "appdata", "Burrow", "settings.json"), "w"))
        apps = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Burrow"
        hive = os.path.join(ho, "hive.dat")
        adv = ctypes.WinDLL("advapi32")
        def hive_open():
            h = W.HKEY(); r = adv.RegLoadAppKeyW(hive, ctypes.byref(h), 0xF003F, 0, 0)   # KEY_ALL_ACCESS
            return h if r == 0 else None
        h = hive_open()
        with winreg.CreateKey(h.value, apps) as k:
            for name, v in (("DisplayName", "Burrow"), ("DisplayVersion", "0.13.29"), ("InstallLocation", inst),
                            ("UninstallString", f'powershell.exe -File "{inst}\\uninstall.ps1"')):
                winreg.SetValueEx(k, name, 0, winreg.REG_SZ, v)
            winreg.SetValueEx(k, "EstimatedSize", 0, winreg.REG_DWORD, 100000)
        adv.RegCloseKey(h)
        shutil.copy(EXE, os.path.join(ho, "zip", "Burrow", "Burrow.exe"))
        hzip = os.path.join(ho, "Burrow-1.0.0-windows-x64.zip")
        with zipfile.ZipFile(hzip, "w", zipfile.ZIP_DEFLATED) as z:
            z.write(os.path.join(ho, "zip", "Burrow", "Burrow.exe"), "Burrow/Burrow.exe")
        # the Python updater: unpacks (prepare) and writes its swap script (launch_installer),
        # which is run here without its wait for the old Burrow and its start of the new one
        dl = os.path.join(ho, "dl"); os.makedirs(dl); shutil.copy(hzip, dl)
        src = updater.prepare(os.path.join(dl, os.path.basename(hzip)))
        real_dir, real_sub = updater.install_dir, updater.subprocess
        updater.install_dir = lambda: inst
        updater.subprocess = types.SimpleNamespace(Popen=lambda *a, **k: None)
        try:
            updater.launch_installer(src)
        finally:
            updater.install_dir, updater.subprocess = real_dir, real_sub
        lines = open(os.path.join(dl, "update.cmd"), encoding="utf-8").read().splitlines()
        swap = [l for l in lines if not l.startswith((":wait", "tasklist", "start "))]
        open(os.path.join(dl, "swap.cmd"), "w", encoding="utf-8").write("\r\n".join(swap) + "\r\n")
        import subprocess
        subprocess.run(["cmd.exe", "/c", os.path.join(dl, "swap.cmd")], creationflags=0x08000000, cwd=dl, timeout=60)
        check("hand-off: the Python updater puts the Rust Burrow.exe in place", open(os.path.join(inst, "Burrow.exe"), "rb").read() == open(EXE, "rb").read())
        env5 = dict(env); env5["APPDATA"] = os.path.join(ho, "appdata"); env5["BURROW_TEST_HIVE"] = hive
        block5 = "".join(f"{k}={v}\0" for k, v in env5.items()) + "\0"
        if os.path.exists(PROBE):
            os.remove(PROBE)
        hexe = os.path.join(inst, "Burrow.exe")
        pi5 = PROCESS_INFORMATION()
        k32.CreateProcessW(hexe, f'"{hexe}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block5), inst, ctypes.byref(si), ctypes.byref(pi5))
        started.append(pi5)
        p = wait_probe(lambda p: p["folder"] == sandbox and p.get("handoff") == "3", 15)
        check("...which opens your tabs (settings carried over)", p.get("folder") == sandbox, p.get("folder"))
        check("...removes the Python app's files", not os.path.exists(internal) and p.get("handoff") == "3", p.get("handoff"))
        check("...and keeps the uninstaller", os.path.exists(os.path.join(inst, "uninstall.ps1")))
        for _ in range(4):                                             # WM_CLOSE (again if it came too early)
            h5 = window(desk, pi5.dwProcessId)
            if h5:
                u32.PostMessageW(h5, 0x0010, 0, 0)
            if k32.WaitForSingleObject(pi5.hProcess, 3000) == 0:
                break
        check("...and closes as usual", k32.WaitForSingleObject(pi5.hProcess, 0) == 0, f"window {h5}")
        h = hive_open()
        with winreg.OpenKey(h.value, apps) as k:
            ver = winreg.QueryValueEx(k, "DisplayVersion")[0]; size = winreg.QueryValueEx(k, "EstimatedSize")[0]
        adv.RegCloseKey(h)
        check("...and Settings > Apps shows the new version and size", ver.startswith("nightly ") and size < 50000, f"{ver} {size} KB")

        # the crash log: a crash on purpose is written to %APPDATA%\Burrow\crash.log
        ca = os.path.join(ho, "crash_appdata"); os.makedirs(os.path.join(ca, "Burrow"))
        json.dump({"session_tabs": [sandbox], "check_updates": False, "single_instance": False}, open(os.path.join(ca, "Burrow", "settings.json"), "w"))
        env6 = dict(env); env6["APPDATA"] = ca; env6["BURROW_CRASH_TEST"] = "1"
        block6 = "".join(f"{k}={v}\0" for k, v in env6.items()) + "\0"
        pi6 = PROCESS_INFORMATION()
        k32.CreateProcessW(EXE, f'"{EXE}"', None, None, False, 0x400, ctypes.create_unicode_buffer(block6), os.path.dirname(EXE), ctypes.byref(si), ctypes.byref(pi6))
        started.append(pi6)
        log = os.path.join(ca, "Burrow", "crash.log")
        t0 = time.time()
        while not os.path.exists(log) and time.time() - t0 < 10:
            time.sleep(0.1)
        text = open(log, encoding="utf-8").read() if os.path.exists(log) else ""
        check("a crash is written to crash.log", "a crash on purpose" in text and "Burrow nightly" in text and "crash.rs:" in text, text[:200])
        h6 = window(desk, pi6.dwProcessId)
        if h6:
            u32.PostMessageW(h6, 0x0010, 0, 0)
        k32.WaitForSingleObject(pi6.hProcess, 5000)

        # one window: a second start hands its folder to the open Burrow (a tab there) and ends
        one = os.path.join(out, "rs_one_appdata"); shutil.rmtree(one, ignore_errors=True); os.makedirs(os.path.join(one, "Burrow"))
        json.dump({"session_tabs": [sandbox], "check_updates": False, "preview_pane": False}, open(os.path.join(one, "Burrow", "settings.json"), "w"))
        env4 = dict(env); env4["APPDATA"] = one
        block4 = ctypes.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in env4.items()) + "\0")
        if os.path.exists(PROBE):
            os.remove(PROBE)
        def start(args):
            q = PROCESS_INFORMATION()
            k32.CreateProcessW(EXE, f'"{EXE}" {args}', None, None, False, 0x400, block4, os.path.dirname(EXE), ctypes.byref(si), ctypes.byref(q))
            started.append(q)
            return q
        pa = start("")
        p = wait_probe(lambda p: p["folder"] == sandbox, 8)
        check("one window: the first start opens", p.get("folder") == sandbox, p.get("folder"))
        t0 = time.perf_counter()
        pb = start(f'"{beta}"')
        ended = k32.WaitForSingleObject(pb.hProcess, 5000) == 0
        code = W.DWORD(); k32.GetExitCodeProcess(pb.hProcess, ctypes.byref(code))
        check("...a second start ends at once", ended and code.value == 0, f"{(time.perf_counter() - t0) * 1000:.0f} ms, exit {code.value:#x}")
        p = wait_probe(lambda p: p["folder"] == beta, 5)
        check("...its folder opens as a tab in the first", p.get("tabs") == f"{sandbox}|{beta}" and p.get("folder") == beta, p.get("tabs"))
        pc = start("")
        ended = k32.WaitForSingleObject(pc.hProcess, 5000) == 0
        p = wait_probe(lambda p: p["tabs"] == f"{sandbox}|{beta}", 2)
        check("...a start with no folder just brings it forward", ended and p.get("tabs") == f"{sandbox}|{beta}", p.get("tabs"))
        k32.TerminateProcess(pa.hProcess, 0); k32.WaitForSingleObject(pa.hProcess, 5000)

        # split panes, another window, ready in the background, media in the preview pane: a
        # Burrow with settings of its own
        pa_dir = os.path.join(out, "rs_panes_appdata"); shutil.rmtree(pa_dir, ignore_errors=True); os.makedirs(os.path.join(pa_dir, "Burrow"))
        pa_settings = os.path.join(pa_dir, "Burrow", "settings.json")
        json.dump({"session_tabs": [sandbox, alpha], "session_current": 0, "check_updates": False, "preview_pane": False, "new_tab_path": beta},
                  open(pa_settings, "w"))
        env7 = dict(env); env7["APPDATA"] = pa_dir                      # (the tests' own registry file, as above)
        block7 = ctypes.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in env7.items()) + "\0")
        def start7(args=""):
            q = PROCESS_INFORMATION()
            k32.CreateProcessW(EXE, f'"{EXE}" {args}', None, None, False, 0x400, block7, os.path.dirname(EXE), ctypes.byref(si), ctypes.byref(q))
            started.append(q)
            return q
        def win_of(q, secs=8.0):
            t0 = time.time()
            while time.time() - t0 < secs:
                h = window(desk, q.dwProcessId)
                if h:
                    return h
                time.sleep(0.05)
            return None
        def palette_run(h, words, want):
            for _ in range(3):                                         # (a key lost under load: again)
                ctrl_shift_key(h, ord("P"))
                wait_probe(lambda p: p["palette"] == "1")
                type_text(h, words)
                p = wait_probe(lambda p: p["palette_items"].split("|")[0] == want)
                if p.get("palette_items", "").split("|")[0] == want:
                    key(h, 0x0D)
                    wait_probe(lambda p: p["palette"] == "0")
                    return True
                key(h, 0x1B); wait_probe(lambda p: p["palette"] == "0")
            return False
        def saved7():
            time.sleep(1.2)                                            # (written 0.8 s after a change)
            return json.load(open(pa_settings, encoding="utf-8"))
        if os.path.exists(PROBE):
            os.remove(PROBE)
        p7 = start7()
        h7 = win_of(p7)
        p = wait_probe(lambda p: p["folder"] == sandbox, 8)
        check("panes: a Burrow of their own opens", h7 is not None and p.get("tabs") == f"{sandbox}|{alpha}", p.get("tabs"))
        if h7:
            bs = u32.VkKeyScanW("\\")                                 # the key that types \ on this keyboard
            if bs & 0xFF00:                                            # (Shift or AltGr needed: the palette instead)
                palette_run(h7, "split side by side", "split_h")
            else:
                ctrl_key(h7, bs & 0xFF)                                # Ctrl+\
            p = wait_probe(lambda p: p.get("split") == "h" and p["folder"] == sandbox and "beta" in p.get("other_names", "").split("|"), 5)
            check("Ctrl+\\ splits: the folder again, in a live pane on the right", p.get("split") == "h" and p.get("pane") == "1" and p.get("tabs") == sandbox
                  and p.get("other_tabs") == f"{sandbox}|{alpha}", f"{p.get('split')} pane {p.get('pane')} tabs {p.get('tabs')} other {p.get('other_tabs')}")
            check("...the other pane lists its folder", p.get("other_folder") == sandbox and p.get("other_names", "").split("|")[:2] == ["alpha", "beta"], p.get("other_names"))
            go(h7, beta)
            p = wait_probe(lambda p: p["folder"] == beta)
            key(h7, 0x75)                                              # F6
            p = wait_probe(lambda p: p.get("pane") == "0" and p["folder"] == sandbox)
            check("F6: the other pane comes alive, with its tabs", p.get("pane") == "0" and p.get("tabs") == f"{sandbox}|{alpha}" and p.get("other_tabs") == beta
                  and p.get("other_folder") == beta, f"pane {p.get('pane')} tabs {p.get('tabs')} other {p.get('other_tabs')} {p.get('other_folder')}")
            open(os.path.join(beta, "in beta.txt"), "w").write("b")
            p = wait_probe(lambda p: "in beta.txt" in p.get("other_names", "").split("|"))
            check("...and the other pane follows changes in its folder", "in beta.txt" in p.get("other_names", "").split("|"), p.get("other_names"))
            os.remove(os.path.join(beta, "in beta.txt"))
            sv = saved7()
            check("...the panes are kept as the Python app keeps them", sv.get("pane_layout") == {"o": "h", "c": [{"tabs": [sandbox, alpha], "cur": 0}, {"tabs": [beta], "cur": 0}]}
                  and sv.get("session_tabs") == [sandbox, alpha] and sv.get("split") == "h", f"{sv.get('pane_layout')} {sv.get('session_tabs')}")
            palette_run(h7, "split stacked", "split_v")
            p = wait_probe(lambda p: p.get("split") == "v")
            check("Split stacked (palette) stacks them", p.get("split") == "v" and p.get("pane") == "0", p.get("split"))
            time.sleep(0.3); snapshot(h7, os.path.join(out, "rs_app_split.png"))
            check("Move tab to next pane (palette): it goes there, and that pane comes alive", palette_run(h7, "move tab next pane", "move_tab")
                  and wait_probe(lambda p: p.get("pane") == "1" and p["tabs"] == f"{beta}|{sandbox}").get("other_tabs") == alpha, f"{probe().get('tabs')} / {probe().get('other_tabs')}")
            u32.PostMessageW(h7, 0x0010, 0, 0)                         # WM_CLOSE, split
            check("...closing with the panes open", k32.WaitForSingleObject(p7.hProcess, 5000) == 0)
            sv = json.load(open(pa_settings, encoding="utf-8"))
            check("...keeps them", sv.get("pane_layout") == {"o": "v", "c": [{"tabs": [alpha], "cur": 0}, {"tabs": [beta, sandbox], "cur": 1}]}, str(sv.get("pane_layout")))
        if os.path.exists(PROBE):
            os.remove(PROBE)
        p7 = start7()
        h7 = win_of(p7)
        p = wait_probe(lambda p: p["folder"] == alpha and p.get("other_folder") == sandbox and p.get("other_names", "") != "", 8)
        check("the next start restores the panes (the first one live)", p.get("split") == "v" and p.get("tabs") == alpha and p.get("other_tabs") == f"{beta}|{sandbox}"
              and p.get("other_active") == "1", f"{p.get('split')} {p.get('tabs')} / {p.get('other_tabs')} {p.get('other_active')} {p.get('other_folder')}")
        if h7:
            check("Single pane (palette): the tabs come together, in their order on screen", palette_run(h7, "single pane", "unsplit")
                  and wait_probe(lambda p: p.get("split") == "" and p["tabs"] == f"{alpha}|{beta}|{sandbox}").get("active") == "0", f"{probe().get('tabs')} {probe().get('active')}")
            sv = saved7()
            check("...and one pane is kept", sv.get("pane_layout") is None and sv.get("session_tabs") == [alpha, beta, sandbox], f"{sv.get('pane_layout')} {sv.get('session_tabs')}")

            # another window (Ctrl+N): a Burrow of its own, on the new-tab folder, that leaves the
            # session to this one
            extra_probe = PROBE + ".extra"
            if os.path.exists(extra_probe):
                os.remove(extra_probe)
            ctrl_key(h7, ord("N"))
            t0 = time.time(); px = {}
            while time.time() - t0 < 8:
                try:
                    d = dict(l.split("=", 1) for l in open(extra_probe, encoding="utf-8").read().splitlines() if "=" in l)
                    if d.get("end") == "1" and d.get("folder") == beta:
                        px = d; break
                except OSError:
                    pass
                time.sleep(0.1)
            check("Ctrl+N opens another window, on the folder new tabs open", px.get("folder") == beta and px.get("tabs") == beta, str(px.get("tabs")))
            hx = None
            hs = []
            u32.EnumDesktopWindows(desk, ENUMPROC(lambda h, _: hs.append(h) or True), 0)
            for h in hs:
                pid = W.DWORD(); u32.GetWindowThreadProcessId(h, ctypes.byref(pid))
                if pid.value != p7.dwProcessId and u32.IsWindowVisible(h) and title(h) == "beta — Burrow":
                    hx, xpid = h, pid.value
            check("...a window of its own", hx is not None)
            if hx:
                k32.OpenProcess.restype = W.HANDLE
                hp = k32.OpenProcess(0x0001 | 0x00100000, False, xpid)
                u32.PostMessageW(hx, 0x0010, 0, 0)
                check("...which closes on its own", hp and k32.WaitForSingleObject(hp, 5000) == 0)
                if hp:
                    k32.TerminateProcess(hp, 0); k32.CloseHandle(hp)
                sv = json.load(open(pa_settings, encoding="utf-8"))
                check("...leaving this window's session alone", sv.get("session_tabs") == [alpha, beta, sandbox], str(sv.get("session_tabs")))

            # video or music in the preview pane: Play starts Burrow's player (Media Foundation) there
            import wave
            song = os.path.join(beta, "tone.wav")
            with wave.open(song, "wb") as w:
                w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000); w.writeframes(b"\0\1" * 8000)
            ctrl_key(h7, 0x09); wait_probe(lambda p: p["active"] == "1")
            key(h7, 0x50, alt=True)                                    # Alt+P: the preview pane
            p = wait_probe(lambda p: p["folder"] == beta and "tone.wav" in p["names"].split("|"))
            select(h7, "tone.wav")
            p = wait_probe(lambda p: p["preview"] == "tone.wav", 4)
            check("music shows a Play button in the preview pane", p.get("preview_playable") == "1", p.get("preview_playable"))
            palette_run(h7, "play video music", "preview_play")
            p = wait_probe(lambda p: p["preview_playing"] == "2", 20)            # playing (slow right after a build)
            check("...Play starts Burrow's player there", p.get("preview_playing") == "2", p.get("preview_playing"))
            p = wait_probe(lambda p: p.get("preview_time", "").endswith("/ 0:01"), 6)
            check("...which shows where it is and how long it is", p.get("preview_time", "").endswith("/ 0:01"), p.get("preview_time"))
            snapshot(h7, os.path.join(out, "rs_app_player.png"))
            key(h7, 0x24)                                              # Home: another item stops it
            p = wait_probe(lambda p: p["preview_playing"] == "0")
            check("...another item stops it", p.get("preview_playing") == "0", p.get("preview_playing"))
            key(h7, 0x50, alt=True)
            ctrl_key(h7, 0x09); wait_probe(lambda p: p["active"] == "0")
            u32.PostMessageW(h7, 0x0010, 0, 0)
            check("...and closing ends it (not ready in the background)", k32.WaitForSingleObject(p7.hProcess, 5000) == 0)
            os.remove(song)

        # ready in the background: a tray icon, closing hides, Burrow starts with Windows (here
        # in the tests' registry file) and later starts bring the window back
        sv = json.load(open(pa_settings, encoding="utf-8")); sv["run_in_background"] = True
        json.dump(sv, open(pa_settings, "w"))
        if os.path.exists(PROBE):
            os.remove(PROBE)
        p8 = start7("--background")
        p = wait_probe(lambda p: p["folder"] != "" and p.get("tray") == "1", 8)
        check("started with --background: no window, a tray icon", p.get("tray") == "1" and p.get("window_shown") == "0" and window(desk, p8.dwProcessId) is None,
              f"tray {p.get('tray')} shown {p.get('window_shown')}")
        p = wait_probe(lambda p: "--background" in p.get("run_at_start", ""), 5)
        check("...and Burrow starts with Windows", p.get("run_at_start", "").endswith('Burrow.exe" --background'), p.get("run_at_start"))
        q = start7(f'"{beta}"')
        k32.WaitForSingleObject(q.hProcess, 5000)
        p = wait_probe(lambda p: p.get("window_shown") == "1" and p["folder"] == beta, 5)
        h8 = win_of(p8, 3)
        check("...a later start's folder shows it, as a tab", h8 is not None and p.get("folder") == beta, f"{p.get('tabs')} shown {p.get('window_shown')}")
        if h8:
            u32.PostMessageW(h8, 0x0010, 0, 0)
            p = wait_probe(lambda p: p.get("window_shown") == "0", 4)
            time.sleep(0.5)
            check("...closing the window hides it; Burrow keeps running", p.get("window_shown") == "0" and k32.WaitForSingleObject(p8.hProcess, 0) != 0, p.get("window_shown"))
            sv = json.load(open(pa_settings, encoding="utf-8"))
            check("...its tabs saved as it hides", beta in sv.get("session_tabs", []), str(sv.get("session_tabs")))
            q = start7()
            k32.WaitForSingleObject(q.hProcess, 5000)
            p = wait_probe(lambda p: p.get("window_shown") == "1", 5)
            h8 = win_of(p8, 3)
            check("...a start with no folder brings it back", h8 is not None and p.get("window_shown") == "1", p.get("window_shown"))
            if h8:
                ctrl_key(h8, ord("Q"))                                 # Exit: ends it, tray or not
                check("...and Exit (Ctrl+Q) ends it", k32.WaitForSingleObject(p8.hProcess, 5000) == 0)
finally:
    for q in started:
        k32.TerminateProcess(q.hProcess, 0); k32.WaitForSingleObject(q.hProcess, 5000)
        k32.CloseHandle(q.hProcess); k32.CloseHandle(q.hThread)
    u32.CloseDesktop(desk)
print("ALL OK" if ok else "SOME FAILED")
