//! Space: a big look at the current file, over the whole window. Space or Esc closes it; the
//! arrows keep moving through the list underneath, and the look follows. The picture shows at
//! once from what's at hand (the list's thumbnail, else the icon), then sharp, made at
//! BIG_PX on a thread of its own; zoomed in, it's made again at ZOOM_PX. PDFs, Office files,
//! mail, video and music go to Windows' own previewer when there's one (winprev.rs); Office
//! files without one are read by Burrow (officedoc.rs).

use slint::SharedString;

use crate::shell::{self, IconSize};
use crate::{folder, thumbs, with, MainWindow, State};

const BIG_PX: u32 = 1600;
const ZOOM_PX: u32 = 4096;

#[derive(Default)]
pub struct Look {
    /// the file shown, and a count that tells a late picture it's no longer wanted
    path: String,
    token: u64,
    /// the sharp picture waits a moment (the arrow held down passes many files)
    timer: slint::Timer,
    /// where Windows' previewer goes, and a file waiting for that place to be known
    area: crate::winprev::Area,
    waiting: Option<(String, windows_sys::core::GUID)>,
    /// Windows' previewer: 0 none, 1 opening, 2 shown
    previewer: u8,
    /// the picture was made again for zooming in
    zoomed: bool,
    /// the previewer plays in the preview pane (video or music), not in Space
    in_pane: bool,
    pane_area: crate::winprev::Area,
}

/// The types the preview pane plays (with Windows' player, when there's one).
const MEDIA: &[&str] = &["mp4", "m4v", "mkv", "avi", "wmv", "mov", "webm", "mpg", "mpeg", "3gp", "mp3", "wav", "wma", "m4a", "flac", "aac", "ogg", "opus"];

/// Can the preview pane play this file (a Play button shows)?
pub fn playable(ext: &str, is_dir: bool) -> bool {
    !is_dir && MEDIA.contains(&ext.to_ascii_lowercase().as_str()) && crate::winprev::handler_for(ext).is_some()
}

/// The preview pane's Play: Windows' player opens over its picture (nothing plays by itself,
/// as in the Python app; the player has its own controls). Another file, Space, or the pane
/// closing stops it, and the file is let go at once.
pub fn play() {
    with(|s, ui| {
        let Some(&i) = usize::try_from(ui.get_current()).ok().and_then(|r| s.view.get(r)) else { return };
        let e = &s.entries[i];
        let Some(clsid) = (if playable(&e.ext, e.is_dir) { crate::winprev::handler_for(&e.ext) } else { None }) else { return };
        let path = e.path(&s.folder);
        no_previewer(s, ui);
        s.look.token += 1;
        s.look.in_pane = true;
        s.look.previewer = 1;
        s.look.waiting = Some((path, clsid));
        s.look.pane_area = Default::default();
        ui.set_preview_playing(true); // its place is told next (pane_area), then it opens
        crate::probe(s, ui);
    })
}

/// Where the pane's player goes (window points), told once it's laid out and when it moves.
pub fn pane_area(x: f32, y: f32, w: f32, h: f32) {
    with(|s, ui| {
        if !s.look.in_pane {
            return;
        }
        let k = slint::ComponentHandle::window(ui).scale_factor();
        let a = crate::winprev::Area { x: (x * k).round() as i32, y: (y * k).round() as i32, w: (w * k).round() as i32, h: (h * k).round() as i32 };
        if a == s.look.pane_area || a.w <= 0 || a.h <= 0 {
            return;
        }
        s.look.pane_area = a;
        if let (Some((path, clsid)), Some(h)) = (s.look.waiting.take(), crate::menu::hwnd(ui)) {
            crate::winprev::show(h, s.look.token, &path, clsid, a);
        } else {
            crate::winprev::moved(a);
        }
    })
}

/// The pane's current item changed (or the pane closed): its player stops.
pub fn stop_pane(s: &mut State, ui: &MainWindow) {
    if s.look.in_pane {
        no_previewer(s, ui);
        crate::probe(s, ui);
    }
}

/// Space: open on the current item, or close.
pub fn toggle() {
    with(|s, ui| {
        if ui.get_big_shown() {
            close_in(s, ui);
        } else if ui.get_current() >= 0 {
            ui.set_big_shown(true);
            s.look.path.clear();
            fill(s, ui);
            crate::probe(s, ui);
        }
    })
}

pub fn close() {
    with(close_in)
}

pub fn close_in(s: &mut State, ui: &MainWindow) {
    if ui.get_big_shown() {
        ui.set_big_shown(false);
        s.look.path.clear();
        s.look.token += 1;
        ui.set_big_picture(Default::default());
        no_previewer(s, ui);
        crate::probe(s, ui);
    }
}

/// The current item changed (or the look just opened): it shows that one.
pub fn fill(s: &mut State, ui: &MainWindow) {
    if !ui.get_big_shown() {
        return;
    }
    let Some(&i) = usize::try_from(ui.get_current()).ok().and_then(|r| s.view.get(r)) else { return close_in(s, ui) };
    let e = s.entries[i].clone();
    let path = e.path(&s.folder);
    if path.eq_ignore_ascii_case(&s.look.path) {
        return;
    }
    s.look.path = path.clone();
    s.look.token += 1;
    let token = s.look.token;
    let mut info = vec![e.type_name.clone()];
    if !(e.is_dir && !e.sized) {
        info.push(folder::human_size(e.size));
    }
    if e.mtime > 0.0 {
        info.push(shell::local_time(e.mtime));
    }
    ui.set_big_text(SharedString::new());
    ui.set_big_prose(false);
    s.look.zoomed = false;
    no_previewer(s, ui);
    if let Some(clsid) = if e.is_dir { None } else { crate::winprev::handler_for(&e.ext) } {
        s.look.previewer = 1;
        s.look.waiting = Some((path.clone(), clsid));
        if s.look.area.w > 0 {
            open_previewer(s, ui);
        }
    }
    ui.set_big_name(e.name.as_str().into());
    ui.set_big_info(SharedString::from(info.join("  ·  ")));
    match if e.is_dir { None } else { thumbs::get(&thumbs::key(path.clone(), e.mtime)) } {
        Some(img) => {
            ui.set_big_picture(img);
            ui.set_big_has_picture(true);
        }
        None => {
            ui.set_big_picture(crate::image(s, &e.ext, e.is_dir, IconSize::Jumbo));
            ui.set_big_has_picture(false);
        }
    }
    if e.is_dir {
        return;
    }
    let ext = e.ext.clone();
    s.look.timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(120), move || sharp(path.clone(), ext.clone(), token));
}

fn no_previewer(s: &mut State, ui: &MainWindow) {
    if s.look.previewer != 0 {
        crate::winprev::hide();
    }
    s.look.previewer = 0;
    s.look.waiting = None;
    if s.look.in_pane {
        s.look.in_pane = false;
        ui.set_preview_playing(false);
    }
}

fn open_previewer(s: &mut State, ui: &MainWindow) {
    if let (Some((path, clsid)), Some(h)) = (s.look.waiting.take(), crate::menu::hwnd(ui)) {
        crate::winprev::show(h, s.look.token, &path, clsid, s.look.area);
    }
}

/// Space's picture area (window points): where Windows' previewer goes.
pub fn area(x: f32, y: f32, w: f32, h: f32) {
    with(|s, ui| {
        let k = slint::ComponentHandle::window(ui).scale_factor();
        let a = crate::winprev::Area { x: (x * k).round() as i32, y: (y * k).round() as i32, w: (w * k).round() as i32, h: (h * k).round() as i32 };
        if a == s.look.area || a.w <= 0 || a.h <= 0 {
            return;
        }
        s.look.area = a;
        if s.look.waiting.is_some() {
            open_previewer(s, ui);
        } else {
            crate::winprev::moved(a);
        }
    })
}

/// Windows' previewer opened, or couldn't: then the picture or text Burrow made shows instead.
pub fn previewer_done(token: u64, ok: bool) {
    with(|s, ui| {
        if s.look.token != token || !(ui.get_big_shown() || s.look.in_pane) || s.look.previewer != 1 {
            return;
        }
        if ok {
            s.look.previewer = 2;
            if let Some(h) = crate::menu::hwnd(ui) {
                crate::winprev::opened(h);
            }
        } else {
            no_previewer(s, ui);
        }
        crate::probe(s, ui);
    })
}

/// A menu, dialog or the palette is over Space: the previewer steps aside meanwhile.
pub fn covered(yes: bool) {
    with(|s, _| {
        if s.look.previewer != 0 {
            crate::winprev::covered(yes);
        }
    })
}

/// The picture was zoomed in: it's made again, sharper.
pub fn zoomed() {
    with(|s, ui| {
        if s.look.zoomed || !ui.get_big_has_picture() || s.look.path.is_empty() {
            return;
        }
        s.look.zoomed = true;
        let (path, token) = (s.look.path.clone(), s.look.token);
        std::thread::spawn(move || {
            shell::init_com();
            let Some(pic) = thumbs::big(&path, ZOOM_PX) else { return };
            let _ = slint::invoke_from_event_loop(move || {
                with(|s, ui| {
                    if s.look.token == token && ui.get_big_shown() && ui.get_big_has_picture() {
                        ui.set_big_picture(pic.image());
                        crate::probe(s, ui);
                    }
                })
            });
        });
    })
}

fn sharp(path: String, ext: String, token: u64) {
    std::thread::spawn(move || {
        shell::init_com();
        // an Office file: its text (shown if Windows has no previewer for it, or it fails)
        let office = crate::officedoc::read(&path, &ext);
        let pic = if office.is_none() { thumbs::big(&path, BIG_PX) } else { None };
        // no picture: maybe text
        let text = match office {
            Some(t) => Some(t),
            None if pic.is_none() => crate::peektext::read(&path).map(|t| (t, false)),
            None => None,
        };
        if pic.is_none() && text.is_none() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                if s.look.token == token && ui.get_big_shown() {
                    if let Some(pic) = pic {
                        ui.set_big_picture(pic.image());
                        ui.set_big_has_picture(true);
                    } else if let Some((text, prose)) = text {
                        ui.set_big_text(text.into());
                        ui.set_big_prose(prose);
                    }
                    crate::probe(s, ui);
                }
            })
        });
    });
}

/// For the probe: open or not, what it shows, and how big its picture is.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let px = if ui.get_big_shown() && ui.get_big_has_picture() { ui.get_big_picture().size().width } else { 0 };
    let first = |t: SharedString| t.lines().next().unwrap_or_default().to_string();
    format!(
        "big={}\nbig_name={}\nbig_px={}\nbig_text={}\npreview_text={}\nbig_previewer={}\npreview_playable={}\npreview_playing={}\n",
        ui.get_big_shown() as u8,
        if ui.get_big_shown() { ui.get_big_name() } else { SharedString::new() },
        px,
        first(ui.get_big_text()),
        first(ui.get_preview_text()),
        if s.look.in_pane { 0 } else { s.look.previewer },
        ui.get_preview_playable() as u8,
        if s.look.in_pane { s.look.previewer } else { 0 }
    )
}
