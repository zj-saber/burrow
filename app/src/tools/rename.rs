//! Bulk rename (as the Python app's tools/bulkrename.py): the selected items (or, with none
//! selected, all shown), each name changed by find and replace (plain or a regular
//! expression), a pattern ({name} {n} {date} {parent}) and the case. The new names show as
//! they're typed, with what's wrong with any of them; renaming goes in two steps so names
//! can swap, and Ctrl+Z in the main window undoes it. The window's choices are kept for next
//! time under the Python app's key (`rename_recent`), and replacements are written as in
//! Python (`\1`, `\g<name>`; a `$` is just a `$`).

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{fileops, with, RenameRow, RenameWindow};

struct Rename {
    win: RenameWindow,
    folder: String,
    items: Vec<(String, bool, f64)>,
    /// the new names, and whether they may be used
    names: Vec<String>,
    ok: bool,
}

thread_local! {
    static TOOL: RefCell<Option<Rename>> = const { RefCell::new(None) };
}

pub fn open() {
    let Some((items, folder, theme, last)) = with(|s, ui| {
        let items = super::picked(s);
        if items.is_empty() {
            crate::message(s, ui, "Nothing here to rename".into());
            return None;
        }
        Some((items, s.folder.clone(), super::theme(ui), s.settings.value("rename_recent").cloned()))
    }) else {
        return;
    };
    close();
    let Ok(win) = RenameWindow::new() else { return };
    win.set_theme_choice(theme);
    if let Some(serde_json::Value::Object(last)) = last {
        let text = |k: &str| SharedString::from(last.get(k).and_then(|v| v.as_str()).unwrap_or_default());
        let flag = |k: &str| last.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let int = |k: &str, d: i64| last.get(k).and_then(|v| v.as_i64()).unwrap_or(d) as i32;
        win.set_find(text("find"));
        win.set_replace(text("replace"));
        let pattern = text("pattern");
        win.set_pattern(if pattern.is_empty() { "{name}".into() } else { pattern });
        win.set_regex(flag("regex"));
        win.set_match_case(flag("match_case"));
        win.set_start(int("start", 1).clamp(0, 999_999));
        win.set_step(int("step", 1).clamp(1, 1000));
        win.set_digits(int("digits", 0).clamp(0, 9));
        win.set_case_index(int("case", 0).clamp(0, 3));
        win.set_ext_case(int("ext_case", 0).clamp(0, 2));
    }
    win.on_edited(update);
    win.on_rename(apply);
    win.on_cancel(close);
    super::show(&win, close);
    TOOL.with_borrow_mut(|t| *t = Some(Rename { win, folder, items, names: vec![], ok: false }));
    update();
}

pub fn close() {
    if let Some(t) = TOOL.take() {
        let _ = t.win.hide();
        crate::files::later(move || {
            drop(t.win);
            with(|s, ui| crate::probe(s, ui));
        });
    }
}

/// The settings in the window, for `new_names`.
pub struct How {
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub match_case: bool,
    pub pattern: String,
    pub start: i64,
    pub step: i64,
    pub digits: usize,
    pub case: i32,
    pub ext_case: i32,
}

fn split(name: &str, is_dir: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if !is_dir && i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

fn title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut after_letter = false;
    for c in s.chars() {
        if after_letter { out.extend(c.to_lowercase()) } else { out.extend(c.to_uppercase()) }
        after_letter = c.is_alphabetic();
    }
    out
}

/// A replacement written for Python's `re.sub` (`\1`, `\g<1>`, `\g<name>`, `\\`, `\n`), as
/// regex-lite writes it (`${1}`, `${name}`, `$$` for a `$`).
pub fn py_replacement(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '$' => out.push_str("$$"),
            '\\' => match chars.peek().copied() {
                Some(d) if d.is_ascii_digit() => {
                    let mut n = String::new();
                    while n.len() < 2 && chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                        n.push(chars.next().unwrap());
                    }
                    out.push_str(&format!("${{{n}}}"));
                }
                Some('g') => {
                    let rest: String = chars.clone().collect();
                    match rest.strip_prefix("g<").and_then(|r| r.find('>').map(|end| r[..end].to_string())) {
                        Some(name) if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                            for _ in 0..name.chars().count() + 3 {
                                chars.next();
                            }
                            out.push_str(&format!("${{{name}}}"));
                        }
                        _ => out.push('\\'),
                    }
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                _ => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    out
}

/// Each item's new name (same order), or why the expression can't be used.
pub fn new_names(items: &[(String, bool, f64)], how: &How) -> Result<Vec<String>, String> {
    let rx = if how.find.is_empty() {
        None
    } else {
        let text = if how.regex { how.find.clone() } else { regex_lite::escape(&how.find) };
        let text = if how.match_case { text } else { format!("(?i){text}") };
        Some(regex_lite::Regex::new(&text).map_err(|e| e.to_string().lines().last().unwrap_or("not a regular expression").to_string())?)
    };
    let step = how.step.max(1);
    let last = how.start + step * items.len().saturating_sub(1) as i64;
    let replace = if how.regex { py_replacement(&how.replace) } else { String::new() };
    let width = if how.digits > 0 { how.digits } else { last.to_string().len() };
    Ok(items
        .iter()
        .enumerate()
        .map(|(i, (path, is_dir, mtime))| {
            let name = fileops::file_name(path);
            let (base, ext) = split(name, *is_dir);
            let base = match &rx {
                Some(rx) if how.regex => rx.replace_all(base, replace.as_str()).into_owned(),
                Some(rx) => rx.replace_all(base, regex_lite::NoExpand(&how.replace)).into_owned(),
                None => base.to_string(),
            };
            let n = format!("{:0width$}", how.start + step * i as i64);
            let pattern = if how.pattern.trim().is_empty() { "{name}" } else { how.pattern.as_str() };
            let mut new = pattern
                .replace("{name}", &base)
                .replace("{n}", &n)
                .replace("{date}", &crate::shell::local_time_as(*mtime, "%Y-%m-%d"))
                .replace("{parent}", fileops::file_name(fileops::parent_of(path)));
            new = match how.case {
                1 => new.to_lowercase(),
                2 => new.to_uppercase(),
                3 => title(&new),
                _ => new,
            };
            let ext = match how.ext_case {
                1 => ext.to_lowercase(),
                2 => ext.to_uppercase(),
                _ => ext.to_string(),
            };
            new.trim().trim_end_matches('.').to_string() + &ext
        })
        .collect())
}

/// Row → why its new name can't be used.
pub fn problems(items: &[(String, bool, f64)], names: &[String]) -> Vec<String> {
    let mut bad = vec![String::new(); names.len()];
    let mut taken = std::collections::HashMap::new();
    for (i, ((path, ..), n)) in items.iter().zip(names).enumerate() {
        if let Some(why) = fileops::bad_name(n) {
            bad[i] = why;
        }
        let key = (fileops::parent_of(path).to_lowercase(), n.to_lowercase());
        if let Some(&j) = taken.get(&key) {
            bad[i] = "two items would get this name".into();
            bad[j] = bad[i].clone();
        }
        taken.insert(key, i);
    }
    let renaming: std::collections::HashSet<String> = items.iter().map(|(p, ..)| p.to_lowercase()).collect();
    for (i, ((path, ..), n)) in items.iter().zip(names).enumerate() {
        let target = format!("{}\\{n}", fileops::parent_of(path).trim_end_matches('\\'));
        if bad[i].is_empty() && !renaming.contains(&target.to_lowercase()) && fileops::exists(&target) && !target.eq_ignore_ascii_case(path) {
            bad[i] = "something here already has this name".into();
        }
    }
    bad
}

fn update() {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let w = &t.win;
        let how = How {
            find: w.get_find().into(),
            replace: w.get_replace().into(),
            regex: w.get_regex(),
            match_case: w.get_match_case(),
            pattern: w.get_pattern().into(),
            start: w.get_start() as i64,
            step: w.get_step() as i64,
            digits: w.get_digits().max(0) as usize,
            case: w.get_case_index(),
            ext_case: w.get_ext_case(),
        };
        let (rows, summary, ok) = match new_names(&t.items, &how) {
            Err(why) => {
                t.names.clear();
                (vec![], format!("The expression can't be used: {why}"), false)
            }
            Ok(names) => {
                let bad = problems(&t.items, &names);
                let changes = t.items.iter().zip(&names).filter(|((p, ..), n)| fileops::file_name(p) != n.as_str()).count();
                let wrong = bad.iter().filter(|b| !b.is_empty()).count();
                let rows: Vec<RenameRow> = t
                    .items
                    .iter()
                    .zip(&names)
                    .zip(&bad)
                    .map(|(((p, ..), n), b)| RenameRow { old: fileops::file_name(p).into(), new: n.as_str().into(), problem: b.as_str().into() })
                    .collect();
                let mut summary = format!("{} · {} to rename", crate::files::items(t.items.len()), changes);
                if wrong > 0 {
                    summary += &format!(" · {wrong} can't be used");
                }
                t.names = names;
                (rows, summary, changes > 0 && wrong == 0)
            }
        };
        t.ok = ok;
        w.set_rows(ModelRc::new(VecModel::from(rows)));
        w.set_summary(SharedString::from(summary));
        w.set_can_rename(ok);
    });
    with(|s, ui| crate::probe(s, ui));
}

/// The window's choices, as the Python app keeps them (`rename_recent`).
fn recent(w: &RenameWindow) -> serde_json::Value {
    serde_json::json!({
        "find": w.get_find().as_str(), "replace": w.get_replace().as_str(), "regex": w.get_regex(),
        "match_case": w.get_match_case(), "pattern": w.get_pattern().as_str(), "start": w.get_start(),
        "step": w.get_step(), "digits": w.get_digits(), "case": w.get_case_index(), "ext_case": w.get_ext_case(),
    })
}

fn apply() {
    let Some((folder, pairs, last)) = TOOL.with_borrow(|t| {
        let t = t.as_ref().filter(|t| t.ok)?;
        let pairs: Vec<(String, String)> = t
            .items
            .iter()
            .zip(&t.names)
            .filter(|((p, ..), n)| fileops::file_name(p) != n.as_str())
            .map(|((p, ..), n)| (p.clone(), format!("{}\\{n}", fileops::parent_of(p).trim_end_matches('\\'))))
            .collect();
        Some((t.folder.clone(), pairs, recent(&t.win)))
    }) else {
        return;
    };
    close();
    let first = pairs.first().map(|(_, n)| fileops::file_name(n).to_string()).unwrap_or_default();
    let done = Rc::new(pairs);
    let errors = fileops::rename_all(&done);
    let renamed: Vec<(String, String)> = done.iter().filter(|(o, n)| !fileops::exists(o) || o.eq_ignore_ascii_case(n)).filter(|(_, n)| fileops::exists(n)).cloned().collect();
    with(|s, ui| {
        if s.settings.set("rename_recent", last.clone()) {
            crate::save_soon(s);
        }
        if !renamed.is_empty() {
            crate::undo::record(s, crate::undo::Action::Renames(renamed.clone()));
        }
        let text = if errors.is_empty() {
            format!("Renamed {}", crate::files::items(renamed.len()))
        } else {
            format!("Renamed {}; {} not: {}", crate::files::items(renamed.len()), errors.len(), errors[0])
        };
        crate::message(s, ui, text);
    });
    crate::refresh_selecting(folder, &first);
}

pub fn probe_lines() -> String {
    TOOL.with_borrow(|t| match t {
        Some(t) => {
            let rows: Vec<String> = t.items.iter().zip(&t.names).take(5).map(|((p, ..), n)| format!("{}>{n}", fileops::file_name(p))).collect();
            format!("rename_open=1\nrename_rows={}\nrename_ok={}\nrename_summary={}\n", rows.join("|"), t.ok as u8, t.win.get_summary())
        }
        None => "rename_open=0\n".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn how(find: &str, replace: &str, regex: bool, pattern: &str) -> How {
        How { find: find.into(), replace: replace.into(), regex, match_case: false, pattern: pattern.into(), start: 1, step: 1, digits: 0, case: 0, ext_case: 0 }
    }

    #[test]
    fn names() {
        let items: Vec<(String, bool, f64)> = ["C:\\t\\IMG_001.JPG", "C:\\t\\img_002.jpg", "C:\\t\\Notes"].iter().map(|p| (p.to_string(), p.ends_with("Notes"), 0.0)).collect();
        assert_eq!(new_names(&items, &how("img_", "photo ", false, "")).unwrap(), ["photo 001.JPG", "photo 002.jpg", "Notes"]);
        assert_eq!(new_names(&items, &how(r"(\d+)", r"#\1", true, "")).unwrap(), ["IMG_#001.JPG", "img_#002.jpg", "Notes"]);
        // as Python writes it: \g<name>, and a $ is a $
        assert_eq!(new_names(&items, &how(r"(?P<num>\d+)", r"$\g<num>", true, "")).unwrap(), ["IMG_$001.JPG", "img_$002.jpg", "Notes"]);
        // a counter that steps: its width follows the last number (1, 6, 11)
        let mut h = how("", "", false, "{n}");
        h.step = 5;
        assert_eq!(new_names(&items, &h).unwrap(), ["01.JPG", "06.jpg", "11"]);
        assert_eq!(new_names(&items, &how("", "", false, "{parent} {n}")).unwrap(), ["t 1.JPG", "t 2.jpg", "t 3"]);
        let mut h = how("", "", false, "{name}");
        h.case = 3;
        h.ext_case = 1;
        assert_eq!(new_names(&items, &h).unwrap(), ["Img_001.jpg", "Img_002.jpg", "Notes"]);
        assert!(new_names(&items, &how("(", "", true, "")).is_err());
        assert_eq!(py_replacement(r"a\1b\g<2>\\$\n\x"), "a${1}b${2}\\$$\n\\x");
        // two would get one name; a bad character
        let names = vec!["a.jpg".to_string(), "A.JPG".to_string(), "x?".to_string()];
        let bad = problems(&items, &names);
        assert!(!bad[0].is_empty() && !bad[1].is_empty() && bad[2].contains('?'));
    }
}
