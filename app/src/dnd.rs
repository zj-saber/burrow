//! Drag and drop with Windows (OLE): files dragged out of Burrow carry Windows' own data
//! object (as if dragged from Explorer), and files dropped on Burrow, from Explorer or from
//! Burrow itself, arrive through a drop target registered on the window.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HWND, POINTL, S_OK};
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL};
use windows_sys::Win32::System::Ole::{CF_HDROP, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
use windows_sys::Win32::UI::Shell::{HDROP, ILCreateFromPathW, ILFindLastID, ILFree, SHCreateDataObject, SHDoDragDrop};
use windows_sys::core::{GUID, HRESULT};

use crate::shell::wide;

pub const DROPEFFECT_NONE: u32 = 0;
pub const DROPEFFECT_COPY: u32 = 1;
pub const DROPEFFECT_MOVE: u32 = 2;
pub const DROPEFFECT_LINK: u32 = 4;
pub const MK_SHIFT: u32 = 4;
pub const MK_CONTROL: u32 = 8;

const E_NOINTERFACE: HRESULT = 0x80004002u32 as i32;
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IDROPTARGET: GUID = GUID::from_u128(0x00000122_0000_0000_c000_000000000046);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);

/// Explorer's rule: Ctrl copies, Shift moves, otherwise a move within a drive and a copy
/// across drives; only what the source allows.
pub fn choose_effect(keys: u32, allowed: u32, same_drive: bool) -> u32 {
    let want = if keys & MK_CONTROL != 0 {
        DROPEFFECT_COPY
    } else if keys & MK_SHIFT != 0 {
        DROPEFFECT_MOVE
    } else if same_drive {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    if allowed & want != 0 {
        want
    } else if allowed & DROPEFFECT_COPY != 0 {
        DROPEFFECT_COPY
    } else if allowed & DROPEFFECT_MOVE != 0 {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_NONE
    }
}

// ----- COM plumbing for an IDataObject (Windows' own, or the source app's)

#[repr(C)]
struct DataObjectVtbl {
    query_interface: usize,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
}

unsafe fn vtbl(obj: *mut c_void) -> &'static DataObjectVtbl {
    unsafe { &**(obj as *mut *const DataObjectVtbl) }
}

/// The files in a data object (CF_HDROP), if it has any.
pub unsafe fn paths_of(data: *mut c_void) -> Vec<String> {
    if data.is_null() {
        return vec![];
    }
    let fmt = FORMATETC { cfFormat: CF_HDROP, ptd: null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 };
    unsafe {
        let mut medium: STGMEDIUM = std::mem::zeroed();
        if (vtbl(data).get_data)(data, &fmt, &mut medium) != S_OK {
            return vec![];
        }
        let paths = crate::clipboard::read_hdrop(medium.u.hGlobal as HDROP);
        ReleaseStgMedium(&mut medium);
        paths
    }
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        unsafe { (vtbl(obj).release)(obj) };
    }
}

// ----- dragging files out

/// Windows' own data object for files in one folder (what Explorer would hand over).
pub fn data_object(paths: &[String]) -> *mut c_void {
    let Some(first) = paths.first() else { return null_mut() };
    let parent = crate::fileops::parent_of(first).to_string();
    unsafe {
        let folder = ILCreateFromPathW(wide(&parent).as_ptr());
        let full: Vec<*mut ITEMIDLIST> = paths.iter().map(|p| ILCreateFromPathW(wide(p).as_ptr())).filter(|p| !p.is_null()).collect();
        let children: Vec<*const ITEMIDLIST> = full.iter().map(|&p| ILFindLastID(p) as *const ITEMIDLIST).collect();
        let mut obj: *mut c_void = null_mut();
        if !folder.is_null() && !children.is_empty() {
            SHCreateDataObject(folder, children.len() as u32, children.as_ptr(), null_mut(), &IID_IDATAOBJECT, &mut obj);
        }
        for p in full {
            ILFree(p);
        }
        if !folder.is_null() {
            ILFree(folder);
        }
        obj
    }
}

/// Drags files out (Windows runs the drag until the button is let go); what the target did.
pub fn drag_out(hwnd: HWND, paths: &[String]) -> u32 {
    let obj = data_object(paths);
    if obj.is_null() {
        return DROPEFFECT_NONE;
    }
    let mut effect = DROPEFFECT_NONE;
    unsafe {
        SHDoDragDrop(hwnd, obj, null_mut(), DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, &mut effect);
        release(obj);
    }
    effect
}

// ----- files dropped on the window

/// What the window does with a drag over it. Points are on the screen (physical pixels).
pub struct Handler {
    /// the effect to show (none: can't drop here)
    pub over: Box<dyn Fn(&[String], i32, i32, u32, u32) -> u32>,
    pub leave: Box<dyn Fn()>,
    /// the files were dropped: the effect done (DROPEFFECT_NONE for a move Burrow did itself,
    /// so the source doesn't delete anything)
    pub drop: Box<dyn Fn(&[String], i32, i32, u32, u32) -> u32>,
}

#[repr(C)]
struct DropTargetVtbl {
    query_interface: unsafe extern "system" fn(*mut DropTarget, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut DropTarget) -> u32,
    release: unsafe extern "system" fn(*mut DropTarget) -> u32,
    drag_enter: unsafe extern "system" fn(*mut DropTarget, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut DropTarget, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut DropTarget) -> HRESULT,
    drop: unsafe extern "system" fn(*mut DropTarget, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

#[repr(C)]
pub struct DropTarget {
    vtbl: *const DropTargetVtbl,
    refs: AtomicU32,
    handler: Handler,
    /// the files being dragged, read once when the drag comes in
    paths: RefCell<Vec<String>>,
}

static DROP_TARGET_VTBL: DropTargetVtbl = DropTargetVtbl {
    query_interface: dt_query_interface,
    add_ref: dt_add_ref,
    release: dt_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

unsafe extern "system" fn dt_query_interface(this: *mut DropTarget, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    unsafe {
        let iid = &*riid;
        let same = |g: &GUID| g.data1 == iid.data1 && g.data2 == iid.data2 && g.data3 == iid.data3 && g.data4 == iid.data4;
        if same(&IID_IUNKNOWN) || same(&IID_IDROPTARGET) {
            dt_add_ref(this);
            *out = this as *mut c_void;
            S_OK
        } else {
            *out = null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn dt_add_ref(this: *mut DropTarget) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn dt_release(this: *mut DropTarget) -> u32 {
    unsafe {
        let left = (*this).refs.fetch_sub(1, Ordering::Release) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

unsafe extern "system" fn dt_drag_enter(this: *mut DropTarget, data: *mut c_void, keys: u32, pt: POINTL, effect: *mut u32) -> HRESULT {
    unsafe {
        let t = &*this;
        *t.paths.borrow_mut() = paths_of(data);
        dt_drag_over(this, keys, pt, effect)
    }
}

unsafe extern "system" fn dt_drag_over(this: *mut DropTarget, keys: u32, pt: POINTL, effect: *mut u32) -> HRESULT {
    unsafe {
        let t = &*this;
        let paths = t.paths.borrow().clone();
        *effect = if paths.is_empty() { DROPEFFECT_NONE } else { (t.handler.over)(&paths, pt.x, pt.y, keys, *effect) };
    }
    S_OK
}

unsafe extern "system" fn dt_drag_leave(this: *mut DropTarget) -> HRESULT {
    unsafe {
        let t = &*this;
        t.paths.borrow_mut().clear();
        (t.handler.leave)();
    }
    S_OK
}

unsafe extern "system" fn dt_drop(this: *mut DropTarget, data: *mut c_void, keys: u32, pt: POINTL, effect: *mut u32) -> HRESULT {
    unsafe {
        let t = &*this;
        let paths = paths_of(data);
        t.paths.borrow_mut().clear();
        *effect = if paths.is_empty() { DROPEFFECT_NONE } else { (t.handler.drop)(&paths, pt.x, pt.y, keys, *effect) };
    }
    S_OK
}

impl DropTarget {
    /// A new drop target (one reference, the caller's).
    pub fn create(handler: Handler) -> *mut DropTarget {
        Box::into_raw(Box::new(DropTarget { vtbl: &DROP_TARGET_VTBL, refs: AtomicU32::new(1), handler, paths: RefCell::new(vec![]) }))
    }
}

/// Makes the window accept dropped files (instead of winit's own drop handling, which Slint
/// doesn't pass on).
pub fn register(hwnd: HWND, handler: Handler) -> bool {
    unsafe {
        OleInitialize(null());
        RevokeDragDrop(hwnd);
        let t = DropTarget::create(handler);
        let ok = RegisterDragDrop(hwnd, t as *mut c_void) == S_OK;
        dt_release(t); // Windows holds its own reference now
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn effects_follow_explorer() {
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        assert_eq!(choose_effect(0, all, true), DROPEFFECT_MOVE);
        assert_eq!(choose_effect(0, all, false), DROPEFFECT_COPY);
        assert_eq!(choose_effect(MK_CONTROL, all, true), DROPEFFECT_COPY);
        assert_eq!(choose_effect(MK_SHIFT, all, false), DROPEFFECT_MOVE);
        assert_eq!(choose_effect(MK_SHIFT, DROPEFFECT_COPY, false), DROPEFFECT_COPY); // only copy allowed
        assert_eq!(choose_effect(0, DROPEFFECT_LINK, true), DROPEFFECT_NONE);
    }

    /// Windows' data object for our files, handed to our drop target as Windows would.
    #[test]
    fn drag_out_and_drop_in() {
        unsafe { OleInitialize(null()) };
        let d = std::env::temp_dir().join(format!("burrow-dnd-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let paths: Vec<String> = ["a.txt", "b c.txt"]
            .iter()
            .map(|n| {
                let p = d.join(n);
                std::fs::write(&p, "x").unwrap();
                p.to_string_lossy().to_string()
            })
            .collect();
        let obj = data_object(&paths);
        assert!(!obj.is_null());
        assert_eq!(unsafe { paths_of(obj) }, paths);

        let seen: Rc<RefCell<Vec<String>>> = Rc::default();
        let (s1, s2) = (seen.clone(), seen.clone());
        let t = DropTarget::create(Handler {
            over: Box::new(move |p, x, _, keys, allowed| {
                s1.borrow_mut().push(format!("over {} at {x} keys {keys}", p.len()));
                choose_effect(keys, allowed, true)
            }),
            leave: Box::new(|| {}),
            drop: Box::new(move |p, _, _, _, _| {
                s2.borrow_mut().push(format!("drop {}", p.join("|")));
                DROPEFFECT_NONE
            }),
        });
        unsafe {
            let v = &*(*t).vtbl;
            let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            (v.drag_enter)(t, obj, MK_CONTROL, POINTL { x: 10, y: 20 }, &mut effect);
            assert_eq!(effect, DROPEFFECT_COPY);
            effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            (v.drag_over)(t, 0, POINTL { x: 11, y: 20 }, &mut effect);
            assert_eq!(effect, DROPEFFECT_MOVE);
            (v.drop)(t, obj, 0, POINTL { x: 11, y: 20 }, &mut effect);
            assert_eq!(effect, DROPEFFECT_NONE);
            let mut unk: *mut c_void = null_mut();
            assert_eq!((v.query_interface)(t, &IID_IDROPTARGET, &mut unk), S_OK);
            assert_eq!((v.release)(t), 1);
            assert_eq!((v.release)(t), 0); // freed
            release(obj);
        }
        assert_eq!(*seen.borrow(), ["over 2 at 10 keys 8", "over 2 at 11 keys 0", format!("drop {}", paths.join("|")).as_str()]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
