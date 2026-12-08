# Rust port: progress

**Goal: a full Rust version of Burrow. Nothing is published until it's complete.**

The work is split into small parts, so it can stop after any of them. Each part leaves the
current Python app working and tested: Burrow falls back to its Python code if the Rust
library is missing, fails its self-check or errors. To continue: "continue the Rust work",
then start the first part not marked done.

The real work goes in plain Rust modules (listing, search, sizes, thumbnails…) that the
future Rust app uses directly. The C-ABI functions in `lib.rs` are a thin layer that lets
today's Python app use and test them meanwhile.

## How it fits together
- `core/` – the Rust crate (`burrow_core`), a plain C-ABI DLL. No Python dependency, so it
  works with any Python version. Built with the GNU toolchain (no Visual Studio needed); it
  depends only on Windows' own DLLs.
- `burrow/fastcore.py` – loads `burrow/native/burrow_core.dll` with ctypes, checks the ABI
  number and a text round trip, and gives `lib()` (or None, meaning: use Python).
  `BURROW_NO_CORE=1` forces the Python code.
- `tools/build_core.ps1` – builds the DLL into `burrow/native/` (skipped, with a note, if Rust
  isn't installed). `build.ps1` calls it and bundles the DLL into the exe.
- Rules for every exported function: never panic across the boundary (`guard`), text as UTF-8
  pointer + length, results in buffers freed with `burrow_core_free`. Bump `ABI` in both
  `lib.rs` and `fastcore.py` when a signature changes.
- Tests: `tests/rust_core.py` (the library and the fallbacks), `tests/rust_listing.py`
  (Rust and Python folder listings identical, and timings), `tests/exe_hidden.py` (the
  built exe on an invisible desktop: starts, loads the core, no crash). Run the suite with
  BURROW_NO_CORE=1 too, so the Python path stays covered.

## Parts
1. [x] **Setup** – crate, loader with fallback, build and bundling, tests. No visible change.
2. [x] **Reading folders** – `core/src/listing.rs`: FindFirstFileExW (basic info, large
       fetch), natural sort keys as bytes (`natural_key`, mirrored in model.py) and
       extensions; `scan_dir` uses it and builds rows through `Entry.listed`. Identical to the
       Python path (tests/rust_listing.py), 2.3–2.6x faster: 100k files 447 → 190 ms, of
       which ~100 ms is the Rust read and ~70 ms Python building rows (goes away in the Rust
       app). Rust unit tests: `cargo test` with CARGO_TARGET_DIR set to a short path (this
       repo's folder is so deep the test exe passes Windows' 260-character limit).
3. [x] **Search** – `core/src/search.rs`: breadth-first walk on 4 threads (shared queue),
       words AND-ed, `*`/`?` whole-name wildcards, case-insensitive; links and junctions not
       followed; stops at the limit; start / take (polled every 100 ms) / cancel by id.
       Used by type-to-search when Everything isn't running (folderview `_own_search`, rows
       appended with `DirModel.append_entries`, sorted when done). Same hits as a plain walk
       (tests/rust_search.py); C:\Windows 5.2 s → 0.9 s, home folder 4.7 s → 1.5 s
       (388k matches). Possible later: use it also when Everything runs but doesn't index
       the folder (USB, network).
4. [x] **Folder sizes** – `core/src/walk.rs` (the shared multi-threaded walker, also used
       by search now) and `core/src/sizes.rs` (bytes, files, folders; running totals;
       start / poll / cancel by id; `dir_size` waits). Without Everything, the inspector
       adds up a selected folder ("so far…" then the total; not for whole drives or network
       folders), and copy/move totals use it. Same as a plain count (tests/rust_sizes.py);
       C:\Windows 5.1 s → 0.86 s, home folder 4.1 s → 1.3 s. Left out on purpose: sizes for
       every subfolder in the list without Everything (would walk whole drives).
5. [x] **Thumbnails** – JPEGs: `core/src/jpeg.rs` (jpeg-decoder crate, no rayon; scaled
       IDCT so a 12 MP photo decodes straight to 500×375; EXIF orientation applied; refuses
       CMYK/16-bit, non-sRGB ICC profiles, damaged files). `thumbs.fast_jpeg` uses it for
       local JPEGs that aren't cloud-only; everything else still goes to Windows. Matches
       Windows' thumbnails within 1/255 (tests/rust_jpeg.py, all 8 orientations). 30 ms each
       vs Windows 87 ms for photos it hasn't seen; 7 ms slower than Windows' cache (23 ms)
       for ones it has – asking the cache first costs 17 ms on a miss, so not done. Faster
       still would need a SIMD decoder (libjpeg-turbo / zune-jpeg with scaling). Measured first (60 photos, 4000×3000 JPEG): thumbnails come from
       Windows' shell (IShellItemImageFactory, raw.shell_thumbnail): 76 ms each the first
       time (Windows decodes), 21 ms from its cache (a 768×576 bitmap for a 320 px request;
       256 px is slower, 35 ms, as that cache size isn't filled). ~95% of the time is inside
       Windows; Python adds ~2 ms. So moving the same call to Rust gains nothing now; the
       Rust app will make that call directly anyway. The only real gain: decoding JPEGs
       ourselves with IDCT downscaling for the first view (needs a JPEG crate, EXIF
       rotation and color profiles) – undecided.
6. [x] **Measure** – `tests/bench_vs_filepilot.py`: both exes on an invisible desktop, 5
       runs each after a warm-up (File Pilot's settings backed up and put back; skipped if
       it's running). File Pilot 0.8.5 vs Burrow (Python + Rust core), medians:

       | Folder | Ready (Burrow / FP) | CPU to settle | Private memory |
       |---|---|---|---|
       | User folder | 449 / 287 ms | 0.7 / 17.5 s | 59 / 556 MB |
       | System32 (4,700) | 450 / 83 ms | 0.7 / 2.2 s | 63 / 559 MB |
       | 10,000 files | 462 / 122 ms | 0.9 / 5.8 s | 68 / 568 MB |
       | 100,000 files | 612 / 93 ms | 1.7 / 4.3 s | 140 / 600 MB |

       File Pilot is ready 2–6x sooner; Burrow uses a tenth of the memory and far less CPU.
       Burrow's ~450 ms floor is Python + Qt starting up, not folder reading, so only the Rust
       app (part 8) closes it. Found and fixed on the way: since part 4 the inspector added
       up the open folder with nothing selected (6 s of CPU on the user folder, whole drives
       for C:\); it now sizes only a selected folder (tests/rust_sizes.py checks both).
7. [ ] **Choose the interface toolkit** – e.g. native Win32 (windows-rs), Slint, egui, or Qt
       from Rust; a small prototype window of each candidate before deciding.
8. [ ] **The Rust app**, screen by screen (to be split into parts once 7 is decided): window
       and tabs, folder views, sidebar, toolbar and path bar, file operations, right-click
       menus and drag and drop, previews and Quick Look, Settings and themes, network and
       cloud drives, tray and updates.
9. [ ] **Parity check and release** – every feature in the README works; all tests ported.
