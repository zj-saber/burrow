//! The list's rows as the window sees them. Every row exists (its name, icon, size, type),
//! but the dates and marks are written only when the window asks for a row, which it does
//! for the rows on screen: a folder of 100,000 files doesn't make 100,000 date texts.

use std::cell::{Cell, Ref, RefCell};

use slint::{Model, ModelNotify, ModelTracker, SharedString};

use crate::RowData;
use crate::{folder, shell};

/// What a row's late texts are made from.
#[derive(Clone, Copy, Default)]
pub struct Meta {
    pub mtime: f64,
    pub ctime: f64,
    pub atime: f64,
    pub attrs: u32,
    pub is_dir: bool,
    /// a video, song or picture: the media columns ask for its properties
    pub media: bool,
}

/// Which late texts the columns need.
pub const MODIFIED: u8 = 1;
pub const CREATED: u8 = 2;
pub const ACCESSED: u8 = 4;
pub const ATTRS: u8 = 8;
pub const STATUS: u8 = 16;
pub const MEDIA: u8 = 32;
pub const GIT: u8 = 64;

#[derive(Default)]
pub struct Rows {
    rows: RefCell<Vec<RowData>>,
    meta: RefCell<Vec<Meta>>,
    /// each row's path, kept only while a media column is shown
    paths: RefCell<Vec<String>>,
    want: Cell<u8>,
    notify: ModelNotify,
}

impl Rows {
    /// A new list of rows (the late texts left empty: they're made when asked for).
    pub fn set(&self, rows: Vec<RowData>, meta: Vec<Meta>, paths: Vec<String>, want: u8) {
        *self.rows.borrow_mut() = rows;
        *self.meta.borrow_mut() = meta;
        *self.paths.borrow_mut() = paths;
        self.want.set(want);
        self.notify.reset();
    }

    /// The rows as kept (without the late texts): for reading many at once.
    pub fn raw(&self) -> Ref<'_, Vec<RowData>> {
        self.rows.borrow()
    }

    /// Marks rows selected or not; only the ones that changed are redrawn.
    pub fn set_selected(&self, on: impl Fn(usize) -> bool) {
        let mut changed = vec![];
        for (i, r) in self.rows.borrow_mut().iter_mut().enumerate() {
            let o = on(i);
            if r.selected != o {
                r.selected = o;
                changed.push(i);
            }
        }
        for i in changed {
            self.notify.row_changed(i);
        }
    }

    /// A file's media properties were read: its row is drawn again.
    pub fn media_arrived(&self, path_lower: &str) {
        let i = self.paths.borrow().iter().position(|p| p.eq_ignore_ascii_case(path_lower));
        if let Some(i) = i {
            self.notify.row_changed(i);
        }
    }

    /// Every row drawn again (the Git states came).
    pub fn redraw_all(&self) {
        for i in 0..self.rows.borrow().len() {
            self.notify.row_changed(i);
        }
    }

    pub fn set_size(&self, i: usize, size: SharedString) {
        if let Some(r) = self.rows.borrow_mut().get_mut(i) {
            r.size = size;
        } else {
            return;
        }
        self.notify.row_changed(i);
    }
}

impl Model for Rows {
    type Data = RowData;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, i: usize) -> Option<RowData> {
        let mut r = self.rows.borrow().get(i)?.clone();
        let m = self.meta.borrow().get(i).copied().unwrap_or_default();
        let w = self.want.get();
        if w & MODIFIED != 0 {
            r.modified = shell::local_time(m.mtime).into();
        }
        if w & CREATED != 0 {
            r.created = shell::local_time(m.ctime).into();
        }
        if w & ACCESSED != 0 {
            r.accessed = shell::local_time(m.atime).into();
        }
        if w & ATTRS != 0 {
            r.attrs = folder::attr_string(m.attrs).into();
        }
        if w & STATUS != 0 {
            r.status = folder::cloud_mark(m.attrs, m.is_dir).into();
        }
        if w & MEDIA != 0 && m.media && let Some(path) = self.paths.borrow().get(i) {
            if let Some(md) = crate::media::get(path, true) {
                r.length = md.length.into();
                r.dims = md.dims.into();
                r.bitrate = md.bitrate.into();
            }
        }
        if w & GIT != 0 {
            r.git = crate::gitstatus::mark(&r.name).into();
        }
        Some(r)
    }

    fn set_row_data(&self, i: usize, data: RowData) {
        if let Some(r) = self.rows.borrow_mut().get_mut(i) {
            *r = data;
        } else {
            return;
        }
        self.notify.row_changed(i);
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}
