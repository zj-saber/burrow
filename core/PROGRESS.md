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
5. [ ] **Thumbnails** – decode and shrink pictures.
6. [ ] **Measure** – side-by-side timings against File Pilot.
7. [ ] **Choose the interface toolkit** – e.g. native Win32 (windows-rs), Slint, egui, or Qt
       from Rust; a small prototype window of each candidate before deciding.
8. [ ] **The Rust app**, screen by screen (to be split into parts once 7 is decided): window
       and tabs, folder views, sidebar, toolbar and path bar, file operations, right-click
       menus and drag and drop, previews and Quick Look, Settings and themes, network and
       cloud drives, tray and updates.
9. [ ] **Parity check and release** – every feature in the README works; all tests ported.
