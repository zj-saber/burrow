//! A file's text for the previews (pane, Columns, Space): an archive's listing (setting
//! preview_archives), else a text file's first lines (peektext.rs), colored when it's code or
//! a config file (setting text_syntax_colors, highlight.rs). Read on a thread; the colors are
//! made into Slint's styled text on the UI thread.

use slint::StyledText;

use crate::State;

/// Which of the richer previews are on (read on the UI thread, passed to the reading thread).
#[derive(Clone, Copy)]
pub struct Wants {
    colors: bool,
    archives: bool,
}

pub fn wants(s: &State) -> Wants {
    Wants { colors: s.settings.bool("text_syntax_colors", true), archives: s.settings.bool("preview_archives", true) }
}

pub struct Peek {
    pub text: String,
    /// the colored markup, for light and dark themes
    colored: Option<(String, String)>,
}

impl Peek {
    pub fn plain(text: String) -> Peek {
        Peek { text, colored: None }
    }
}

/// What the previews show as text for this file, if anything. Touches the disk: on a thread.
pub fn read(path: &str, w: Wants) -> Option<Peek> {
    if w.archives && crate::peekarchive::is_listed(path) {
        if let Some(l) = crate::peekarchive::read(path) {
            let (text, spans) = crate::peekarchive::lines(&l, &crate::folder::human_size);
            let paint = |n: usize, _: &str| spans.get(n).cloned().unwrap_or_default();
            let colored = (crate::highlight::markup(&text, false, &paint), crate::highlight::markup(&text, true, &paint));
            return Some(Peek { text, colored: Some(colored) });
        }
    }
    let text = crate::peektext::read(path)?;
    let ext = path.rsplit_once('.').map(|(_, e)| e).filter(|e| !e.contains(['\\', '/'])).unwrap_or("");
    let colored = if w.colors {
        crate::highlight::code(&text, ext, false).zip(crate::highlight::code(&text, ext, true))
    } else {
        None
    };
    Some(Peek { text, colored })
}

/// The colored text as Slint's (light, dark), or None: shown plain.
pub fn styled(p: &Peek) -> Option<(StyledText, StyledText)> {
    let (l, d) = p.colored.as_ref()?;
    Some((StyledText::from_markdown(l).ok()?, StyledText::from_markdown(d).ok()?))
}
