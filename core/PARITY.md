# Rust port: parity with the Python app (as of part 8.21, 2026-12-10)

Every **Before 9** line is done; step 9 is done too: the Rust app is Burrow 1.0.0, the stable
release (2026-12-10).

What the Python Burrow (0.13.x) does, and where the Rust app stands. Step 9 (Rust becomes
the stable release) needs every **Before 9** line done; **After 9** lines are the ideas list
(PROGRESS.md, part 10), built one by one after; **Dropped** lines stay out on purpose.

✅ done · 🟡 partly · ❌ not yet

## Before 9: what everyday use needs

| Python app | Rust | Notes |
|---|---|---|
| Tabs, session restore, window place | ✅ | |
| One window (later starts open tabs) | ✅ | named pipe, per settings folder |
| Sidebar: bookmarks, places, cloud, drives, network | ✅ | bookmarks drag to reorder |
| Drive usage bars | ✅ | |
| Drives appear and go as they're plugged in (devwatch) | ✅ | WM_DEVICECHANGE, no polling |
| Eject a USB stick, card, outside disk or DVD (sidebar) | ✅ | |
| Address bar: crumbs, typed paths, %VARS%, completions | ✅ | |
| Details, Thumbnails, River, Columns views | ✅ | |
| Per-folder layout (shared or own), sort, columns | ✅ | |
| Type to filter, search (Everything or own) | ✅ | |
| Folder sizes (Everything, own walker) | ✅ | |
| Copy, cut, paste, drag and drop, TeraCopy | ✅ | |
| Cut items drawn faded | ✅ | Python also tints *copied* items; left out (noise) |
| Delete (Recycle Bin, permanent), confirm | ✅ | |
| Why a delete failed (which program has it open) | ✅ | Restart Manager |
| Rename in place, new folder or file | ✅ | |
| Undo (Ctrl+Z) | ✅ | **new**: Python has none |
| Extract here / to folder, add to archive | ✅ | |
| Right-click menu (Burrow's own, short) | ✅ | |
| Menu bar, ☰, command bar, shortcuts | ✅ | |
| Command palette | ✅ | **new** |
| Preview pane: pictures, details | ✅ | |
| Preview of text files (pane, Columns, Space) | ✅ | 1.0.8: syntax colors for code and config files (highlight.rs, setting text_syntax_colors) |
| Space: big look (Quick Look) | ✅ | pictures and text |
| Settings that matter day to day | ✅ | in the palette: theme, dates, new tabs, confirmations, TeraCopy, sidebar sections. TeraCopy's path stays in settings.json (set by the Python app). |
| Updates from GitHub | ✅ | nightlies, and stable releases (build.ps1 stable) |
| Windows integration: open folders, Win+E | ✅ | same registry entries as Python's |
| Light/dark from Windows | ✅ | |
| Moving Python users over | ✅ | the Python updater installs a stable Rust release as it is; the Rust build removes the Python files and updates Settings ▸ Apps. Dry run in the tests. |
| A crash log | ✅ | %APPDATA%\Burrow\crash.log |

## Also before 9 (asked for on 2026-12-10: what Python users would otherwise lose)

| Python app | Rust | Notes |
|---|---|---|
| PDF preview, zoomable | ✅ | Space: Windows' previewer (Edge's); the pane shows the page's picture |
| Office previews | ✅ | Space: Windows' previewer when Office is installed, else Burrow reads .docx/.xlsx/.pptx |
| Outlook mail (.msg) preview | ✅ | Space: Windows' previewer |
| Video and music playing | ✅ | Space: Windows Media Player's previewer; the pane: Play opens it there (nothing autoplays, as in Python) |
| Zoomable photo viewer | ✅ | Space: wheel, drag, double-click; made again at up to 4096 px |
| Bulk rename | ✅ | its own window, made when opened; Ctrl+Z undoes it |
| Find duplicates | ✅ | its own window; several folders, names to skip; Ctrl+Z brings deletes back |
| Compare & sync folders | ✅ | its own window; recent pairs, names to skip; Sync asks first. No filter box or right-click menu |
| Several windows | ✅ | Ctrl+N, Open in new window: each its own process; the first window keeps the session |
| Split panes | ✅ | side by side or stacked, tabs in each, F6, drag onto the other pane; Python's `pane_layout`. Two panes at most (Python: more) |
| Run in the background (tray) | ✅ | Python's switch (palette): tray icon, closing hides, starts with Windows hidden |

## After 9: the ideas list, in order

| Python app | Rust | Notes |
|---|---|---|
| Syntax colors in text previews | ❌ | |
| EPUB, RAW previews | ❌ | each loaded only when used |
| Archive contents in the preview | ✅ | 1.0.8: peekarchive.rs; zip read directly, others through 7-Zip/NanaZip or tar.exe (setting preview_archives) |
| View presets, Save view | ❌ | per-folder layout covers most of it |
| Folderize (folders for loose files) | ❌ | its own window, loaded when opened |
| Folder colors (Explorer's) | ✅ | 1.0.1: right-click ▸ Folder color, the same ten colors and icon files; shown in the list |
| Color tags | ✅ | 1.0.6: right-click ▸ Tags, dots after the name, the sidebar's Tags (a tag's list: ::tag:red), the Python app's tags.json; they follow renames, moves, copies, deletes |
| Sidebar: tags section, custom order, hide sections | 🟡 | 1.0.6: Tags section; 1.0.1: a heading click folds its section (sidebar_collapsed); cloud/network can be hidden |
| Start with Windows | ✅ | part of Ready in the background, as in Python |
| Quick Access mirror | ✅ | 1.0.7: quickaccess.rs, the Python app's script in a hidden idle PowerShell, only after bookmarks change (or at start if they changed) |
| Network keep-alive | ❌ | |
| Color themes, text size, roomy rows | ✅ | 1.0.1: in the palette, the Python app's settings keys |
| Window material (Mica/Acrylic) | ❌ | needs a renderer that draws with alpha (the software renderer can't) |
| Video and music player | ✅ | 1.0.1: Media Foundation (MFPlay) in the preview pane and Space: pause, seek, time |
| Smooth wheel scrolling (glide) | ❌ | polish; Slint scrolls fine |
| This PC (drives with how full each is) | ✅ | 1.0.3: the Home page (cards with bars and free space, your folders above) |

## Dropped

| Python app | Why |
|---|---|
| Shortcut schemes (Explorer/macOS) | one scheme, Explorer's, plus the palette |
| Win+E by keyboard hook | the registry entry does it without a hook running all the time |
| Tints for copied items | a copy changes nothing where the items are |
| Status bar toggles (icon slider, storage bar, view buttons each on/off) | fewer switches; the defaults stay |
