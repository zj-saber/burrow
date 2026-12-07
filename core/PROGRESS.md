# Rust core: progress

Burrow's slow paths move into a small Rust library, one part at a time. Each part is
released on its own, and Burrow falls back to its Python code if the library is missing,
fails its self-check or errors, so work can stop after any part. To continue: "continue the
Rust work" and start the first part not marked done.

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
- Tests: `tests/rust_core.py` (the library and the fallbacks), `tests/exe_hidden.py` (the
  built exe on an invisible desktop: starts, loads the core, no crash).

## Parts
1. [x] **Setup** – crate, loader with fallback, build and bundling, tests. No visible change.
2. [ ] **Reading folders** – `scan_dir` (model.py) in Rust: FindFirstFileExW with
       FIND_FIRST_EX_LARGE_FETCH, returning names, sizes, times and attributes in one buffer;
       sorting too. Compare against the Python path on big folders (10k, 100k files).
3. [ ] **Search** – recursive search across threads.
4. [ ] **Folder sizes** – folder sizes and Calculate size.
5. [ ] **Thumbnails** – decode and shrink pictures.
6. [ ] **Measure** – side-by-side timings against File Pilot; decide what else is worth moving.
