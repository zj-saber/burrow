//! Thumbnails and River (part 8.9), and the icon size slider. Both are other drawings of the
//! tab's own list (the same rows, selection, filter and search), as in the Python app:
//! - Thumbnails: a grid of pictures with the names under them;
//! - River: photos at one height, each as wide as its picture, in rows that fill the width
//!   exactly (nothing cropped); the shapes come from the files' headers before any picture
//!   is made.
//! Where every tile goes is worked out here; only the tiles on screen (and a little around
//! them) are handed to the window, so a folder of 100,000 photos scrolls like a small one.

use std::cell::RefCell;

use super::*;
use crate::shell::IconSize;
use crate::{imgsize, thumbs};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    #[default]
    List,
    Thumbs,
    River,
    Columns,
}

impl Mode {
    pub fn from_index(i: i32) -> Mode {
        match i {
            1 => Mode::Thumbs,
            2 => Mode::River,
            3 => Mode::Columns,
            _ => Mode::List,
        }
    }
    pub fn index(self) -> i32 {
        self as i32
    }
    /// Thumbnails or River: tiles, not rows.
    pub fn tiled(self) -> bool {
        matches!(self, Mode::Thumbs | Mode::River)
    }
    /// As settings.json says it ("view_mode", shared with the Python app).
    pub fn name(self) -> &'static str {
        match self {
            Mode::List => "list",
            Mode::Thumbs => "thumbs",
            Mode::River => "river",
            Mode::Columns => "columns",
        }
    }
    pub fn from_name(s: &str) -> Mode {
        match s {
            "thumbs" => Mode::Thumbs,
            "river" => Mode::River,
            "columns" => Mode::Columns,
            _ => Mode::List,
        }
    }
}

pub struct Grid {
    pub mode: Mode,
    pub icon_px: i32,
    pub tiles: Rc<VecModel<TileData>>,
    /// the groups' headings on screen
    pub heads: Rc<VecModel<TileHead>>,
    /// the width laid out for
    width: f32,
    generation: i32,
    relayout: Timer,
    shapes: u64,
}

impl Grid {
    pub fn new(mode: Mode, icon_px: i32) -> Grid {
        Grid { mode, icon_px, ..Grid::default() }
    }
}

impl Default for Grid {
    fn default() -> Self {
        Grid { mode: Mode::List, icon_px: 16, tiles: Rc::new(VecModel::default()), heads: Rc::new(VecModel::default()), width: 0.0, generation: 0, relayout: Timer::default(), shapes: 0 }
    }
}

thread_local! {
    /// where each row of the list is drawn as a tile: x, y, w, h (in order: rows top to bottom)
    static RECTS: RefCell<Vec<[f32; 4]>> = const { RefCell::new(Vec::new()) };
    /// where each group's heading is (its top), in order
    static HEADS: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    /// pictures' shapes (width / height) by path, from their headers or thumbnails
    static ASPECTS: RefCell<HashMap<String, f32>> = RefCell::new(HashMap::new());
}

const SP: f32 = 4.0;
/// How tall a group's heading is among the tiles.
const HEAD_H: f32 = 32.0;

/// Thumbnails: the picture's square; River: the rows' usual height. Both grow with the slider.
pub fn pic_side(mode: Mode, px: i32) -> f32 {
    match mode {
        Mode::River => (120 + (px - 16) * 4) as f32,
        _ => (96 + (px - 16) * 8 / 3) as f32,
    }
}

/// Thumbnails: tiles in a grid, as many across as fit.
pub fn layout_thumbs(n: usize, width: f32, side: f32) -> (Vec<[f32; 4]>, f32) {
    let (tw, th) = (side + 16.0, side + 32.0);
    let cols = (((width - SP) / (tw + SP)).floor() as usize).max(1);
    let rects = (0..n).map(|i| [SP + (i % cols) as f32 * (tw + SP), SP + (i / cols) as f32 * (th + SP), tw, th]).collect();
    (rects, SP + n.div_ceil(cols) as f32 * (th + SP))
}

/// River: the pictures split into rows, each row scaled to fill the width exactly (its height
/// changes a little; nothing is cropped). The last row keeps the usual height.
pub fn layout_river(aspects: &[f32], width: f32, base: f32) -> (Vec<[f32; 4]>, f32) {
    let avail = width - 2.0;
    let mut rects = vec![[0.0; 4]; aspects.len()];
    let mut y = SP;
    let mut place = |items: &[(usize, f32)], total: f32, last: bool, y: &mut f32| {
        let free = avail - SP * (items.len() as f32 + 1.0);
        let mut scale = if total > 0.0 { free / total } else { 1.0 };
        if last && scale > 1.0 {
            scale = 1.0; // a short last row isn't blown up
        }
        let h = (base * scale).floor().max(24.0);
        let mut widths: Vec<f32> = items.iter().map(|&(_, w)| (w * scale).floor().max(12.0)).collect();
        if !last || scale < 1.0 {
            let sum: f32 = widths.iter().sum();
            if let Some(l) = widths.last_mut() {
                *l += (free - sum - 1.0).max(0.0); // round-off goes to the last one
            }
        }
        let mut x = SP;
        for (&(i, _), w) in items.iter().zip(widths) {
            rects[i] = [x, *y, w, h];
            x += w + SP;
        }
        *y += h + SP;
    };
    let (mut row, mut row_w) = (Vec::new(), 0.0);
    for (i, &a) in aspects.iter().enumerate() {
        let w = (base * a).max(base / 2.0);
        row.push((i, w));
        row_w += w;
        if row_w + SP * (row.len() as f32 + 1.0) >= avail {
            place(&row, row_w, false, &mut y);
            row.clear();
            row_w = 0.0;
        }
    }
    if !row.is_empty() {
        place(&row, row_w, true, &mut y);
    }
    (rects, y)
}

/// Lays out each group (`starts`: its first item) under a heading: every tile, the whole
/// height, and the headings' tops. `lay` lays out a range of items from the top.
pub fn layout_groups(n: usize, starts: &[usize], lay: impl Fn(std::ops::Range<usize>) -> (Vec<[f32; 4]>, f32)) -> (Vec<[f32; 4]>, f32, Vec<f32>) {
    if starts.is_empty() {
        let (rects, h) = lay(0..n);
        return (rects, h, vec![]);
    }
    let (mut rects, mut y, mut tops) = (Vec::with_capacity(n), 0.0, vec![]);
    for (k, &start) in starts.iter().enumerate() {
        tops.push(y);
        y += HEAD_H;
        let (part, h) = lay(start..starts.get(k + 1).copied().unwrap_or(n));
        rects.extend(part.into_iter().map(|t| [t[0], t[1] + y, t[2], t[3]]));
        y += h;
    }
    (rects, y, tops)
}

fn thumb_key(s: &State, e: &Entry) -> thumbs::Key {
    thumbs::key(e.path(&s.folder), e.mtime)
}

/// A picture's shape (a guess until its header or thumbnail says).
fn aspect_of(s: &State, e: &Entry) -> f32 {
    if e.is_dir {
        return 1.0;
    }
    let path = e.path(&s.folder);
    let a = ASPECTS.with(|a| a.borrow().get(&path).copied()).or_else(|| thumbs::aspect(&thumbs::key(path, e.mtime)));
    a.unwrap_or(1.5).clamp(0.4, 3.0)
}

/// Works out where every tile goes (after the rows, the width or the size changed).
pub fn layout(s: &mut State, ui: &MainWindow) {
    if !s.grid.mode.tiled() {
        RECTS.with(|r| r.borrow_mut().clear());
        if s.grid.tiles.row_count() > 0 {
            s.grid.tiles.set_vec(vec![]);
            s.grid.heads.set_vec(vec![]);
        }
        return;
    }
    let width = ui.get_grid_vw();
    if width < 50.0 {
        return; // not laid out yet: grid-changed comes once it is
    }
    s.grid.width = width;
    let side = pic_side(s.grid.mode, s.grid.icon_px);
    let starts: Vec<usize> = s.rows.heads().iter().map(|h| h.row).collect();
    let (rects, h, tops) = if s.grid.mode == Mode::River {
        let aspects: Vec<f32> = s.view.iter().map(|&i| aspect_of(s, &s.entries[i])).collect();
        layout_groups(aspects.len(), &starts, |r| layout_river(&aspects[r], width, side))
    } else {
        layout_groups(s.view.len(), &starts, |r| layout_thumbs(r.len(), width, side))
    };
    HEADS.with(|h| *h.borrow_mut() = tops);
    RECTS.with(|r| *r.borrow_mut() = rects);
    ui.set_grid_h(h);
    ui.set_pic_side(side);
    s.grid.generation += 1;
    ui.set_layout_gen(s.grid.generation);
    tiles(s, ui);
}

/// Lays out again, keeping the tile at the top where it was on screen.
fn relayout_keeping(s: &mut State, ui: &MainWindow) {
    let top = -ui.get_grid_y();
    let first = RECTS.with(|r| {
        let r = r.borrow();
        let i = r.partition_point(|t| t[1] + t[3] < top);
        r.get(i).map(|t| (i, t[1] - top))
    });
    layout(s, ui);
    if let Some((i, off)) = first {
        if let Some(t) = RECTS.with(|r| r.borrow().get(i).copied()) {
            ui.set_grid_y(-(t[1] - off).max(0.0));
            tiles(s, ui);
        }
    }
}

/// Hands the window the tiles on screen (and half a screen around them), asking for their
/// pictures, the ones nearest the top first.
pub fn tiles(s: &mut State, ui: &MainWindow) {
    if !s.grid.mode.tiled() {
        return;
    }
    let top = -ui.get_grid_y();
    let vh = ui.get_grid_vh().max(200.0);
    let (lo, hi) = (top - vh * 0.5, top + vh * 1.5);
    let shown: Vec<(usize, [f32; 4])> = RECTS.with(|r| {
        let r = r.borrow();
        let first = r.partition_point(|t| t[1] + t[3] < lo);
        r[first..].iter().enumerate().take_while(|(_, t)| t[1] <= hi).map(|(k, t)| (first + k, *t)).collect()
    });
    // the newest request is made first: ask from the bottom up
    let mut pictures: Vec<Option<slint::Image>> = vec![None; shown.len()];
    for (k, &(row, _)) in shown.iter().enumerate().rev() {
        let Some(&i) = s.view.get(row) else { continue };
        let e = &s.entries[i];
        if !e.is_dir {
            pictures[k] = thumbs::get(&thumb_key(s, e));
        }
    }
    let mut out = Vec::with_capacity(shown.len());
    for ((row, t), pic) in shown.into_iter().zip(pictures) {
        let Some(&i) = s.view.get(row) else { continue };
        let icon = if pic.is_none() {
            let (e, here) = (s.entries[i].clone(), s.folder.clone());
            crate::entry_image(s, &here, &e, IconSize::Jumbo)
        } else {
            slint::Image::default()
        };
        let e = &s.entries[i];
        out.push(TileData {
            index: row as i32,
            x: t[0],
            y: t[1],
            w: t[2],
            h: t[3],
            name: e.name.as_str().into(),
            icon,
            has_thumb: pic.is_some(),
            thumb: pic.unwrap_or_default(),
            is_dir: e.is_dir,
            selected: s.sel.is_selected(row),
        });
    }
    keep_in_step(&s.grid.tiles, out);
    let heads: Vec<TileHead> = HEADS.with(|h| {
        let h = h.borrow();
        let first = h.partition_point(|&y| y + HEAD_H < lo);
        let heads = s.rows.heads();
        h[first..].iter().zip(heads.get(first..).unwrap_or_default()).take_while(|(y, _)| **y <= hi).map(|(&y, g)| TileHead { y, title: (&*g.title).into(), count: folder::thousands(g.count).into() }).collect()
    });
    keep_in_step(&s.grid.heads, heads);
}

/// Makes the model hold `out`, changed in place: the window keeps the elements it has.
fn keep_in_step<T: Clone + 'static>(model: &VecModel<T>, out: Vec<T>) {
    let old = model.row_count();
    for (k, t) in out.iter().enumerate() {
        if k < old {
            model.set_row_data(k, t.clone());
        } else {
            model.push(t.clone());
        }
    }
    for k in (out.len()..old).rev() {
        model.remove(k);
    }
}

/// The tile at a point (scrolled-area coordinates), or -1.
pub fn tile_at(x: f32, y: f32) -> i32 {
    RECTS.with(|r| {
        let r = r.borrow();
        let first = r.partition_point(|t| t[1] + t[3] < y);
        r[first..]
            .iter()
            .take_while(|t| t[1] <= y)
            .position(|t| x >= t[0] && x < t[0] + t[2] && y >= t[1] && y < t[1] + t[3])
            .map(|k| (first + k) as i32)
            .unwrap_or(-1)
    })
}

pub fn tile_rect(i: i32) -> TileRect {
    let t = RECTS.with(|r| r.borrow().get(i.max(0) as usize).copied()).unwrap_or_default();
    // right under a heading: scrolled to, it comes into view too
    let head = HEADS.with(|h| h.borrow().iter().copied().find(|y| (t[1] - y - HEAD_H - SP).abs() < 0.5));
    TileRect { x: t[0], y: t[1], w: t[2], h: t[3], top: head.unwrap_or(t[1]) }
}

/// The drag box crosses these tiles.
pub fn box_rect(x0: f32, y0: f32, x1: f32, y1: f32) {
    with(|s, ui| {
        let hit: Vec<usize> = RECTS.with(|r| {
            let r = r.borrow();
            let first = r.partition_point(|t| t[1] + t[3] < y0);
            r[first..]
                .iter()
                .enumerate()
                .take_while(|(_, t)| t[1] <= y1)
                .filter(|(_, t)| t[0] < x1 && t[0] + t[2] > x0)
                .map(|(k, _)| first + k)
                .collect()
        });
        s.sel.box_items(hit.into_iter());
        sync_selection(s, ui);
    })
}

/// The tile above or below `cur` (the nearest across), or `cur` at the top or bottom.
fn vertical(r: &[[f32; 4]], cur: usize, down: bool) -> usize {
    let c = r[cur];
    let cx = c[0] + c[2] / 2.0;
    let next_y = if down {
        r[cur..].iter().map(|t| t[1]).find(|&y| y > c[1] + 0.5)
    } else {
        r[..cur].iter().rev().map(|t| t[1]).find(|&y| y < c[1] - 0.5)
    };
    let Some(ny) = next_y else { return cur };
    let near = |t: &[f32; 4]| ((t[0] + t[2] / 2.0) - cx).abs();
    (0..r.len()).filter(|&i| (r[i][1] - ny).abs() < 0.5).min_by(|&a, &b| near(&r[a]).total_cmp(&near(&r[b]))).unwrap_or(cur)
}

/// Where a key moves the current tile to.
pub fn target(r: &[[f32; 4]], cur: usize, key: &str, page: f32) -> usize {
    let n = r.len();
    let last = n - 1;
    match key {
        "\u{F702}" => cur.saturating_sub(1),
        "\u{F703}" => (cur + 1).min(last),
        "\u{F700}" => vertical(r, cur, false),
        "\u{F701}" => vertical(r, cur, true),
        "\u{F729}" => 0,
        "\u{F72B}" => last,
        "\u{F72C}" | "\u{F72D}" => {
            let down = key == "\u{F72D}";
            let mut i = cur;
            loop {
                let j = vertical(r, i, down);
                if j == i || (r[j][1] - r[cur][1]).abs() > page {
                    return i;
                }
                i = j;
            }
        }
        _ => cur,
    }
}

/// Arrows, Home, End, PageUp/Down among the tiles.
pub fn key(k: SharedString, ctrl: bool, shift: bool) {
    with(|s, ui| {
        let n = s.view.len();
        if n == 0 {
            return;
        }
        let cur = usize::try_from(ui.get_current()).unwrap_or(0).min(n - 1);
        let page = ui.get_grid_vh() - 40.0;
        let Some(t) = RECTS.with(|r| {
            let r = r.borrow();
            (r.len() == n).then(|| target(&r, cur, k.as_str(), page))
        }) else {
            return;
        };
        ui.set_current(t as i32);
        s.sel.moved(t, ctrl, shift);
        ui.invoke_show_row(t as i32);
        sync_selection(s, ui);
    })
}

/// Scrolled or resized.
pub fn changed() {
    with(|s, ui| {
        if !s.grid.mode.tiled() {
            return;
        }
        if (ui.get_grid_vw() - s.grid.width).abs() > 0.5 {
            relayout_keeping(s, ui);
        } else {
            tiles(s, ui);
        }
    })
}

/// List, Thumbnails or River for this tab; new tabs open the same way.
pub fn set_mode(m: Mode) {
    with(|s, ui| {
        if s.grid.mode == m {
            return;
        }
        let was = s.grid.mode;
        s.grid.mode = m;
        ui.set_view_mode(m.index());
        if (was == Mode::Columns) != (m == Mode::Columns) && (!s.layout.sort.folders_first || s.layout.sort.group != Default::default()) {
            // Columns view keeps folders first and has no groups; the others sort as the layout says
            let keep = crate::keep_now(s, ui);
            let how = crate::layout::sort_now(s);
            crate::folder::sort(&mut s.entries, how);
            let current = ui.get_current();
            crate::show(s, ui, &keep, current);
        }
        crate::layout::show_cols(s, ui);
        if s.settings.set("view_mode", m.name()) {
            save_soon(s);
        }
        if m == Mode::River {
            read_shapes(s);
        }
        layout(s, ui);
        crate::columns::update(s, ui);
        ui.set_grid_y(0.0);
        tiles(s, ui);
        ui.invoke_show_row(ui.get_current());
        probe(s, ui);
    })
}

/// The slider: icons in the list, pictures in Thumbnails and River (16 to 64 px, for every tab).
pub fn set_icon_size(px: i32) {
    with(|s, ui| {
        let px = px.clamp(16, 64);
        if px == s.grid.icon_px {
            return;
        }
        let before = IconSize::for_px(s.grid.icon_px);
        s.grid.icon_px = px;
        ui.set_icon_size(px as f32);
        if s.settings.set("icon_size", px as i64) {
            save_soon(s);
        }
        if !s.grid.mode.tiled() {
            if IconSize::for_px(px) != before {
                let keep = keep_now(s, ui);
                let current = ui.get_current();
                let y = ui.get_list_y();
                show(s, ui, &keep, current); // the rows' icons, at the new size
                ui.set_list_y(y);
            }
            ui.invoke_show_row(ui.get_current());
        } else {
            relayout_keeping(s, ui);
        }
        probe(s, ui);
    })
}

/// Ctrl+wheel: the slider by 4 px a notch.
pub fn wheel(step: i32) {
    let (on, px) = with(|s, _| (s.settings.bool("ctrl_wheel_icon_size", true), s.grid.icon_px));
    if on {
        set_icon_size(px + 4 * step);
    }
}

/// Pictures arrived: shown; in River, a picture whose shape was guessed takes its true one.
pub fn arrived() {
    with(|s, ui| {
        if !s.grid.mode.tiled() {
            crate::columns::arrived(s, ui);
            return;
        }
        let mut learned = false;
        if s.grid.mode == Mode::River {
            for k in 0..s.grid.tiles.row_count() {
                let Some(t) = s.grid.tiles.row_data(k) else { continue };
                let Some(&i) = s.view.get(t.index as usize) else { continue };
                let e = &s.entries[i];
                if e.is_dir {
                    continue;
                }
                let path = e.path(&s.folder);
                if ASPECTS.with(|a| a.borrow().contains_key(&path)) {
                    continue;
                }
                if let Some(a) = thumbs::aspect(&thumbs::key(path.clone(), e.mtime)) {
                    ASPECTS.with(|x| x.borrow_mut().insert(path, a));
                    learned = true;
                }
            }
        }
        if learned {
            s.grid.relayout.start(TimerMode::SingleShot, Duration::from_millis(120), || with(relayout_keeping));
        }
        tiles(s, ui);
        probe(s, ui);
    })
}

/// River: every picture's shape from its header (a few KB each, on a thread), then one layout.
pub fn read_shapes(s: &mut State) {
    if s.grid.mode != Mode::River || s.folder.is_empty() || shell::is_remote(&s.folder) {
        return;
    }
    let todo: Vec<String> = ASPECTS.with(|a| {
        let a = a.borrow();
        s.entries
            .iter()
            .filter(|e| !e.is_dir && !e.cloud && imgsize::readable(&e.ext))
            .map(|e| e.path(&s.folder))
            .filter(|p| !a.contains_key(p))
            .take(5000)
            .collect()
    });
    if todo.is_empty() {
        return;
    }
    s.grid.shapes += 1;
    let token = s.grid.shapes;
    std::thread::spawn(move || {
        let found: Vec<(String, f32)> = todo.into_iter().filter_map(|p| imgsize::aspect(&p).map(|a| (p, a))).collect();
        let _ = slint::invoke_from_event_loop(move || {
            ASPECTS.with(|a| a.borrow_mut().extend(found));
            with(|s, ui| {
                if s.grid.shapes == token && s.grid.mode == Mode::River {
                    relayout_keeping(s, ui);
                    probe(s, ui);
                }
            })
        });
    });
}

/// For the probe.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let tiles: Vec<TileData> = s.grid.tiles.iter().collect();
    let rects: Vec<String> = tiles.iter().take(8).map(|t| format!("{}:{},{},{},{}", t.name, t.x as i32, t.y as i32, t.w as i32, t.h as i32)).collect();
    format!(
        "view={}\nicon_px={}\ntiles={}\ntile_rects={}\nthumbs_shown={}\ngrid_h={}\n",
        s.grid.mode.name(),
        s.grid.icon_px,
        tiles.len(),
        rects.join("|"),
        tiles.iter().filter(|t| t.has_thumb).count(),
        ui.get_grid_h() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_fill_rows() {
        let (r, h) = layout_thumbs(5, 300.0, 96.0); // tiles 112 wide: 2 across
        assert_eq!(r[1][0], SP + 112.0 + SP);
        assert_eq!(r[2], [SP, SP + 128.0 + SP, 112.0, 128.0]);
        assert_eq!(h, SP + 3.0 * (128.0 + SP));
    }

    #[test]
    fn groups_start_under_their_headings() {
        let lay = |r: std::ops::Range<usize>| layout_thumbs(r.len(), 300.0, 96.0); // 2 across, 128 high
        let (r, h, tops) = layout_groups(4, &[0, 3], lay);
        let two_rows = SP + 2.0 * (128.0 + SP);
        assert_eq!(tops, [0.0, HEAD_H + two_rows]);
        assert_eq!(r[3], [SP, tops[1] + HEAD_H + SP, 112.0, 128.0]);
        assert_eq!(h, tops[1] + HEAD_H + SP + 128.0 + SP);
        assert_eq!(target(&r, 2, "\u{F701}", 1000.0), 3); // down: into the next group
        assert_eq!(layout_groups(3, &[], lay).0, layout_thumbs(3, 300.0, 96.0).0);
    }

    #[test]
    fn river_rows_fill_the_width() {
        let aspects = [1.5, 1.0, 0.75, 2.0, 1.5, 1.0, 1.0];
        let (r, _) = layout_river(&aspects, 600.0, 120.0);
        // the first row ends at the right edge exactly; its pictures share one height
        let row: Vec<&[f32; 4]> = r.iter().filter(|t| t[1] == r[0][1]).collect();
        let right = row.last().map(|t| t[0] + t[2]).unwrap();
        assert!((right - (600.0 - 2.0 - SP - 1.0)).abs() <= 1.0, "{right}");
        assert!(row.iter().all(|t| t[3] == r[0][3]));
        // each keeps its shape (within rounding)
        assert!((r[0][2] / r[0][3] - 1.5).abs() < 0.05);
        // the last row isn't stretched beyond the usual height
        assert!(r.last().unwrap()[3] <= 120.0);
    }

    #[test]
    fn keys_move_across_rows() {
        let (r, _) = layout_thumbs(7, 400.0, 96.0); // 3 across
        assert_eq!(target(&r, 1, "\u{F701}", 1000.0), 4); // down: under it
        assert_eq!(target(&r, 4, "\u{F700}", 1000.0), 1);
        assert_eq!(target(&r, 5, "\u{F701}", 1000.0), 6); // the last row: the nearest one there
        assert_eq!(target(&r, 0, "\u{F72B}", 1000.0), 6);
        assert_eq!(target(&r, 0, "\u{F703}", 1000.0), 1);
        assert_eq!(target(&r, 0, "\u{F72D}", 1000.0), 6);
    }
}
