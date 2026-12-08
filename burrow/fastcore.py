"""The Rust core (core/, built to burrow/native/burrow_core.dll), loaded through ctypes.

Everything here is optional: if the DLL is missing, has another ABI number, fails its
self-check or ever raises, `lib()` returns None and Burrow keeps using its Python code.
Callers do:

    core = fastcore.lib()
    if core is not None:
        ...fast path...
    ...Python path...

Set BURROW_NO_CORE=1 to force the Python code (the tests do this to cover both).
"""
from __future__ import annotations

import ctypes
import os
import struct
import threading
import time

ABI = 5                                  # must match core/src/lib.rs
DLL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "native", "burrow_core.dll")

_lock = threading.Lock()
_lib = None
_tried = False
reason = ""                              # why the core isn't in use, for the About box / tests

_u8p = ctypes.POINTER(ctypes.c_uint8)


class Core:
    """A loaded, checked burrow_core.dll."""

    def __init__(self, dll: ctypes.CDLL):
        self._dll = dll
        dll.burrow_core_abi.restype = ctypes.c_uint32
        dll.burrow_core_abi.argtypes = []
        dll.burrow_core_version.restype = ctypes.c_int32
        dll.burrow_core_version.argtypes = [ctypes.POINTER(_u8p), ctypes.POINTER(ctypes.c_size_t)]
        dll.burrow_core_echo.restype = ctypes.c_int32
        dll.burrow_core_echo.argtypes = [ctypes.c_char_p, ctypes.c_size_t,
                                         ctypes.POINTER(_u8p), ctypes.POINTER(ctypes.c_size_t)]
        dll.burrow_core_selftest_panic.restype = ctypes.c_int32
        dll.burrow_core_selftest_panic.argtypes = []
        dll.burrow_core_list_dir.restype = ctypes.c_int32
        dll.burrow_core_list_dir.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint8,
                                             ctypes.POINTER(_u8p), ctypes.POINTER(ctypes.c_size_t),
                                             ctypes.POINTER(ctypes.c_uint32)]
        dll.burrow_core_search_start.restype = ctypes.c_uint64
        dll.burrow_core_search_start.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p,
                                                 ctypes.c_size_t, ctypes.c_uint8, ctypes.c_uint32,
                                                 ctypes.c_uint32]
        dll.burrow_core_search_take.restype = ctypes.c_int32
        dll.burrow_core_search_take.argtypes = [ctypes.c_uint64, ctypes.POINTER(_u8p),
                                                ctypes.POINTER(ctypes.c_size_t), ctypes.POINTER(ctypes.c_uint8)]
        dll.burrow_core_search_cancel.restype = None
        dll.burrow_core_search_cancel.argtypes = [ctypes.c_uint64]
        dll.burrow_core_size_start.restype = ctypes.c_uint64
        dll.burrow_core_size_start.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32]
        u64p = ctypes.POINTER(ctypes.c_uint64)
        dll.burrow_core_size_poll.restype = ctypes.c_int32
        dll.burrow_core_size_poll.argtypes = [ctypes.c_uint64, u64p, u64p, u64p, ctypes.POINTER(ctypes.c_uint8)]
        dll.burrow_core_size_cancel.restype = None
        dll.burrow_core_size_cancel.argtypes = [ctypes.c_uint64]
        dll.burrow_core_jpeg_thumb.restype = ctypes.c_int32
        dll.burrow_core_jpeg_thumb.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32,
                                               ctypes.POINTER(_u8p), ctypes.POINTER(ctypes.c_size_t),
                                               ctypes.POINTER(ctypes.c_uint32), ctypes.POINTER(ctypes.c_uint32)]
        dll.burrow_core_free.restype = None
        dll.burrow_core_free.argtypes = [_u8p, ctypes.c_size_t]

    def _take(self, call) -> bytes:
        """Run call(out, out_len); copy the buffer it hands back and free it."""
        out = _u8p(); n = ctypes.c_size_t(0)
        rc = call(ctypes.byref(out), ctypes.byref(n))
        if rc != 0:
            raise OSError(f"burrow_core error {rc}")
        try:
            return ctypes.string_at(out, n.value) if n.value else b""
        finally:
            if out:
                self._dll.burrow_core_free(out, n.value)

    def abi(self) -> int:
        return int(self._dll.burrow_core_abi())

    def version(self) -> str:
        return self._take(self._dll.burrow_core_version).decode("utf-8")

    def echo(self, text: str) -> str:
        b = text.encode("utf-8")
        return self._take(lambda o, n: self._dll.burrow_core_echo(b, len(b), o, n)).decode("utf-8")

    def list_dir(self, path: str, show_hidden: bool):
        """A folder's entries in natural name order, as (names, exts, records, keys): records
        are (attrs, size, mtime, ctime, atime, key offset, key length) tuples and keys the
        bytes they point into. Raises OSError like os.scandir; returns None when Python
        should read the folder instead (a name Windows allows but UTF-8 can't hold)."""
        b = path.encode("utf-8", "surrogatepass")
        err = ctypes.c_uint32(0)
        out = _u8p(); n = ctypes.c_size_t(0)
        rc = self._dll.burrow_core_list_dir(b, len(b), 1 if show_hidden else 0,
                                            ctypes.byref(out), ctypes.byref(n), ctypes.byref(err))
        if rc == 2:
            raise OSError(0, ctypes.FormatError(err.value).strip().rstrip("."), path, err.value)
        if rc != 0:
            return None
        try:
            buf = ctypes.string_at(out, n.value)
        finally:
            self._dll.burrow_core_free(out, n.value)
        count, names_at, exts_at, keys_at = struct.unpack_from("<IIII", buf)
        if not count:
            return [], [], [], b""
        names = buf[names_at:exts_at].decode("utf-8").split("\0")
        exts = buf[exts_at:keys_at].decode("utf-8").split("\0")
        recs = list(struct.iter_unpack("<IQdddII", buf[16:names_at]))
        return names, exts, recs, buf[keys_at:]

    def search_start(self, root: str, text: str, show_hidden: bool, limit: int = 2000,
                     threads: int = 4) -> int:
        """Search root and its subfolders for names matching text (every word; * and ?
        wildcards) on a few threads. Returns an id for search_take / search_cancel, 0 if
        it couldn't start."""
        r = root.encode("utf-8", "surrogatepass"); q = text.encode("utf-8", "surrogatepass")
        return int(self._dll.burrow_core_search_start(r, len(r), q, len(q), 1 if show_hidden else 0,
                                                      limit, threads))

    def search_take(self, sid: int):
        """(hits since the last call, finished): hits are (path, attrs, size, mtime, ctime,
        atime). Once finished, the id is forgotten."""
        out = _u8p(); n = ctypes.c_size_t(0); done = ctypes.c_uint8(0)
        if self._dll.burrow_core_search_take(sid, ctypes.byref(out), ctypes.byref(n), ctypes.byref(done)) != 0:
            return [], True
        try:
            buf = ctypes.string_at(out, n.value)
        finally:
            self._dll.burrow_core_free(out, n.value)
        count, paths_at = struct.unpack_from("<II", buf)
        if not count:
            return [], bool(done.value)
        paths = buf[paths_at:].decode("utf-8").split("\0")
        return ([(p, *r) for p, r in zip(paths, struct.iter_unpack("<IQddd", buf[8:paths_at]))],
                bool(done.value))

    def search_cancel(self, sid: int):
        self._dll.burrow_core_search_cancel(sid)

    def size_start(self, root: str, threads: int = 4) -> int:
        """Start adding up a folder (bytes, files, folders at any depth; links not followed)
        in the background. Returns an id for size_poll / size_cancel, 0 if it couldn't."""
        r = root.encode("utf-8", "surrogatepass")
        return int(self._dll.burrow_core_size_start(r, len(r), threads))

    def size_poll(self, sid: int):
        """(bytes, files, folders, finished) so far. Once finished, the id is forgotten."""
        b, f, d = ctypes.c_uint64(), ctypes.c_uint64(), ctypes.c_uint64(); done = ctypes.c_uint8()
        if self._dll.burrow_core_size_poll(sid, ctypes.byref(b), ctypes.byref(f), ctypes.byref(d),
                                           ctypes.byref(done)) != 0:
            return 0, 0, 0, True
        return b.value, f.value, d.value, bool(done.value)

    def size_cancel(self, sid: int):
        self._dll.burrow_core_size_cancel(sid)

    def dir_size(self, root: str, threads: int = 4) -> int:
        """Bytes in a folder at any depth, waiting for the answer (for worker threads)."""
        sid = self.size_start(root, threads)
        while True:
            b, _f, _d, done = self.size_poll(sid)
            if done:
                return b
            time.sleep(0.005)

    def jpeg_thumb(self, path: str, min_side: int):
        """(B,G,R,255 pixels, width, height) of a JPEG decoded at reduced size, at least
        min_side px on its longer side and upright; None when Windows should make it instead
        (CMYK, a colour profile other than sRGB, damaged, unreadable)."""
        p = path.encode("utf-8", "surrogatepass")
        out = _u8p(); n = ctypes.c_size_t(0); w = ctypes.c_uint32(); h = ctypes.c_uint32()
        if self._dll.burrow_core_jpeg_thumb(p, len(p), min_side, ctypes.byref(out), ctypes.byref(n),
                                            ctypes.byref(w), ctypes.byref(h)) != 0:
            return None
        try:
            return ctypes.string_at(out, n.value), w.value, h.value
        finally:
            self._dll.burrow_core_free(out, n.value)

    def panic_is_caught(self) -> bool:
        return self._dll.burrow_core_selftest_panic() == 99


def _load() -> Core | None:
    global reason
    if os.environ.get("BURROW_NO_CORE"):
        reason = "turned off (BURROW_NO_CORE)"
        return None
    if not os.path.isfile(DLL):
        reason = "not built"
        return None
    try:
        core = Core(ctypes.CDLL(DLL))
        if core.abi() != ABI:
            reason = f"wrong version (ABI {core.abi()}, Burrow wants {ABI})"
            return None
        probe = "Burrow ✓ é 文件 😀"
        if core.echo(probe) != probe or not core.version():
            reason = "failed its self-check"
            return None
        return core
    except Exception as ex:             # noqa: BLE001 - any failure means: use Python
        reason = f"couldn't load ({ex})"
        return None


def lib() -> Core | None:
    """The Rust core, or None to use the Python code. Loaded once, on first use."""
    global _lib, _tried
    if not _tried:
        with _lock:
            if not _tried:
                _lib = _load()
                _tried = True
    return _lib


def status() -> str:
    core = lib()
    return f"Rust core {core.version()}" if core is not None else f"Rust core {reason}"
