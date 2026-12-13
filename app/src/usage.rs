//! Disk usage map (View ▸ Disk usage): a folder's items as tiles sized by how much space each
//! takes, the biggest first (a squarified treemap). A folder's tile opens its own map; Up goes
//! to the map one folder up. The place is "::usage:" + the folder. Folder sizes come from
//! Everything when it runs (indexed: instant); otherwise each folder is walked on the listing's
//! thread, for at most WALK_FOR (the map then says it's partial). Nothing runs unless the map
//! is opened.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use burrow_core::listing;
use burrow_core::walk::join;

pub const PREFIX: &str = "::usage:";
/// How long folders are walked when Everything can't say (a whole drive could take minutes).
const WALK_FOR: Duration = Duration::from_secs(15);
/// Tiles drawn at most; the rest share one.
const MAX_TILES: usize = 120;

pub fn of_place(path: &str) -> Option<&str> {
    path.strip_prefix(PREFIX).filter(|r| !r.is_empty())
}

pub fn place(folder: &str) -> String {
    format!("{PREFIX}{folder}")
}

/// Up from a map: the map one folder up; from a drive's, the drive itself.
pub fn up_of(path: &str) -> Option<String> {
    let folder = of_place(path)?;
    Some(match crate::folder::parent(folder) {
        Some(p) => place(&p),
        None => folder.to_string(),
    })
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub folder: String,
    pub items: Vec<Item>,
    pub total: u64,
    /// some folder sizes are short (the walk ran out of time, or a folder couldn't be read)
    pub partial: bool,
    pub from_everything: bool,
}

/// The folder's items with their sizes, biggest first. Touches the disk: on a thread.
pub fn read(folder: &str, show_hidden: bool) -> Result<Data, String> {
    let list = listing::list_dir(folder, show_hidden).map_err(|e| format!("{e:?}"))?;
    let mut items: Vec<Item> =
        list.into_iter().map(|i| Item { path: join(folder, &i.name), size: if i.is_dir() { 0 } else { i.size }, is_dir: i.is_dir(), name: i.name }).collect();
    let mut partial = false;
    let mut from_everything = false;
    if items.iter().any(|i| i.is_dir) {
        // Everything's sizes where it has them; the folders it doesn't know are walked
        let sizes = everything_sizes(folder).unwrap_or_default();
        from_everything = !sizes.is_empty();
        let mut unknown = vec![];
        for (n, i) in items.iter_mut().enumerate().filter(|(_, i)| i.is_dir) {
            match sizes.get(&crate::dirsizes::norm(&i.path)) {
                Some(&size) => i.size = size,
                None => unknown.push(n),
            }
        }
        if !unknown.is_empty() {
            let mut walk: Vec<Item> = unknown.iter().map(|&n| items[n].clone()).collect();
            partial = walk_sizes(&mut walk, show_hidden);
            for (&n, w) in unknown.iter().zip(walk) {
                items[n].size = w.size;
            }
        }
    }
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let total = items.iter().map(|i| i.size).sum();
    Ok(Data { folder: folder.to_string(), items, total, partial, from_everything })
}

/// Everything's sizes of the folders right inside (None if it isn't running or doesn't index
/// folder sizes).
fn everything_sizes(folder: &str) -> Option<std::collections::HashMap<String, u64>> {
    use crate::everything as ev;
    if !ev::running() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    ev::query(ev::subfolders(folder), ev::REQUEST_FULL_PATH | ev::REQUEST_SIZE, u32::MAX, move |found| {
        let _ = tx.send(found);
    });
    let found = rx.recv_timeout(Duration::from_secs(5)).ok()??;
    // a folder without a size (not indexed, or excluded) is left for the walk
    Some(found.into_iter().filter(|f| f.is_dir).filter_map(|f| f.size.map(|n| (crate::dirsizes::norm(&f.path), n))).collect())
}

/// Each folder walked for the size of its files, all within WALK_FOR. True if cut short.
fn walk_sizes(items: &mut [Item], show_hidden: bool) -> bool {
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    {
        let (cancel, done) = (cancel.clone(), done.clone());
        std::thread::spawn(move || {
            let step = Duration::from_millis(100);
            let mut waited = Duration::ZERO;
            while waited < WALK_FOR && !done.load(Ordering::Relaxed) {
                std::thread::sleep(step);
                waited += step;
            }
            cancel.store(true, Ordering::Relaxed);
        });
    }
    for i in items.iter_mut().filter(|i| i.is_dir) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let sum = AtomicU64::new(0);
        burrow_core::walk::run(&i.path, 4, show_hidden, &cancel, |_, entries| {
            let n: u64 = entries.iter().filter(|e| !e.is_dir()).map(|e| e.size).sum();
            sum.fetch_add(n, Ordering::Relaxed);
        });
        i.size = sum.into_inner();
    }
    let cut = cancel.load(Ordering::Relaxed);
    done.store(true, Ordering::Relaxed);
    cut
}

// ----- the treemap

/// A tile: where (x, y, w, h in the area's units) and which item (None: the smaller ones, shared).
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub index: Option<usize>,
}

/// Squarified treemap (Bruls, Huizing, van Wijk) of `sizes` (biggest first) in a w × h area.
pub fn squarify(sizes: &[(Option<usize>, f64)], w: f32, h: f32) -> Vec<Tile> {
    let total: f64 = sizes.iter().map(|s| s.1).sum();
    let mut out = vec![];
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return out;
    }
    let scale = (w as f64 * h as f64) / total;
    let areas: Vec<(Option<usize>, f64)> = sizes.iter().map(|&(i, s)| (i, s * scale)).filter(|s| s.1 > 0.0).collect();
    let (mut x, mut y, mut w, mut h) = (0.0f64, 0.0f64, w as f64, h as f64);
    let mut i = 0;
    while i < areas.len() {
        let side = w.min(h);
        // grow the row while it makes its worst tile squarer
        let mut end = i + 1;
        let worst = |row: &[(Option<usize>, f64)]| {
            let s: f64 = row.iter().map(|r| r.1).sum();
            let (mx, mn) = row.iter().fold((0.0f64, f64::MAX), |(a, b), r| (a.max(r.1), b.min(r.1)));
            ((side * side * mx) / (s * s)).max((s * s) / (side * side * mn))
        };
        while end < areas.len() && worst(&areas[i..end + 1]) <= worst(&areas[i..end]) {
            end += 1;
        }
        let row = &areas[i..end];
        let s: f64 = row.iter().map(|r| r.1).sum();
        if w >= h {
            // a column on the left
            let cw = s / h;
            let mut cy = y;
            for r in row {
                let rh = r.1 / cw;
                out.push(Tile { x: x as f32, y: cy as f32, w: cw as f32, h: rh as f32, index: r.0 });
                cy += rh;
            }
            x += cw;
            w -= cw;
        } else {
            // a row on top
            let rh = s / w;
            let mut cx = x;
            for r in row {
                let rw = r.1 / rh;
                out.push(Tile { x: cx as f32, y: y as f32, w: rw as f32, h: rh as f32, index: r.0 });
                cx += rw;
            }
            y += rh;
            h -= rh;
        }
        i = end;
    }
    out
}

/// The tiles for the map's items: the biggest MAX_TILES, the rest as one.
pub fn tiles(d: &Data, w: f32, h: f32) -> Vec<Tile> {
    let mut sizes: Vec<(Option<usize>, f64)> = d.items.iter().enumerate().take(MAX_TILES).filter(|(_, i)| i.size > 0).map(|(n, i)| (Some(n), i.size as f64)).collect();
    let rest: u64 = d.items.iter().skip(MAX_TILES).map(|i| i.size).sum();
    if rest > 0 {
        sizes.push((None, rest as f64));
    }
    squarify(&sizes, w, h)
}

// ----- shown

thread_local! {
    static SHOWN: RefCell<Option<Data>> = const { RefCell::new(None) };
}

use slint::{ModelRc, VecModel};

use crate::{MainWindow, UsageTile};

/// A folder's map arrived (window thread).
pub fn show(ui: &MainWindow, d: Data) {
    let total = crate::folder::human_size(d.total);
    let note = if d.partial {
        " · counting stopped after 15 s, so some sizes are short (Everything gives exact sizes at once)"
    } else if d.from_everything {
        " · sizes from Everything"
    } else {
        ""
    };
    ui.set_usage_title(format!("{}  ·  {total}{note}", crate::folder::display_name(&d.folder)).into());
    SHOWN.with(|s| *s.borrow_mut() = Some(d));
    // laid out now, at the last size the page had (it lays them out again when it shows)
    let (w, h) = (ui.get_usage_w(), ui.get_usage_h());
    let (w, h) = if w > 0.0 && h > 0.0 { (w, h) } else { (800.0, 500.0) };
    relayout(ui, w, h);
}

/// The map's area changed size (or a new map came): its tiles again.
pub fn relayout(ui: &MainWindow, w: f32, h: f32) {
    SHOWN.with(|s| {
        let s = s.borrow();
        let Some(d) = s.as_ref() else { return };
        let v: Vec<UsageTile> = tiles(d, w, h)
            .into_iter()
            .enumerate()
            .map(|(n, t)| {
                let item = t.index.and_then(|i| d.items.get(i));
                let pct = |b: u64| if d.total > 0 { b as f64 * 100.0 / d.total as f64 } else { 0.0 };
                let (label, size, path, is_dir) = match item {
                    Some(i) => (i.name.clone(), i.size, i.path.clone(), i.is_dir),
                    None => {
                        let rest: Vec<&Item> = d.items.iter().skip(MAX_TILES).collect();
                        (format!("{} smaller items", rest.len()), rest.iter().map(|i| i.size).sum(), String::new(), false)
                    }
                };
                UsageTile {
                    x: t.x,
                    y: t.y,
                    w: t.w,
                    h: t.h,
                    label: label.into(),
                    detail: format!("{} · {:.0}%", crate::folder::human_size(size), pct(size)).into(),
                    path: path.into(),
                    is_dir,
                    hue: (n % 6) as i32,
                }
            })
            .collect();
        ui.set_usage_tiles(ModelRc::new(VecModel::from(v)));
    })
}

/// For the probe: the tiles' names, biggest first.
pub fn probe_lines(ui: &MainWindow) -> String {
    use slint::Model;
    let names: Vec<String> = ui.get_usage_tiles().iter().map(|t| t.label.to_string()).collect();
    format!("usage={}\n", names.join("|"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        assert_eq!(of_place("::usage:C:\\x"), Some("C:\\x"));
        assert_eq!(up_of("::usage:C:\\x\\y").as_deref(), Some("::usage:C:\\x"));
        assert_eq!(up_of("::usage:C:\\").as_deref(), Some("C:\\"));
    }

    #[test]
    fn tiles_fill_the_area() {
        let sizes: Vec<(Option<usize>, f64)> = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0].iter().enumerate().map(|(i, &s)| (Some(i), s)).collect();
        let t = squarify(&sizes, 600.0, 400.0);
        assert_eq!(t.len(), 7);
        let area: f32 = t.iter().map(|t| t.w * t.h).sum();
        assert!((area - 240_000.0).abs() < 1.0, "{area}");
        for x in &t {
            assert!(x.x >= -0.01 && x.y >= -0.01 && x.x + x.w <= 600.01 && x.y + x.h <= 400.01, "{x:?}");
        }
        // each tile's area follows its size
        assert!((t[0].w * t[0].h - 6.0 / 24.0 * 240_000.0).abs() < 1.0);
        assert!(squarify(&[], 10.0, 10.0).is_empty());
        assert!(squarify(&[(Some(0), 0.0)], 10.0, 10.0).is_empty());
    }
}
