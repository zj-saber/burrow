"""Why couldn't Windows delete this? Burrow asks so it can say what to do, instead of offering
administrator rights that wouldn't help.

why(path) answers one of:
  ("network", None)        on a network share: the server decides; administrator rights here
                           can't change that (and an administrator copy can't see mapped drives)
  ("in_use", [programs])   something inside is open in another program (named when Windows'
                           Restart Manager knows which)
  ("protected", owner)     owned by TrustedInstaller or SYSTEM: Windows protects it
  ("permission", owner)    your account isn't allowed to; administrator rights may help
  ("unknown", None)        none of the above showed up
It only reads: nothing is opened for writing, nothing is changed. A folder is looked into
breadth-first, at most LIMIT items, so a huge tree can't keep it busy."""
from __future__ import annotations

import ctypes
import os
from collections import deque
from ctypes import wintypes

LIMIT = 3000
_DELETE = 0x00010000
_SHARE_ALL = 0x7
_OPEN_EXISTING = 3
_BACKUP_SEMANTICS = 0x02000000
_INVALID = ctypes.c_void_p(-1).value

_k32 = ctypes.WinDLL("kernel32", use_last_error=True)
_k32.CreateFileW.restype = wintypes.HANDLE
_k32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                             wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
_k32.CloseHandle.argtypes = [wintypes.HANDLE]


def _probe(path: str) -> int:
    """0 if this item could be deleted right now, else Windows' error (5 denied, 32 in use)."""
    h = _k32.CreateFileW(path, _DELETE, _SHARE_ALL, None, _OPEN_EXISTING, _BACKUP_SEMANTICS, None)
    if h in (None, _INVALID):
        return ctypes.get_last_error()
    _k32.CloseHandle(h)
    return 0


def owner(path: str) -> str | None:
    """The account that owns it, as Windows names it (e.g. "NT SERVICE\\TrustedInstaller")."""
    adv = ctypes.WinDLL("advapi32", use_last_error=True)
    sid, sd = ctypes.c_void_p(), ctypes.c_void_p()
    # SE_FILE_OBJECT = 1, OWNER_SECURITY_INFORMATION = 1
    if adv.GetNamedSecurityInfoW(ctypes.c_wchar_p(path), 1, 1, ctypes.byref(sid), None, None, None,
                                 ctypes.byref(sd)) != 0:
        return None
    try:
        name, dom = ctypes.create_unicode_buffer(256), ctypes.create_unicode_buffer(256)
        n1, n2, use = wintypes.DWORD(256), wintypes.DWORD(256), wintypes.DWORD()
        if not adv.LookupAccountSidW(None, sid, name, ctypes.byref(n1), dom, ctypes.byref(n2), ctypes.byref(use)):
            return None
        return f"{dom.value}\\{name.value}" if dom.value else name.value
    finally:
        ctypes.windll.kernel32.LocalFree(sd)


class _RM_UNIQUE_PROCESS(ctypes.Structure):
    _fields_ = [("dwProcessId", wintypes.DWORD), ("ProcessStartTime", wintypes.FILETIME)]


class _RM_PROCESS_INFO(ctypes.Structure):
    _fields_ = [("Process", _RM_UNIQUE_PROCESS), ("strAppName", ctypes.c_wchar * 256),
                ("strServiceShortName", ctypes.c_wchar * 64), ("ApplicationType", ctypes.c_int),
                ("AppStatus", wintypes.ULONG), ("TSSessionId", wintypes.DWORD), ("bRestartable", wintypes.BOOL)]


def programs_using(files: list[str]) -> list[str]:
    """The programs Windows' Restart Manager says have these files open (names, no duplicates)."""
    if not files:
        return []
    rm = ctypes.WinDLL("rstrtmgr")
    session = wintypes.DWORD()
    key = ctypes.create_unicode_buffer(64)
    if rm.RmStartSession(ctypes.byref(session), 0, key) != 0:
        return []
    try:
        arr = (ctypes.c_wchar_p * len(files))(*files)
        if rm.RmRegisterResources(session, len(files), arr, 0, None, 0, None) != 0:
            return []
        needed, count, reasons = wintypes.UINT(), wintypes.UINT(0), wintypes.DWORD()
        rm.RmGetList(session, ctypes.byref(needed), ctypes.byref(count), None, ctypes.byref(reasons))
        if not needed.value:
            return []
        infos = (_RM_PROCESS_INFO * needed.value)()
        count = wintypes.UINT(needed.value)
        if rm.RmGetList(session, ctypes.byref(needed), ctypes.byref(count), infos, ctypes.byref(reasons)) != 0:
            return []
        names = []
        for i in range(count.value):
            n = infos[i].strAppName or f"process {infos[i].Process.dwProcessId}"
            if n not in names:
                names.append(n)
        return names
    finally:
        rm.RmEndSession(session)


def _system_owner(o: str | None) -> bool:
    return bool(o) and o.split("\\")[-1].lower() in ("trustedinstaller", "system")


def why(path: str) -> tuple[str, object]:
    from . import places
    if places.is_remote(path):
        return "network", None
    denied, in_use = [], []
    todo = deque([path])
    seen = 0
    while todo and seen < LIMIT:
        p = todo.popleft()
        seen += 1
        err = _probe(p)
        if err == 32:
            in_use.append(p)
        elif err == 5:
            denied.append(p)
        if os.path.isdir(p) and not os.path.islink(p):
            try:
                with os.scandir(p) as it:
                    for de in it:
                        todo.append(de.path)
            except OSError:
                denied.append(p)
    if in_use:
        files = [p for p in in_use if os.path.isfile(p)][:50]
        return "in_use", programs_using(files)
    if denied:
        o = owner(denied[0])
        return ("protected" if _system_owner(o) else "permission"), o
    return "unknown", None


def explain(path: str, reason: str, detail) -> str:
    """One line for a message box."""
    name = os.path.basename(path.rstrip("\\")) or path
    if reason == "network":
        return f"“{name}”: on a network share, and the share doesn't let your account delete it."
    if reason == "in_use":
        who = ", ".join(detail) if detail else "another program"
        return f"“{name}”: in use by {who}."
    if reason == "protected":
        return f"“{name}”: protected by Windows (owned by {detail})."
    if reason == "permission":
        return f"“{name}”: your account isn't allowed to delete it" + (f" (owned by {detail})." if detail else ".")
    return f"“{name}”: Windows didn't say why."
