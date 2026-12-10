//! Space: a big look at the current file, over the whole window. Space or Esc closes it; the
//! arrows keep moving through the list underneath, and the look follows. The picture shows at
//! once from what's at hand (the list's thumbnail, else the icon), then sharp, made at
//! BIG_PX on a thread of its own.

use slint::SharedString;

use crate::shell::{self, IconSize};
use crate::{folder, thumbs, with, MainWindow, State};

const BIG_PX: u32 = 1600;

#[derive(Default)]
pub struct Look {
    /// the file shown, and a count that tells a late picture it's no longer wanted
    path: String,
    token: u64,
    /// the sharp picture waits a moment (the arrow held down passes many files)
    timer: slint::Timer,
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
    s.look.timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(120), move || sharp(path.clone(), token));
}

fn sharp(path: String, token: u64) {
    std::thread::spawn(move || {
        shell::init_com();
        let pic = thumbs::big(&path, BIG_PX);
        // no picture: maybe text
        let text = if pic.is_none() { crate::peektext::read(&path) } else { None };
        if pic.is_none() && text.is_none() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                if s.look.token == token && ui.get_big_shown() {
                    if let Some(pic) = pic {
                        ui.set_big_picture(pic.image());
                        ui.set_big_has_picture(true);
                    } else if let Some(text) = text {
                        ui.set_big_text(text.into());
                    }
                    crate::probe(s, ui);
                }
            })
        });
    });
}

/// For the probe: open or not, what it shows, and how big its picture is.
pub fn probe_lines(ui: &MainWindow) -> String {
    let px = if ui.get_big_shown() && ui.get_big_has_picture() { ui.get_big_picture().size().width } else { 0 };
    let first = |t: SharedString| t.lines().next().unwrap_or_default().to_string();
    format!(
        "big={}\nbig_name={}\nbig_px={}\nbig_text={}\npreview_text={}\n",
        ui.get_big_shown() as u8,
        if ui.get_big_shown() { ui.get_big_name() } else { SharedString::new() },
        px,
        first(ui.get_big_text()),
        first(ui.get_preview_text())
    )
}
