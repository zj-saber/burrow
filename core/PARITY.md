# Rust port: parity with the Python app (as of part 8.16, 2026-12-09)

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
| **Drives appear and go as they're plugged in** (devwatch) | ❌ | WM_DEVICECHANGE, no polling. Small. |
| **Eject** a USB stick or card (sidebar) | ❌ | needs devwatch first. Small. |
| Address bar: crumbs, typed paths, %VARS%, completions | ✅ | |
| Details, Thumbnails, River, Columns views | ✅ | |
| Per-folder layout (shared or own), sort, columns | ✅ | |
| Type to filter, search (Everything or own) | ✅ | |
| Folder sizes (Everything, own walker) | ✅ | |
| Copy, cut, paste, drag and drop, TeraCopy | ✅ | |
| Cut items drawn faded | ✅ | Python also tints *copied* items; left out (noise) |
| Delete (Recycle Bin, permanent), confirm | ✅ | |
| **Why a delete failed** (whyfail: which program has it open) | ❌ | Restart Manager. Medium. Worth it: the commonest failure. |
| Rename in place, new folder or file | ✅ | |
| Undo (Ctrl+Z) | ✅ | **new**: Python has none |
| Extract here / to folder, add to archive | ✅ | |
| Right-click menu (Burrow's own, short) | ✅ | |
| Menu bar, ☰, command bar, shortcuts | ✅ | |
| Command palette | ✅ | **new** |
| Preview pane: pictures, details | ✅ | |
| **Preview of text files** (pane and Space) | ❌ | plain text first; syntax colors after 9. Small. |
| Space: big look (Quick Look) | 🟡 | pictures and icons; text with the line above |
| **Settings** that matter day to day | 🟡 | palette has 3 switches. Needs: theme (light/dark/system), confirm delete, TeraCopy on/path, new tab folder, date format. Add to the palette's Settings, no window (see below). |
| Updates from GitHub | ✅ | nightlies; the stable channel at 9 |
| Windows integration: open folders, Win+E | ✅ | same registry entries as Python's |
| Light/dark from Windows | ✅ | |
| **Moving Python users over** | ❌ | the Python updater must be able to install the Rust build (asset name, a settings folder both read). Must-have for 9. |

## After 9: the ideas list, in order

| Python app | Rust | Notes |
|---|---|---|
| Syntax colors in text previews | ❌ | |
| PDF, Office, EPUB, RAW, video/audio previews | ❌ | each loaded only when used |
| Zoomable photo/PDF viewer | ❌ | |
| Archive contents in the preview | ❌ | |
| Split panes, several windows | ❌ | |
| View presets, Save view | ❌ | per-folder layout covers most of it |
| Tools: bulk rename, duplicates, compare & sync, folderize | ❌ | each its own window, loaded when opened |
| Folder colors (Explorer's), color tags | ❌ | |
| Sidebar: tags section, custom order, hide sections | 🟡 | cloud/network can be hidden in settings.json |
| Run in the background (tray), start with Windows | ❌ | |
| Quick Access mirror, network keep-alive | ❌ | |
| Window material (Mica/Acrylic), themes, text size, roomy rows | ❌ | polish |
| Smooth wheel scrolling (glide) | ❌ | polish; Slint scrolls fine |

## Dropped

| Python app | Why |
|---|---|
| A Settings *window* | the palette finds every setting by name, faster, with nothing to lay out or load |
| Shortcut schemes (Explorer/macOS) | one scheme, Explorer's, plus the palette |
| Win+E by keyboard hook | the registry entry does it without a hook running all the time |
| Tints for copied items | a copy changes nothing where the items are |
| Status bar toggles (icon slider, storage bar, view buttons each on/off) | fewer switches; the defaults stay |
