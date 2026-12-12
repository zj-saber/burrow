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
- Build tools: `tools/rust_env.ps1` (Rust's own LLVM dlltool and rust-lld, short target
  folders), used by `app\build.ps1` and `proto\build.ps1`.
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
7. [x] **Choose the interface toolkit** – **Slint** chosen. Prototypes built and measured:
       `proto/`: the same small window three ways (sidebar, path bar with Up, a virtual
       list of the folder, double-click to open), all reading folders with `burrow_core`
       through `proto/shared`. Build with `proto\build.ps1` (uses LLVM's dlltool and rust-lld
       from Rust's own tools: the bundled GNU ones can't build or link newer Windows crates);
       measure with `proto\measure.py` (invisible desktop, 5 runs, medians). Qt from Rust
       (cxx-qt) wasn't tried: it needs a C++ compiler and Qt's development files.

       | | Size | Ready: user folder / 100k files | CPU to settle | Private memory |
       |---|---|---|---|---|
       | Win32 (Windows' own controls) | 0.6 MB | 46 / 307 ms | 94 / 391 ms | 7 / 42 MB |
       | egui (OpenGL, redraws itself) | 5.1 MB | 140 / 157 ms | 562 / 906 ms | 114 / 133 MB |
       | Slint (software renderer) | 12.9 MB | 37 / 152 ms | 78 / 203 ms | 11 / 47 MB |
       | Burrow today (Python + Qt) | 88 MB | 478 / 454 ms | 797 / 1391 ms | 59 / 140 MB |
       | File Pilot (part 6) | – | 287 / 93 ms | 17.5 / 4.3 s | 556 / 600 MB |

       None use CPU when idle. Why **Slint**: fastest to start, small, a modern
       dark look close to today's, and its declarative UI files keep many screens
       manageable; Windows' own parts (right-click menus, icons, thumbnails, drag and drop)
       are still reachable through the window handle. Its license: GPLv3, or its free
       royalty-free licence, which asks for a "made with Slint" credit (About box or
       website). Win32 is the runner-up (smallest, truly native, but dark mode, tabs and
       a breadcrumb bar would all be hand-drawn); egui is out (most memory and CPU, no
       Windows icons or native feel).
8. [ ] **The Rust app** in `app/` (Slint), in small parts. Each part leaves an app that
       builds, runs and is tested on the invisible desktop; today's Python app stays the
       one in use until part 9.
       1. [x] Window: sidebar (places, drives), address bar (typed paths, %VARS%, a file
              path opens the file), back/forward/up/refresh (also Alt+arrows, Backspace,
              F5, mouse side buttons), details list (Windows icons and type names cached
              per extension, name/size/type/modified, folders first, natural sort, click a
              header to sort), Enter/double-click opens, Up selects the folder you came
              from, light/dark from Windows. `app\build.ps1` builds, `app\build.ps1 test`
              runs the unit tests (sorting, sizes, paths, history); `tests\rs_app.py` drives
              the real window on an invisible desktop with posted keys. Measured (busy PC,
              same run): ready in 130 ms (today's Burrow 674 ms), 15 MB private; 100k files
              322 ms vs 603 ms, 72 vs 141 MB. The extra ~75 ms over the bare Slint prototype
              is the sidebar's icons and drive labels, read before the window shows; part 2
              moves such work off the window thread.
       2. [x] Folders are read on a background thread (the window never waits on a disk):
              "Loading…" after 200 ms only, a newer request always beats an older one still
              waiting (tested with an unreachable share), failures leave you where you were
              (back/forward undone). Drive names and sidebar icons load in the background
              too. The open folder is watched (ReadDirectoryChangesW on its own thread):
              changes are read at most every 250 ms, keeping the selection and scroll; a
              folder deleted while open moves to its nearest parent. Ctrl+H shows hidden
              files. `BURROW_PROBE=<file>` makes the app write what it shows, for tests.
              Ready for input in ~115 ms even on 100k files (the list follows); idle CPU 0.
       3. [x] Selection with Explorer's rules: click, Ctrl+click toggles, Shift+click
              selects from the anchor, Ctrl+Shift adds the range; arrows, Home/End and
              PgUp/PgDn move (Shift extends, Ctrl only moves, Ctrl+Space toggles), Ctrl+A.
              A box dragged from beside the names (or from empty space) selects the rows
              it crosses, Ctrl+drag adds, and the list scrolls when the box nears an edge;
              clicking empty space clears. Typing filters the list (Backspace removes a
              letter, Esc clears); Enter opens every selected file (15 at most, with a
              message) and the first folder. Status bar: items, "N of M (filtered)",
              selected count and size, hidden files shown, free space on the right;
              messages fade after 6 s. A failing slow load no longer overwrites the
              address bar while you type in it. Unit tests cover the selection rules;
              `tests\rs_app.py` clicks, Ctrl/Shift-clicks, drags boxes, filters and
              double-clicks on the invisible desktop (4 runs in a row, all OK). Still
              ~115 ms to ready on 100k files, idle CPU 0.
       4. [x] Tabs: a strip above the toolbar (+ button, double-click on empty space),
              Ctrl+T, Ctrl+W/Ctrl+F4, Ctrl+Shift+T reopens, Ctrl+Tab/Ctrl+Shift+Tab, click
              to switch, middle-click closes a tab; middle-click on a folder or a sidebar
              place opens it in a tab behind. Each tab keeps its own folder, history,
              filter, selection and scroll; only the showing tab is watched, and a tab
              is read again when it shows. Closing the last tab closes the window. Settings
              are `%APPDATA%\Burrow\settings.json`, the Python app's file and keys
              (`session_tabs`, `session_current`, `show_hidden`, `new_tab_path`): only keys
              this app changed are written, merged into the file as it is on disk, so
              everything else stays as it was. Tabs are saved shortly after a change and
              at exit; at start only the showing tab is read, the others when first shown.
              Tests run with their own APPDATA (unit tests for reading, merging, a BOM, a
              broken file; `tests\rs_app.py` drives tabs, closes and restarts the app).
       5. [x] File operations. Ctrl+C/Ctrl+X/Ctrl+V with Explorer's clipboard formats
              (CF_HDROP and "Preferred DropEffect", so it works both ways with Explorer; a
              cut is emptied once pasted). Burrow's own copier on a background thread:
              Windows' CopyFileEx (dates and attributes kept, a cancelled file leaves no
              half file), folders copied with links skipped, moves on one drive are renames
              (a folder onto one of the same name merges), "name - Copy" in the same folder,
              Replace / Skip these / Keep both / Cancel for names already taken, problems
              (a missing source, a folder into itself) said first. The progress pill in the
              status bar fills to the share done, with a cancel button. TeraCopy takes over
              when found and chosen (`use_teracopy`, `teracopy_path`, `teracopy_close`).
              Delete (Recycle Bin) and Shift+Delete by Windows on a thread of its own, with
              the same questions and "Don't ask again"; what Windows couldn't delete is
              named. F2 renames in place (the name before the extension selected; Enter or a
              click elsewhere keeps it, Esc doesn't); Ctrl+Shift+N makes a folder and starts
              renaming it (New text file is ready for the menus of part 7). Questions are
              drawn in the window. Tests: unit tests for names, plans, copy/move/merge,
              rename, delete, the TeraCopy command line, and Windows reading our clipboard
              format; `tests\rs_app.py` copies, pastes, keeps both, replaces, cuts, renames,
              makes and deletes, using a private clipboard (BURROW_TEST_CLIPBOARD) and never
              the Recycle Bin. Not yet, as planned for later parts: Delete as administrator
              and why Windows refused (16), F2 on several items opens Bulk rename (15), cut
              and copied items tinted (7), previews letting go of files first (11).
       6. [x] Right-click menus (Burrow's own, kept as short as the Python app's) and drag
              and drop. On a file: Open, Open in new tab (folders), Open with… (Windows'
              chooser), Cut, Copy, Copy path, Rename, Delete, Extract here / Extract to
              "name\" / Add to archive… (`context_archive`; 7-Zip or NanaZip, then WinRAR,
              then Windows' own tar.exe, which runs without a window and passes on the
              downloaded-from-the-internet mark), Show in Explorer, Properties. On empty
              space: Paste / Paste with TeraCopy / Paste with built-in copier (greyed when
              there's nothing to paste), New folder, New text file, Refresh, Show hidden
              files, Open terminal here, Show in Explorer, Properties. A right-click on a row
              outside the selection selects just that row; on empty space it clears the
              selection. The menu is drawn in the window: arrows, Enter, Esc, Shift+F10 and
              the menu key work. New keys: Ctrl+Enter, Ctrl+Shift+C, Ctrl+Shift+V,
              Alt+Enter. Archivers with a window keep the pill until they close. Drag and
              drop through Windows (OLE): names dragged out carry Explorer's own data object,
              files dropped in (from Explorer or another tab) go to the folder row under the
              mouse (lit) or the open folder; Explorer's rule for move or copy (Ctrl, Shift,
              same drive), never into themselves or where they already are. Tests: unit tests
              for drag effects, a drag out and drop in through Windows' own objects, archive
              names and a tar round trip; `tests\rs_app.py` opens the menus by mouse and
              keyboard, runs entries, and checks Copy path. Later parts: Tags, folder colors,
              bookmarks (12, 15), Eject (12), View presets (10); drops on the sidebar and tabs
              (12).
       7. [x] Toolbar, address bar breadcrumbs and completion, menus and shortcuts. The
              command bar (`command_bar`; the chevron hides it): New ▾, Cut, Copy, Paste,
              Rename, Extract, Delete (greyed when they wouldn't do anything; Paste looks at
              the clipboard when the mouse comes over the bar, never by polling), Sort ▾
              (column and direction), View ▾ (hidden files, sidebar), with tooltips. The
              address bar shows the path as crumbs (click: go there, middle-click: a new
              tab, the first ones fold into "…" when it's long); a click beside them, F4,
              Ctrl+L or Alt+D make it a text field with the folders it could go on to
              (listed on a thread, Up/Down to pick one), Esc puts the crumbs back. A typed
              path takes the disk's own spelling; a file's path opens its folder with the
              file selected. ☰ holds File, Edit, View, Go and Tools (one submenu level,
              by mouse or arrows); View ▸ Menu bar shows them as a menu bar
              (`show_menubar`). New keys: Ctrl+I (invert selection), Ctrl+Shift+X
              (extract), Alt+Home, Alt+B (sidebar), F11 (full screen), Ctrl+Q. Tests: unit
              tests for crumbs, folding and the disk's spelling; `tests\rs_app.py` types
              with suggestions, opens a file's path, sorts from the toolbar, walks ☰ by
              keyboard, hides and shows the toolbar and sidebar. Later parts: the view
              preset box and Save view (10), view modes in View ▾ (9), Inspector (11),
              bookmarks, This PC and Network crumbs (12), split panes and New window (13),
              Settings, the simple toolbar style, and remembering the sidebar (14), the
              tool buttons and Copy/Move to folder (15), Ctrl+F (8).
       8. [x] Search (Everything, or the core's own) and folder sizes. Typing filters the
              folder at once; 150 ms after the last key it searches every folder under it
              (`everything_search`): Everything over its own IPC (WM_COPYDATA QUERY2, no
              DLL, asked from a thread with a hidden window, so a frozen Everything can't
              freeze Burrow), else the core's search on 4 threads, its matches added every
              100 ms. The matches (2,000 at most) replace the list, each with its subfolder
              drawn dimmed after the name; Enter, copy, delete, drag work on them; renaming
              one in a subfolder says to open its folder. Esc or clearing the text brings
              the folder back. Ctrl+F shows the search bar before anything is typed. Folder
              sizes (`everything_sizes`) come from Everything's index (nothing walks the
              disk) and are kept in sizes.json, the Python app's file and format, so they
              show at once even when Everything isn't running; they stay through refreshes.
              Tests: unit tests for Everything's answer format, where a match is, and the
              size cache's order (plus an opt-in one that asks the running Everything);
              `tests\rs_app.py` searches the subfolders with Ctrl+F, opens a folder found,
              clears with Esc, and shows a remembered folder size. Later parts: folder sizes
              in the Inspector (11).
       9. [x] Columns view, thumbnails and River views, icon size slider. In two parts:
          a. [x] Thumbnails, River, the icon size slider. The status bar has the view
              buttons (List, Thumbnails, River; also in View ▾ and ☰ ▸ View; Ctrl+Shift+6,
              7, 8) and the slider (16 to 64 px, Ctrl+wheel 4 px a notch; `icon_size`,
              `ctrl_wheel_icon_size`): list rows grow with it, with Windows' 32 or 48 px
              icons. Each tab keeps its view; new tabs open the last one chosen
              (`view_mode`). Thumbnails: a grid of pictures with names; River: photos at
              one height, each as wide as its picture, rows filled to the width exactly,
              the shapes read from the files' headers (JPEG with its EXIF turn, PNG, GIF,
              BMP, WebP) before any picture exists. Pictures: Windows' own thumbnails,
              JPEGs on this computer decoded by the core; three threads, what's on screen
              first, ~96 MB kept; never a cloud-only file's bytes. Only the tiles on screen
              are handed to the window, so 100,000 photos scroll like a few. Clicks, the
              box, Ctrl/Shift, arrows (up/down to the nearest tile), Page keys, Enter,
              rename, drag and drop, search and the menus work as in the list. Tests: unit
              tests for both layouts, the keys, the headers, shrinking; `tests\rs_app.py`
              switches views by keys, waits for the pictures, clicks and moves among tiles,
              opens a folder tile, checks River's shapes and Ctrl+wheel (renaming on a
              tile and drag and drop from tiles are wired but not in the tests yet).
          b. [x] Columns view and its preview column (the fourth status bar button, View
              ▾, Ctrl+Shift+L). To the left, the folders leading here, the drives first,
              each with the one on the way lit; then this folder's column (the list itself,
              narrowed, with a small size, so selection, typing, rename, drag and drop and
              the menus all work as in the list); then a peek into the folder selected or a
              preview of the file selected (its picture for a photo, else its icon; name,
              kind, size, date, Open). Right goes into a folder, Left goes up with the
              folder selected; a click in another column opens its folder with what was
              clicked selected. The columns are read on threads and kept, so they show at
              once when coming back; they scroll so this column and the next stay in view.
              Search results take the whole width. Tests: a unit test for the folders
              leading here; `tests\rs_app.py` checks the chain, the peek, the preview with
              its picture, Right, Left and a click in the peek. Later parts: media and text
              in the preview (Inspector, 11); folder sizes from Everything in the side
              columns; scrolling the columns sideways by hand (they align themselves only).
       10. [x] Column layouts and mixed sorting:
          a. [x] Column layouts and mixed sorting. All nine columns (Name, Size, Type, Date
              modified, created, accessed, Extension, Attributes, Status), in the Python
              app's settings (`view`, `folder_layouts`, `auto_fit_columns`), so a layout
              made in either app shows in both; nothing saved gives "Details + Dates". The
              header: a click sorts (again: the other way), dragging a column's left edge
              resizes it (the columns sit against the right end; Name takes the rest),
              dragging a column moves it (a line shows where), a right-click shows its menu:
              the columns, Folders first, Fit columns to content, Save layout for all
              folders / for this folder, Use the shared layout here. Sort ▾ has Folders
              first too (off: folders sort among the files by the column alone; Columns
              view keeps them first). Every change is kept at once, in the folder's own
              layout if it has one. Status shows only in synced folders (OneDrive's
              folders, or any with cloud files in them). Only the columns in the layout get
              their texts made. Tests: unit tests for reading layouts as the Python app
              writes them, folder keys, mixed sorting, attributes and cloud marks;
              `tests\rs_app.py` sorts by header clicks, turns Folders first off and on,
              shows a column from the menu, resizes and moves columns, fits them, keeps a
              folder's own layout and goes back to the shared one, and reads it all back
              from settings.json. Later: cloud folders from Windows' sync roots (sidebar,
              12); Name dragged elsewhere than first.
       11. [ ] Core check: use the Rust app as a daily explorer (browse, tabs, file
               operations, search, views) and fix what's missing, wrong or slow. The
               plan changed here (2026-12-08): Burrow is a basic file explorer first, fast,
               with a clean interface; the ideas below come back one at a time after it.
               Done so far: rows make their dates and marks only when shown, and share one
               type name per type (100,000 files: 79.6 MB, was 94.1; CPU 266 ms, was 391;
               selecting no longer copies every row); the window comes back where it was,
               as big as it was, maximized or not (`rs_window`, physical px; a place on a
               screen that's gone is ignored); dates follow `date_format` (the Python app's
               patterns); hidden files are dimmed; typing on after a search's matches came
               no longer adds the new matches to the old ones (duplicates). Tests: unit
               tests for the date patterns; `tests\rs_app.py` moves and resizes the window, restarts and
               finds it there. ☰ ▸ Tools ▸ About Burrow says which build it is
               ("nightly <date> (<commit>)", from build.rs) with Slint's own "made with
               Slint" credit (AboutSlint), as its royalty-free license asks. Nightly builds
               are published as GitHub pre-releases (never "latest", so the Python app's
               updater doesn't offer them).
               Burrow.exe and its window carry the nightly icon (assets\burrow-nightly.ico:
               the folder in dark blue; the stable one stays green), written into the exe by
               build.rs (no resource compiler needed). Whether the sidebar is shown is kept
               (`sidebar_shown`). The icon is now the folder wearing a ferret's mask
               (tools\make_icon.py, `--nightly` for the blue one).
               The sidebar gained Bookmarks (the Python app's `bookmarks`; Ctrl+B or Go ▸
               Bookmark this folder adds or removes the open folder; a plain folder icon, so
               an offline server is never asked), Cloud (Windows' sync roots, OneDrive's
               variables, the usual folder names: read after the window shows) and Network
               (mapped drives, moved out of This PC, and the computers opened lately:
               `recent_servers`). Opening \\computer lists its shared folders (NetShareEnum;
               not the hidden C$ ones), and a share's parent is its computer. The preview
               pane (Alt+P, View ▸ Preview pane, kept as `preview_pane`) shows the current
               item in every view but Columns (which has its own): the Columns preview,
               made a component both use. The middle of the window no longer needs the
               columns' whole width (min 360 px), so the pane fits and the window can be
               narrow. Not yet: renaming and reordering bookmarks, browsing the network
               (only computers you typed or opened).
               Nightly updates (app\src\update.rs): 4 s after the start (if `check_updates`)
               and from Tools ▸ Check for updates, GitHub's releases are read; a nightly of
               another commit, published after this build's commit (build.rs gives both), puts
               an Update button left of ☰ (and Tools ▸ Update to …). Installing downloads its
               zip (only from this repository's release downloads), checks it against the
               SHA-256 GitHub lists, unpacks it with Windows' tar, renames the running
               Burrow.exe to Burrow.exe.old, puts the new one in its place and starts it once
               the window closed (the tabs come back); the next start removes the .old one.
               No crates: urlmon downloads, BCrypt hashes. Tests never reach GitHub
               (`BURROW_UPDATE_FEED`: a file of their own, with a fake nightly they install).
               The preview pane is on until turned off, with its own button by the toolbar's
               chevron (lit while it shows); the sidebar's icons sit level with their names.
               Test pictures now show the whole window (the script follows the display's
               scaling while it takes one; before, Windows gave it a shrunk rectangle).
               One window (instance.rs): a second start hands its folders to the open
               Burrow over a named pipe (one per settings folder) and ends before making a
               window (~40 ms); each becomes a tab there and the window comes forward. The
               Python app's `single_instance` turns it off; a Burrow started by an update
               skips the hand-off (the old one may still be listening).
               Command palette (palette.rs, Ctrl+Shift+P, View ▸ Command palette): every
               entry of the menus (File, Edit, View, Sort, Columns, Go, Tools; taken from
               chrome::items, run through menu::chosen, so new entries show up by
               themselves) and settings with no menu entry (check for updates, one window,
               folder sizes from Everything), found by any words of their names; the ones
               whose name starts with what's typed come first. In place of a Settings window.
               8.15: a bar under each local drive in the sidebar, how full it is (red past
               90%), read with the drives in the background and kept current from the
               space each folder load reads anyway. Ctrl+X fades what's cut and says
               "3 items cut — Ctrl+V to paste, Esc to cancel"; Esc lets the clipboard go.
               Bookmarks drag into a new order. A folder seen before (Back, a bookmark,
               the address) shows as it was left: its selection and scroll position
               (this session only; Up still selects the folder you came out of).
               8.16: Space shows the current file big over the window (the list keeps the
               keys: arrows move on, Space or Esc closes; the sharp picture, up to 1600 px,
               made on a thread after a 120 ms pause). Undo (undo.rs, Ctrl+Z, Edit ▸ Undo):
               rename, Burrow's own moves and copies (never what replaced a file), deletes
               to the Recycle Bin (put back from the bin's own $I records, as Explorer's
               Restore does), new folders and files. Windows integration (integration.rs,
               Tools ▸ Open folders in Burrow / Win+E opens Burrow): the Python app's
               registry entries; refused from a temporary copy; a moved copy is followed
               at start. Tests use a registry file (RegLoadAppKey) and a Recycle Bin of
               their own. Type-ahead dropped: typing already filters. What's left before
               part 9: core/PARITY.md.
               8.17: drives come and go as they're plugged in (drives.rs: the window's
               WM_DEVICECHANGE, no polling; the list read again on a thread). Eject (⏏ on a
               USB stick, card, outside disk or DVD, as the Python app's eject.py: bus type
               by IOCTL, then CM_Request_Device_Eject; a tab showing the drive moves Home
               first). Text previews (peektext.rs: the first 32 KB on a thread, UTF-8, UTF-16
               or Windows-1252, binary left out, 400 lines) in the pane, Columns and Space.
               The palette's Settings: theme (as Windows, light, dark), the Python app's five
               date formats, where new tabs open, delete confirmations, TeraCopy, sidebar
               sections. A delete that fails names the programs that hold the files
               (Restart Manager, as installers ask). Tests: the drive message is sent with a
               real volume record (Windows won't post it); the copy race read is retried.
               8.18: the hand-off. The Python updater already installs the Rust build: it
               takes the Latest release's windows-x64.zip and copies it over its folder, and
               both apps read %APPDATA%\Burrow. So the Rust build tidies up after it at the
               start (handoff.rs, on the update thread): the Python app's _internal folder
               removed, only when it plainly is one (base_library.zip, python3*.dll), and
               Settings ▸ Apps' version and size brought up to date; uninstall.ps1 and the
               shortcuts keep working. Stable builds (build.ps1 stable): version 1.0.0 from
               Cargo.toml, the stable icon, updates from stable releases only (1.0 and up, so
               never a Python 0.x); nightlies follow whichever came out last. The crash log
               (crash.rs): a panic on any thread adds when, which build, the message and the
               place to %APPDATA%\Burrow\crash.log (256 KB at most). Tests: a dry run of the
               hand-off with the Python updater's own prepare and swap script, a fake Python
               install and a registry file of the tests' own; a crash on purpose.
               8.19: Space, richer. PDFs, Office files, mail, video and music go to Windows'
               own previewer (winprev.rs: the one Explorer's pane uses, in Windows' preview
               process; COM on a thread of its own; it draws in a child window laid over
               Space's picture area, hidden while a menu, dialog or the palette is over it).
               Only for those types: pictures and text stay Burrow's own (faster, zoomable).
               Office files without Office: officedoc.rs reads .docx (headings, lists,
               tables), .xlsx (a table per sheet) and .pptx (each slide's text) itself, from
               the XML only (a small zip reader; miniz_oxide, already in the build, inflates).
               Pictures zoom: the wheel at the pointer, drag to move, double-click 2.5x and
               back; zoomed in, the picture is made again at up to 4096 px. Long text scrolls.
               8.20: the tools (tools.rs, ui/tools.slint; ☰ ▸ Tools and the palette), each a
               window of its own, made when opened and dropped when closed. Bulk rename
               (tools/rename.rs, as bulkrename.py): the selected items (or all shown), find
               and replace (plain or a regular expression, replacements written as in Python:
               \1, \g<name>), a pattern ({name} {n} {date} {parent}), a counter (from, step,
               digits) and the case; the new names live, with what's wrong with any; two
               steps, so names can swap; Ctrl+Z undoes it; the choices are kept as
               `rename_recent`. Find duplicates (tools/dupes.rs, as duplicates.py): one or
               more folders (;), names to skip, the Python app's sizes; by size, then the
               first 64 KB, then the whole file (SHA-256, BCrypt); hard links count once; tick
               by rule (all but the oldest, newest, shortest path), one copy always stays;
               ticked go to the Recycle Bin (Ctrl+Z). Compare & sync (tools/compare.rs, as
               compare.py): update, mirror or two-way; by time and size (2 s slack, and an
               exact hour on FAT) or contents; links and junctions left alone, names to skip
               (`sync_excludes`), a file facing a folder only shown, a folder on one side with
               its size and files, the last eight pairs (`sync_pairs`, Recent); a row's action
               changes by clicking it; Sync first says what it will do, the second press does
               it; deletes go to the Recycle Bin (Ctrl+Z). Left out: the Python windows'
               right-click menus (open, tick a folder's copies), Compare's filter box and its
               permanent-delete switch.
               8.21: the last "before 9" gaps. Split panes (panes.rs; Ctrl+\ side by side,
               Ctrl+Shift+\ stacked, Ctrl+Alt+\ turns them, F6 the other pane, Ctrl+Alt+M moves
               a tab across; ☰ ▸ View, the palette and a tab's new right-click menu): two panes,
               each with its own tabs. The live one is the app as before (address bar, files,
               keys, menus are its; its tabs are State's), the other shows its folder as a
               plain list, watched and kept fresh, and comes alive when clicked: the two swap
               their tabs, so nothing else needed to change. Files dragged onto the other pane
               go to its folder (or the folder row under the mouse). Kept in the Python app's
               own `pane_layout` (its nested layouts read as their first two panes). Two panes
               at most (Python allows more). Several windows (Ctrl+N, File ▸ New window, "Open
               in new window" on folders and tabs): each another Burrow process, started with
               --new-window, that neither hands its folders over nor listens, and leaves the
               session and window place to the first window, as Python's extra windows do;
               settings are merged key by key, so neither undoes the other's. Ready in the
               background (tray.rs; the palette's switch, Python's `run_in_background`): a tray
               icon (Open, New tab, Quit), closing the window hides it with its tabs saved and
               the memory given back, later starts and Win+E bring it back, and Burrow starts
               with Windows hidden (the same Run entry, "Burrow", with --background); Exit
               (Ctrl+Q) still ends it. Video and music in the preview pane: a Play button (and
               "Play in the preview pane" in the palette) opens Windows' player over the
               picture; nothing plays by itself (as in Python), and another item, a tab, Space
               or closing the pane stops it and lets go of the file.
       The About box carries the "made with Slint" credit (Slint's royalty-free license).
9. [x] **The core replaces the Python app** – the Rust app's core works day to day; only
       then is it released (with your OK). Released 2026-12-10 as Burrow 1.0.0 (GitHub's
       Latest release, `v1.0.0`, built with `app\build.ps1 stable`): the Python app's updater
       offers it and hands over (8.18); stable Rust builds then follow stable releases only.
       1.0.1: video and music play with Burrow's own player (Media Foundation's MFPlay,
       Windows 11 often has no previewer for them) with pause, a seek bar and the time; a
       click on a sidebar heading folds its section; Folder color (Explorer's too); the
       Python app's color themes, text size and roomy spacing; symbols fall back to Segoe
       MDL2 Assets where Segoe Fluent Icons is missing.
       1.0.2: a Settings window (☰ ▸ Tools ▸ Settings…, Ctrl+,) with the palette's
       settings laid out; folder colors read on a thread, never while the list is drawn.
       1.0.3: Home (the sidebar's first entry, Alt+Home, Up from a drive, or typing This
       PC): your folders, then every drive with a bar of how full it is and "X free of Y".
       It is the Python app's This PC place ("::drives"), so sessions carry over.
       1.0.4: Settings became a drop-down (the gear by ☰, Ctrl+,): one line per setting, a
       search box, ↑ ↓ ← → Enter, changes at once; it stays open while you work.
       1.0.5: network and cloud for anyone's PC (network.rs). Mapped drives are named after
       their share ("media (\\nas) (Z:)"), and the ones Windows remembers but can't reach
       are listed too, greyed; opening one reconnects it (the saved sign-in, or Windows'
       sign-in box). Network locations (Explorer's Network Shortcuts, read from their
       target.lnk, never from the network) go under Network and on Home. Cloud folders come
       also from what services pin to Explorer's navigation pane, Google Drive's own drive,
       Dropbox's info.json and OneDrive's known folder, and show on Home with your folders.
       Home asks a share how full it is on a thread of its own, after the page is up (4 s at
       most). Leaving a folder on a share that stopped answering no longer waits on its
       watcher (it ends on its own thread).
       1.0.6: color tags (tags.rs), the Python app's seven in its tags.json: right-click ▸
       Tags, dots after the name, the sidebar's Tags with counts, a tag's list (::tag:red).
       Burrow's renames, moves, copies, deletes and their undos carry them along.
       1.0.7: bookmarks mirrored in Explorer's Quick Access (quick_access_sync, on as in
       Python): pinned in order, unpinned when taken away, off the window's thread.
       1.0.8: richer previews: code and config files in colors (highlight.rs, drawn with
       Slint's StyledText), and an archive's contents as a tree with totals (peekarchive.rs).
       Both read only for the file being previewed, on a thread.
       Also in 1.0.8: the sidebar's bookmarks and places show folder colors and tag dots,
       and rows of Columns view's columns and peek drag out to Explorer or other apps.
       And: Burrow's own title bar (frame.rs; setting windows_title_bar brings Windows'
       back), the menu bar hidden with Alt/F10 showing it, the preview pane as a card over
       the list as tall as its content, and flat view (flat.rs, place ::flat:<folder>).
10. [ ] **Ideas, after the core**, in this order. Each is off until used (nothing loaded,
       nothing running), measured before and after (ready time, memory), and left out if
       it slows anything down:
       1. [x] Bookmarks in the sidebar (with Cloud, Network and the preview pane; see 11).
       2. [ ] A small Settings window: theme, hidden files, Everything's switches.
       3. [ ] Windows integration: open folders in Burrow, Win+E; then tray, start with
              Windows, Quick Access mirror, updates, crash log, installer.
       4. [ ] Space to preview: pictures and text first, in a light window of its own;
              later the rest of the Inspector (syntax colors, archives, PDF, media, EPUB,
              RAW, Office).
       5. [ ] Split panes and multiple windows.
       6. [ ] View presets (built-in and your own) and Save view (a folder's view mode too).
       7. [ ] Tools, each in its own window, loaded when opened: compare & sync, find
              duplicates, bulk rename, folders for loose files, folder colors, compress.
       8. [ ] The sidebar's other sections (cloud, network, tags, eject, storage pills,
              reordering), tags, cloud folders from Windows' sync roots, themes and
              window material (Mica/Acrylic).
