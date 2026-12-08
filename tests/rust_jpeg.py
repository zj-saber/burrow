# Run from the repo root:  .venv\Scripts\python.exe -u tests\rust_jpeg.py
# Needs the Rust core built (tools\build_core.ps1). Nothing is shown on screen.
"""JPEG thumbnails from the Rust core look like Windows' own:
- the same picture (pixel by pixel, within rounding) and the same shape, for ordinary,
  progressive, greyscale, tiny and large photos, and every EXIF orientation (phone photos);
- left to Windows: colour profiles other than sRGB, damaged files, files only in the cloud
  (offline), network files, and anything that isn't a JPEG;
- the thumbnail view gets them through its loader.
Prints timings against Windows on files it has never seen."""
import os, sys, time, shutil, random, struct, ctypes
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, root)
sys.stdout.reconfigure(encoding="utf-8")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
out = os.path.join(os.environ.get("TEMP", "."), "burrow-tests"); os.makedirs(out, exist_ok=True)
from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QImage, QImageWriter, QPainter
from PySide6.QtWidgets import QApplication
qa = QApplication(sys.argv)
from burrow import fastcore, raw, thumbs

ok = True
def check(name, cond, extra=""):
    global ok
    ok &= bool(cond); print(("PASS " if cond else "FAIL ") + name, extra, flush=True)


core = fastcore.lib()
if core is None:
    print("SKIP the Rust core isn't available:", fastcore.reason); sys.exit(0)

D = os.path.join(out, f"rust jpeg {os.getpid()}"); os.makedirs(D)


def picture(w, h, seed=1):
    """Coloured blocks plus a red top-left corner and a blue bottom-right one, so a wrong
    rotation or flip can't look right."""
    random.seed(seed)
    img = QImage(w, h, QImage.Format.Format_RGB32); img.fill(QColor(230, 230, 220))
    p = QPainter(img)
    for _ in range(60):
        p.fillRect(random.randrange(w), random.randrange(h), random.randrange(w // 20 + 1, w // 3 + 2),
                   random.randrange(h // 20 + 1, h // 3 + 2),
                   QColor(random.randrange(256), random.randrange(256), random.randrange(256)))
    p.fillRect(0, 0, w // 3, h // 3, QColor(220, 20, 20))
    p.fillRect(w - w // 4, h - h // 4, w // 4, h // 4, QColor(20, 40, 220))
    p.end()
    return img


def save(img, name, progressive=False, grey=False):
    path = os.path.join(D, name)
    if grey:
        img = img.convertToFormat(QImage.Format.Format_Grayscale8)
    wr = QImageWriter(path, b"jpg"); wr.setQuality(92); wr.setProgressiveScanWrite(progressive)
    assert wr.write(img), wr.errorString()
    return path


def insert_segment(path, marker, payload):
    """Put an APPn segment right after the start-of-image marker."""
    data = open(path, "rb").read()
    seg = bytes([0xFF, marker]) + struct.pack(">H", len(payload) + 2) + payload
    open(path, "wb").write(data[:2] + seg + data[2:])


def exif(orientation):
    tiff = b"II*\x00" + struct.pack("<I", 8) + struct.pack("<H", 1) + struct.pack("<HHIHH", 0x0112, 3, 1, orientation, 0) \
        + struct.pack("<I", 0)
    return b"Exif\x00\x00" + tiff


def to_qimage(got):
    data, w, h = got
    return QImage(data, w, h, w * 4, QImage.Format.Format_RGB32).copy()


def fit(img, side=thumbs.THUMB_PX):
    if max(img.width(), img.height()) > side:
        img = img.scaled(side, side, Qt.AspectRatioMode.KeepAspectRatio, Qt.TransformationMode.SmoothTransformation)
    return img.convertToFormat(QImage.Format.Format_RGB32)


def difference(a, b):
    """Mean per-channel difference (0-255) after bringing both to the same small size."""
    if abs(a.width() / a.height() - b.width() / b.height()) > 0.03:
        return 999
    a = a.scaled(64, 64, Qt.AspectRatioMode.IgnoreAspectRatio, Qt.TransformationMode.SmoothTransformation)
    b = b.scaled(64, 64, Qt.AspectRatioMode.IgnoreAspectRatio, Qt.TransformationMode.SmoothTransformation)
    total = 0
    for y in range(64):
        for x in range(64):
            ca, cb = a.pixelColor(x, y), b.pixelColor(x, y)
            total += abs(ca.red() - cb.red()) + abs(ca.green() - cb.green()) + abs(ca.blue() - cb.blue())
    return total / (64 * 64 * 3)


def same_as_windows(path, label):
    got = core.jpeg_thumb(path, thumbs.THUMB_PX)
    win = raw.shell_thumbnail(path, thumbs.THUMB_PX)
    if got is None or win.isNull():
        check(f"like Windows: {label}", False, f"rust {'none' if got is None else 'ok'}, windows {'none' if win.isNull() else 'ok'}")
        return
    a, b = fit(to_qimage(got)), fit(win)
    d = difference(a, b)
    check(f"like Windows: {label}", d < 4, f"({a.width()}×{a.height()} vs Windows {b.width()}×{b.height()}, "
                                          f"difference {d:.1f}/255)")


same_as_windows(save(picture(4000, 3000), "photo.jpg"), "a 4000×3000 photo")
same_as_windows(save(picture(3000, 4000, 2), "portrait.jpg"), "a portrait photo")
same_as_windows(save(picture(4000, 3000, 3), "progressive.jpg", progressive=True), "a progressive JPEG")
same_as_windows(save(picture(2000, 1500, 4), "grey.jpg", grey=True), "a greyscale JPEG")
same_as_windows(save(picture(120, 90, 5), "tiny.jpg"), "a tiny one (smaller than a thumbnail)")
same_as_windows(save(picture(9000, 6000, 6), "huge.jpg"), "a 54-megapixel one")
for o in range(1, 9):
    p = save(picture(1600, 1200, 10 + o), f"orientation {o}.jpg")
    insert_segment(p, 0xE1, exif(o))
    same_as_windows(p, f"EXIF orientation {o}")
p = save(picture(800, 600), "srgb.jpg")
insert_segment(p, 0xE2, b"ICC_PROFILE\x00\x01\x01" + b"\x00" * 40 + b"desc sRGB IEC61966-2.1" + b"\x00" * 40)
check("an sRGB colour profile is fine", core.jpeg_thumb(p, 320) is not None)

# ----- left to Windows -------------------------------------------------------------------
p = save(picture(800, 600), "p3.jpg")
insert_segment(p, 0xE2, b"ICC_PROFILE\x00\x01\x01" + b"\x00" * 40 + b"desc Display P3" + b"\x00" * 40)
check("another colour profile is left to Windows", core.jpeg_thumb(p, 320) is None and thumbs.fast_jpeg(p) is None)
p = save(picture(800, 600), "cut.jpg"); data = open(p, "rb").read(); open(p, "wb").write(data[:len(data) // 3])
check("a damaged file is left to Windows", core.jpeg_thumb(p, 320) is None)
p = os.path.join(D, "not really.jpg"); open(p, "wb").write(b"\x89PNG\r\n\x1a\n" + b"\x00" * 100)
check("a PNG named .jpg is left to Windows", core.jpeg_thumb(p, 320) is None)
check("a missing file is left to Windows", core.jpeg_thumb(os.path.join(D, "missing.jpg"), 320) is None)
p = save(picture(800, 600), "offline.jpg")
ctypes.windll.kernel32.SetFileAttributesW(p, 0x1000 | 0x20)        # OFFLINE: only in the cloud
check("a file only in the cloud is never read", thumbs.fast_jpeg(p) is None)
ctypes.windll.kernel32.SetFileAttributesW(p, 0x20)
check("network files are left to Windows", thumbs.fast_jpeg(r"\\server\share\photo.jpg") is None)
check("other formats are left to Windows", thumbs.fast_jpeg(save(picture(80, 60), "x.jpg").replace(".jpg", ".png")) is None)
img = thumbs.fast_jpeg(os.path.join(D, "photo.jpg"))
check("fast_jpeg gives a picture at least a thumbnail big", img is not None and max(img.width(), img.height()) >= 320,
      f"{img.width()}×{img.height()}" if img is not None else "")

# ----- through the thumbnail loader ----------------------------------------------------------
ld = thumbs.ThumbLoader()
paths = [os.path.join(D, f"orientation {o}.jpg") for o in range(1, 9)]
for p in paths:
    ld.get(p, 1)
end = time.time() + 10
while time.time() < end and not all(ld.peek(p, 1) is not None for p in paths):
    qa.processEvents(); time.sleep(0.01)
got = [ld.peek(p, 1) for p in paths]
check("the thumbnail view's loader gets them", all(g is not None and max(g.width(), g.height()) == 320 for g in got),
      str([(g.width(), g.height()) if g is not None else None for g in got]))

# ----- speed on files Windows has never seen ------------------------------------------------
src = [save(picture(4000, 3000, 100 + i), f"speed {i:02d}.jpg") for i in range(24)]
fresh = []
for i, s in enumerate(src):                     # copies with new names: no Windows cache yet
    f = os.path.join(D, f"fresh {i:02d}.jpg"); shutil.copyfile(s, f); fresh.append(f)
t0 = time.perf_counter()
for f in src:
    fit(to_qimage(core.jpeg_thumb(f, thumbs.THUMB_PX)))
t_rs = (time.perf_counter() - t0) / len(src) * 1000
t0 = time.perf_counter()
for f in fresh:
    fit(raw.shell_thumbnail(f, thumbs.THUMB_PX))
t_win_cold = (time.perf_counter() - t0) / len(fresh) * 1000
t0 = time.perf_counter()
for f in fresh:
    fit(raw.shell_thumbnail(f, thumbs.THUMB_PX))
t_win_warm = (time.perf_counter() - t0) / len(fresh) * 1000
check("faster than Windows the first time", t_rs < t_win_cold,
      f"(Rust {t_rs:.0f} ms each; Windows {t_win_cold:.0f} ms first time, {t_win_warm:.0f} ms from its cache)")
check("about as fast as Windows' cache", t_rs < t_win_warm * 1.5, f"(Rust {t_rs:.0f} ms vs {t_win_warm:.0f} ms)")


def wipe(p):
    def unlock(fn, path, _exc):
        os.chmod(path, 0o666); fn(path)
    shutil.rmtree(p, onexc=unlock)


wipe(D)
print("ALL OK" if ok else "SOME FAILED")
os._exit(0)
