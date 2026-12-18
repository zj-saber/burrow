//! What the window does with files (part 8.5): the clipboard, copying and moving (with the
//! progress pill), deleting, renaming in place, new folders and files, and the questions
//! these ask, shown inside the window. The disk work happens on background threads.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::clipboard;
use crate::fileops::{self, Choice, Job, Plan, Step};

/// How often the pill shows how far a copy got.
const PILL_EVERY: Duration = Duration::from_millis(100);

/// Something being copied, moved or deleted.
pub struct Task {
    id: u64,
    label: String,
    /// a copy or move (deletes are Windows' own: no figures, can't be cancelled from here)
    job: Option<Arc<Job>>,
}

/// A question in the window. `answer` gets the button (-1 for Esc) and the check box.
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub detail: String,
    pub buttons: Vec<&'static str>,
    pub check: String,
    pub default: i32,
    pub answer: Box<dyn FnOnce(i32, bool)>,
}

#[derive(Default)]
pub struct Files {
    pub tasks: Vec<Task>,
    /// the last task begun (for the tests: a quick copy can end between two looks)
    pub last_task: String,
    pub task_timer: Timer,
    pub dialogs: VecDeque<Dialog>,
    /// the name being renamed in place (rows can change meanwhile: a refresh)
    pub editing: Option<String>,
    /// a folder or file just made: renamed in place once the list shows it
    pub rename_after: Option<String>,
}

static TASK_IDS: AtomicU64 = AtomicU64::new(1);

/// Runs `f` once the current event is handled (outside any `with`).
pub(crate) fn later(f: impl FnOnce() + 'static) {
    Timer::single_shot(Duration::ZERO, f);
}

pub(crate) fn list(names: &[&str], at_most: usize) -> String {
    let mut t = names.iter().take(at_most).copied().collect::<Vec<_>>().join("\n");
    if names.len() > at_most {
        t.push_str(&format!("\n…and {} more", names.len() - at_most));
    }
    t
}

pub(crate) fn items(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{} items", folder::thousands(n)) }
}

// ----- questions

pub fn ask_in(s: &mut State, ui: &MainWindow, d: Dialog) {
    s.files.dialogs.push_back(d);
    if !ui.get_dialog_shown() {
        show_dialog(s, ui);
    }
}

pub fn ask(d: Dialog) {
    with(|s, ui| ask_in(s, ui, d));
}

/// Tells something (one OK button).
pub fn tell(s: &mut State, ui: &MainWindow, title: &str, text: String, detail: String) {
    let d = Dialog { title: title.into(), text, detail, buttons: vec!["OK"], check: String::new(), default: 0, answer: Box::new(|_, _| {}) };
    ask_in(s, ui, d);
}

fn show_dialog(s: &mut State, ui: &MainWindow) {
    let Some(d) = s.files.dialogs.front() else {
        ui.set_dialog_shown(false);
        ui.set_dialog_about(false);
        return;
    };
    ui.set_dialog_title(d.title.as_str().into());
    ui.set_dialog_text(d.text.as_str().into());
    ui.set_dialog_detail(d.detail.as_str().into());
    ui.set_dialog_buttons(ModelRc::new(VecModel::from(d.buttons.iter().map(|b| SharedString::from(*b)).collect::<Vec<_>>())));
    ui.set_dialog_check(d.check.as_str().into());
    ui.set_dialog_checked(false);
    ui.set_dialog_focus(d.default);
    ui.set_dialog_shown(true);
    probe(s, ui);
    later(|| with(|_, ui| ui.invoke_show_dialog()));
}

pub fn answered(button: i32) {
    let (d, checked) = with(|s, ui| {
        let d = s.files.dialogs.pop_front();
        let checked = ui.get_dialog_checked();
        if s.files.dialogs.is_empty() {
            ui.set_dialog_shown(false);
            later(|| with(|_, ui| ui.invoke_focus_list()));
        } else {
            show_dialog(s, ui);
        }
        probe(s, ui);
        (d, checked)
    });
    if let Some(d) = d {
        // Esc means the last button (Cancel / No) when there's more than one
        let b = if button < 0 && d.buttons.len() > 1 { d.buttons.len() as i32 - 1 } else { button.max(0) };
        (d.answer)(b, checked);
    }
}

// ----- the progress pill

pub(crate) fn task_begin(s: &mut State, ui: &MainWindow, label: String, job: Option<Arc<Job>>) -> u64 {
    let id = TASK_IDS.fetch_add(1, Ordering::Relaxed);
    s.files.last_task = label.clone();
    s.files.tasks.push(Task { id, label, job });
    if !s.files.task_timer.running() {
        s.files.task_timer.start(TimerMode::Repeated, PILL_EVERY, poll);
    }
    update_pill(s, ui);
    probe(s, ui); // (a quick copy can end before the pill's next look)
    id
}

pub(crate) fn task_end(s: &mut State, ui: &MainWindow, id: u64) {
    s.files.tasks.retain(|t| t.id != id);
    update_pill(s, ui);
}

fn update_pill(s: &mut State, ui: &MainWindow) {
    let tasks = &s.files.tasks;
    if tasks.is_empty() {
        s.files.task_timer.stop();
        ui.set_task_shown(false);
        probe(s, ui);
        return;
    }
    let figures: Vec<(u64, u64)> =
        tasks.iter().filter_map(|t| t.job.as_ref()).map(|j| (j.done.load(Ordering::Relaxed), j.total.load(Ordering::Relaxed))).collect();
    let (done, total) = figures.iter().fold((0, 0), |a, f| (a.0 + f.0, a.1 + f.1));
    let progress = if figures.len() == tasks.len() && total > 0 { done as f32 / total as f32 } else { -1.0 };
    let jobs: Vec<&Arc<Job>> = tasks.iter().filter_map(|t| t.job.as_ref()).collect();
    let paused = !jobs.is_empty() && jobs.iter().all(|j| j.paused.load(Ordering::Relaxed));
    let waiting = jobs.iter().filter(|j| j.waiting.load(Ordering::Relaxed)).count();
    // the one running first (a waiting copy is only "+1 waiting")
    let first = tasks.iter().find(|t| !t.job.as_ref().is_some_and(|j| j.waiting.load(Ordering::Relaxed))).unwrap_or(&tasks[0]);
    let mut text = first.label.clone();
    let others = tasks.len() - 1 - waiting.min(tasks.len() - 1);
    if others > 0 {
        text.push_str(&format!(" (+{others} more)"));
    }
    if waiting > 0 {
        text.push_str(&format!(" (+{waiting} waiting)"));
    }
    if paused {
        text.push_str(" — paused");
    } else if progress >= 0.0 {
        text.push_str(&format!(" — {}%", (progress * 100.0) as u32));
    }
    let was_shown = ui.get_task_shown();
    ui.set_task_text(text.into());
    ui.set_task_progress(progress);
    ui.set_task_cancellable(!jobs.is_empty());
    ui.set_task_paused(paused);
    ui.set_task_shown(true);
    if !was_shown {
        probe(s, ui);
    }
}

/// Every PILL_EVERY while something runs: the pill's figures, and copies that finished.
fn poll() {
    let finished: Vec<Arc<Job>> = with(|s, ui| {
        let done: Vec<Arc<Job>> = s.files.tasks.iter().filter_map(|t| t.job.clone()).filter(|j| j.finished.load(Ordering::Acquire)).collect();
        s.files.tasks.retain(|t| !t.job.as_ref().is_some_and(|j| j.finished.load(Ordering::Acquire)));
        update_pill(s, ui);
        done
    });
    for job in finished {
        with(|s, ui| {
            let errors = job.errors.lock().unwrap().clone();
            if !errors.is_empty() {
                let names: Vec<&str> = errors.iter().map(String::as_str).collect();
                tell(s, ui, "Copy", "Some items weren't transferred:".into(), list(&names, 20));
            } else if job.cancel.load(Ordering::Relaxed) {
                message(s, ui, format!("{} — cancelled", job.label));
            }
            let done = std::mem::take(&mut *job.done_steps.lock().unwrap());
            if job.record.load(Ordering::Relaxed) {
                crate::undo::record_job(s, job.moving, done);
            } else if errors.is_empty() {
                message(s, ui, format!("Undone: {} moved back", items(done.len())));
            }
            probe(s, ui);
        });
    }
}

/// The pill's pause button: holds every copy and move, or lets them all go on.
pub fn pause_tasks() {
    with(|s, ui| {
        let jobs: Vec<&Arc<Job>> = s.files.tasks.iter().filter_map(|t| t.job.as_ref()).collect();
        let pause = !jobs.iter().all(|j| j.paused.load(Ordering::Relaxed));
        for j in jobs {
            j.paused.store(pause, Ordering::Relaxed);
        }
        update_pill(s, ui);
        probe(s, ui);
    });
}

pub fn cancel_tasks() {
    with(|s, _| {
        for t in &s.files.tasks {
            if let Some(j) = &t.job {
                j.cancel.store(true, Ordering::Relaxed);
            }
        }
    });
}

// ----- clipboard, copy and move

/// Esc after a cut: nothing will move, and the clipboard lets go of the files.
pub fn cancel_cut() {
    with(|s, ui| {
        if s.cut.is_empty() {
            return;
        }
        let (paths, cut) = clipboard::files();
        if cut && paths.iter().all(|p| s.cut.contains(&p.to_lowercase())) {
            clipboard::clear();
        }
        s.cut.clear();
        crate::redraw_rows(s, ui);
        message(s, ui, "Cut cancelled".into());
        probe(s, ui);
    })
}

/// For the probe: what's cut, and the rows drawn faded.
pub fn cut_lines(s: &State) -> String {
    let dim: Vec<String> = s.rows.raw().iter().filter(|r| r.dim).map(|r| r.name.to_string()).collect();
    format!("cut={}\ndim_rows={}\n", s.cut.len(), dim.join("|"))
}

pub(crate) fn selected_paths(s: &State) -> Vec<String> {
    s.sel.indices().filter_map(|r| s.view.get(r)).map(|&i| s.entries[i].path(&s.folder)).collect()
}

pub fn clip(cut: bool) {
    with(|s, ui| {
        let paths = selected_paths(s);
        if paths.is_empty() {
            return;
        }
        if clipboard::set_files(&paths, cut) {
            // what's cut is drawn faded until it's pasted (or Esc)
            s.cut = if cut { paths.iter().map(|p| p.to_lowercase()).collect() } else { std::collections::HashSet::new() };
            crate::redraw_rows(s, ui);
            if cut {
                message(s, ui, format!("{} cut — Ctrl+V to paste, Esc to cancel", items(paths.len())));
            } else {
                message(s, ui, format!("Copied {}", items(paths.len())));
            }
        } else {
            message(s, ui, "Couldn't use the clipboard (another program has it open)".into());
        }
        probe(s, ui);
    });
}

/// Which copier a paste or drop uses.
#[derive(Clone, Copy, PartialEq)]
pub enum Engine {
    /// TeraCopy when it's chosen in Settings and installed, else Burrow's own
    Default,
    TeraCopy,
    Builtin,
}

pub fn paste(engine: Engine) {
    let target = with(|s, _| s.folder.clone());
    if target.is_empty() || crate::home::is_virtual(&target) {
        return;
    }
    let (paths, cut) = clipboard::files();
    if cut {
        with(|s, ui| {
            s.cut.clear();
            crate::redraw_rows(s, ui);
        });
    }
    if paths.is_empty() {
        with(|s, ui| {
            message(s, ui, "There are no files on the clipboard".into());
            probe(s, ui);
        });
        return;
    }
    transfer(paths, target, cut, cut, engine);
}

/// Copies or moves `sources` into `target`: through TeraCopy when it's installed and chosen
/// in Settings (or asked for), else Burrow's own copier. `from_cut`: a cut-and-paste (the
/// clipboard is emptied once it starts).
pub fn transfer(sources: Vec<String>, target: String, moving: bool, from_cut: bool, engine: Engine) {
    let (use_tc, tc_path, tc_close) = with(|s, _| {
        let use_tc = match engine {
            Engine::Default => s.settings.bool("use_teracopy", true),
            Engine::TeraCopy => true,
            Engine::Builtin => false,
        };
        (use_tc, s.settings.string("teracopy_path"), s.settings.bool("teracopy_close", false))
    });
    // a copy into the same folder ("- Copy") is always Burrow's own
    let same_dir = sources.iter().any(|p| fileops::same_path(fileops::parent_of(p), &target));
    std::thread::spawn(move || {
        if use_tc && !same_dir {
            if let Some(exe) = fileops::find_teracopy(&tc_path) {
                let r = fileops::teracopy(&exe, &sources, &target, moving, tc_close);
                let n = sources.len();
                let _ = slint::invoke_from_event_loop(move || {
                    with(|s, ui| match r {
                        Ok(()) => {
                            if from_cut {
                                clipboard::clear();
                            }
                            let what = if moving { "move" } else { "copy" };
                            message(s, ui, format!("Sent {} to TeraCopy ({what} to {target})", items(n)));
                            probe(s, ui);
                        }
                        Err(e) => tell(s, ui, "Copy", e, String::new()),
                    })
                });
                return;
            }
            if engine == Engine::TeraCopy {
                let _ = slint::invoke_from_event_loop(|| {
                    with(|s, ui| {
                        let text = "TeraCopy wasn't found. Set its location in Settings (Ctrl+,).".into();
                        tell(s, ui, "Paste with TeraCopy", text, String::new());
                    })
                });
                return;
            }
        }
        let plan = fileops::plan(&sources, &target, moving);
        let _ = slint::invoke_from_event_loop(move || planned(plan, target, moving, from_cut));
    });
}

/// The plan is ready: say what can't be done, ask about names already taken, then start.
fn planned(plan: Plan, target: String, moving: bool, from_cut: bool) {
    let conflicts: Vec<String> = plan.conflicts().into_iter().map(String::from).collect();
    let Plan { steps, problems } = plan;
    let go_on = move || {
        if conflicts.is_empty() {
            start_job(steps, moving, from_cut);
            return;
        }
        let names: Vec<&str> = conflicts.iter().map(String::as_str).collect();
        let title = folder::display_name(&target);
        let t = target.clone();
        ask(Dialog {
            title: "Replace or skip".into(),
            text: format!("{} with the same name already {} in “{title}”.", items(conflicts.len()), if conflicts.len() == 1 { "exists" } else { "exist" }),
            detail: list(&names, 8),
            buttons: vec!["Replace", "Skip these", "Keep both", "Cancel"],
            check: String::new(),
            default: 2,
            answer: Box::new(move |b, _| {
                let choice = match b {
                    0 => Choice::Replace,
                    1 => Choice::Skip,
                    2 => Choice::KeepBoth,
                    _ => return,
                };
                // Keep both looks for free names on the disk: not on the window's thread
                std::thread::spawn(move || {
                    let steps = fileops::resolve(steps, choice, &t);
                    let _ = slint::invoke_from_event_loop(move || start_job(steps, moving, from_cut));
                });
            }),
        });
    };
    if problems.is_empty() {
        go_on();
    } else {
        let names: Vec<&str> = problems.iter().map(String::as_str).collect();
        ask(Dialog {
            title: if moving { "Move".into() } else { "Copy".into() },
            text: "Some items can't be transferred:".into(),
            detail: list(&names, 15),
            buttons: vec!["OK"],
            check: String::new(),
            default: 0,
            answer: Box::new(move |_, _| go_on()),
        });
    }
}

fn start_job(steps: Vec<Step>, moving: bool, from_cut: bool) {
    start_job_with(steps, moving, from_cut, true)
}

/// Undo's own move back (not itself undoable).
pub fn start_job_unrecorded(steps: Vec<Step>, moving: bool) {
    start_job_with(steps, moving, false, false)
}

fn start_job_with(steps: Vec<Step>, moving: bool, from_cut: bool, record: bool) {
    if steps.is_empty() {
        return;
    }
    if from_cut {
        clipboard::clear();
    }
    let label = format!("{} {}", if moving { "Moving" } else { "Copying" }, items(steps.len()));
    let job = Arc::new(Job::new(moving, label.clone()));
    job.record.store(record, Ordering::Relaxed);
    with(|s, ui| {
        job.queued.store(s.settings.bool("copy_queue", true), Ordering::Relaxed);
        let verify = if moving { s.settings.bool("verify_moves", true) } else { s.settings.bool("verify_copies", false) };
        job.verify.store(verify, Ordering::Relaxed);
        task_begin(s, ui, label, Some(job.clone()))
    });
    std::thread::spawn(move || {
        fileops::run(&job, &steps);
        // the pill's timer notices it finished
    });
}

// ----- delete

pub fn delete(permanent: bool) {
    let (paths, desc, confirm) = with(|s, _| {
        let paths = selected_paths(s);
        let desc = match paths.as_slice() {
            [one] => format!("“{}”", fileops::file_name(one)),
            many => format!("these {} items", folder::thousands(many.len())),
        };
        let confirm = if permanent { s.settings.bool("confirm_delete_permanent", true) } else { s.settings.bool("confirm_delete", true) };
        (paths, desc, confirm)
    });
    if paths.is_empty() {
        return;
    }
    if !confirm {
        return do_delete(paths, permanent);
    }
    if permanent {
        ask(Dialog {
            title: "Delete permanently".into(),
            text: format!("Permanently delete {desc}?"),
            detail: "This can't be undone.".into(),
            buttons: vec!["Delete", "Cancel"],
            check: String::new(),
            default: 1,
            answer: Box::new(move |b, _| {
                if b == 0 {
                    do_delete(paths, true);
                }
            }),
        });
    } else {
        ask(Dialog {
            title: "Delete".into(),
            text: format!("Move {desc} to the Recycle Bin?"),
            detail: String::new(),
            buttons: vec!["Delete", "Cancel"],
            check: "Don't ask again (turn it back on in Settings ▸ General)".into(),
            default: 0,
            answer: Box::new(move |b, dont_ask| {
                if b != 0 {
                    return;
                }
                if dont_ask {
                    with(|s, _| {
                        if s.settings.set("confirm_delete", false) {
                            save_soon(s);
                        }
                    });
                }
                do_delete(paths, false);
            }),
        });
    }
}

/// Deletes on a thread of its own (the window keeps working while Windows empties a big
/// folder); then says what Windows couldn't delete, if anything.
fn do_delete(paths: Vec<String>, permanent: bool) {
    delete_with(paths, permanent, None)
}

/// Undo's own delete (of a copy, a new folder): to the Recycle Bin, not itself undoable; then
/// `said`.
pub fn recycle_quietly(paths: Vec<String>, said: String) {
    delete_with(paths, false, Some(said))
}

fn delete_with(paths: Vec<String>, permanent: bool, said: Option<String>) {
    let since = crate::undo::filetime_now();
    let label = if permanent { format!("Deleting {}", items(paths.len())) } else { format!("Moving {} to the Recycle Bin", items(paths.len())) };
    let id = with(|s, ui| task_begin(s, ui, label, None));
    std::thread::spawn(move || {
        shell::init_com(); // Windows' own progress and questions need it
        let (code, aborted) = fileops::delete(&paths, permanent);
        let (left, gone): (Vec<String>, Vec<String>) = paths.into_iter().partition(|p| fileops::exists(p));
        // what's keeping them (asked only when something's left)
        let held = if left.is_empty() || aborted { vec![] } else { fileops::holders(&left) };
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                task_end(s, ui, id);
                crate::tags::deleted(&gone); // their tags go with them
                match said {
                    Some(text) => message(s, ui, text),
                    None if !permanent && !gone.is_empty() => crate::undo::record(s, crate::undo::Action::Recycle { paths: gone, since }),
                    None => {}
                }
                if !left.is_empty() && !aborted {
                    let names: Vec<&str> = left.iter().map(|p| fileops::file_name(p)).collect();
                    let why = if held.is_empty() {
                        format!("(Windows' answer: {code:#x})")
                    } else {
                        format!("In use by {}. Close {} and try again.", held.join(", "), if held.len() == 1 { "it" } else { "them" })
                    };
                    let detail = format!("{}\n\n{why}", list(&names, 8));
                    tell(s, ui, "Delete", format!("Windows couldn't delete {}:", items(left.len())), detail);
                }
                probe(s, ui);
            })
        });
    });
}

// ----- rename in place, new folder and file

/// Where the name to select ends: before the extension for files (as in Explorer).
fn stem_end(name: &str, is_dir: bool) -> i32 {
    if is_dir {
        return name.len() as i32;
    }
    match name.rfind('.') {
        Some(i) if i > 0 => i as i32,
        _ => name.len() as i32,
    }
}

fn begin_edit(row: usize, name: String, is_dir: bool) {
    let end = stem_end(&name, is_dir);
    with(|s, _| s.files.editing = Some(name.clone()));
    later(move || {
        with(|s, ui| {
            ui.invoke_start_edit(row as i32, name.as_str().into(), end);
            probe(s, ui);
        })
    });
}

pub fn rename_start() {
    let target = with(|s, ui| {
        let row = usize::try_from(ui.get_current()).ok()?;
        let &i = s.view.get(row)?;
        if !s.entries[i].place.is_empty() {
            message(s, ui, "Open its folder to rename a search result in a subfolder".into());
            return None;
        }
        Some((row, s.entries[i].name.clone(), s.entries[i].is_dir))
    });
    if let Some((row, name, is_dir)) = target {
        begin_edit(row, name, is_dir);
    }
}

pub fn rename_cancelled() {
    with(|s, ui| {
        s.files.editing = None;
        probe(s, ui);
    });
}

pub fn rename_done(new: String) {
    let Some((folder, old)) = with(|s, _| s.files.editing.take().map(|o| (s.folder.clone(), o))) else { return };
    if new == old || folder.is_empty() {
        with(|s, ui| probe(s, ui));
        return;
    }
    std::thread::spawn(move || {
        let r = fileops::rename(&folder, &old, &new);
        let _ = slint::invoke_from_event_loop(move || match r {
            Ok(()) => {
                let here = with(|s, _| {
                    crate::undo::record(s, crate::undo::Action::Rename { folder: folder.clone(), old: old.clone(), new: new.clone() });
                    s.folder.eq_ignore_ascii_case(&folder)
                });
                if here {
                    request(folder, Keep::one(&new), false, Undo::None, true);
                }
            }
            Err(why) => with(|s, ui| {
                tell(s, ui, "Rename", format!("Couldn't rename “{old}”"), why);
                probe(s, ui);
            }),
        });
    });
}

/// A new folder (or text file) with a free name; then it's renamed in place.
pub fn create(dir: bool) {
    let folder = with(|s, ui| {
        if !s.filter.is_empty() {
            set_filter(s, ui, String::new(), Keep::default()); // so the new one shows
        }
        s.folder.clone()
    });
    if folder.is_empty() || crate::home::is_virtual(&folder) {
        return;
    }
    std::thread::spawn(move || {
        let r = fileops::create(&folder, if dir { "New folder" } else { "New Text Document.txt" }, dir);
        let _ = slint::invoke_from_event_loop(move || match r {
            Ok(name) => {
                let here = with(|s, _| {
                    crate::undo::record(s, crate::undo::Action::Create(burrow_core::walk::join(&folder, &name)));
                    let here = s.folder.eq_ignore_ascii_case(&folder);
                    if here {
                        s.files.rename_after = Some(name.clone());
                    }
                    here
                });
                if here {
                    request(folder, Keep::one(&name), false, Undo::None, true);
                }
            }
            Err(why) => with(|s, ui| {
                tell(s, ui, if dir { "New folder" } else { "New file" }, why, String::new());
                probe(s, ui);
            }),
        });
    });
}

/// After the list was rebuilt: the name being renamed may have moved to another row (or be
/// gone), and a folder just made starts being renamed.
pub fn after_show(s: &mut State, ui: &MainWindow) {
    let row_of = |s: &State, name: &str| s.view.iter().position(|&i| s.entries[i].name.eq_ignore_ascii_case(name));
    if let Some(name) = s.files.editing.clone() {
        match row_of(s, &name) {
            Some(r) => ui.set_edit_row(r as i32),
            None => {
                s.files.editing = None;
                ui.set_edit_row(-1);
            }
        }
    }
    if let Some(name) = s.files.rename_after.take() {
        if let Some(r) = row_of(s, &name) {
            let is_dir = s.entries[s.view[r]].is_dir;
            let end = stem_end(&name, is_dir);
            s.files.editing = Some(name.clone());
            later(move || {
                with(|s, ui| {
                    ui.invoke_start_edit(r as i32, name.as_str().into(), end);
                    probe(s, ui);
                })
            });
        }
    }
}

/// For the probe: the question showing, the pill, the name being renamed.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let dialog = s.files.dialogs.front().filter(|_| ui.get_dialog_shown()).map(|d| format!("{}|{}|{}", d.title, d.text, d.buttons.join(","))).unwrap_or_default();
    let task = if ui.get_task_shown() { ui.get_task_text().to_string() } else { String::new() };
    let detail = s.files.dialogs.front().filter(|_| ui.get_dialog_shown()).map(|d| d.detail.replace('\n', " / ")).unwrap_or_default();
    format!("dialog={dialog}\ndialog_detail={detail}\ntask={task}\nlast_task={}\nediting={}\n", s.files.last_task, s.files.editing.clone().unwrap_or_default())
}
