//! Prototype: Slint (its own widgets, drawn by its software renderer). Same job as the others:
//! sidebar, path bar with Up, a ListView that only creates the rows on screen, double-click to open.
#![windows_subsystem = "windows"]

use std::rc::Rc;

use slint::{ModelRc, SharedString, VecModel};

slint::slint! {
    import { Button, ListView, LineEdit } from "std-widgets.slint";

    export struct RowData { name: string, size: string, modified: string, is-dir: bool }
    export struct Place { label: string, path: string }

    export component MainWindow inherits Window {
        title: "Burrow prototype – Slint";
        preferred-width: 1100px;
        preferred-height: 700px;
        in property <[Place]> places;
        in property <[RowData]> rows;
        in property <string> folder;
        in property <string> error;
        in-out property <int> selected: -1;
        callback go(string);
        callback up();
        callback open-row(int);

        HorizontalLayout {
            ListView {
                width: 190px;
                for p in places: TouchArea {
                    height: 28px;
                    clicked => { root.go(p.path); }
                    Rectangle {
                        background: p.path == root.folder ? #0078d433 : transparent;
                        Text { x: 10px; text: p.label; vertical-alignment: center; }
                    }
                }
            }
            VerticalLayout {
                padding: 6px;
                spacing: 6px;
                HorizontalLayout {
                    spacing: 6px;
                    Button { text: "Up"; clicked => { root.up(); } }
                    LineEdit { text: root.folder; read-only: true; }
                    Text { text: root.error; color: red; vertical-alignment: center; }
                }
                ListView {
                    for r[i] in rows: TouchArea {
                        height: 24px;
                        clicked => { root.selected = i; }
                        double-clicked => { root.open-row(i); }
                        Rectangle {
                            background: i == root.selected ? #0078d455 : (parent.has-hover ? #00000010 : transparent);
                            HorizontalLayout {
                                padding-left: 6px;
                                padding-right: 6px;
                                spacing: 12px;
                                Text { text: (r.is-dir ? "📁 " : "📄 ") + r.name; vertical-alignment: center; overflow: elide; horizontal-stretch: 1; }
                                Text { text: r.size; width: 80px; horizontal-alignment: right; vertical-alignment: center; }
                                Text { text: r.modified; width: 130px; vertical-alignment: center; }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn show(win: &MainWindow, folder: &str, names: &Rc<std::cell::RefCell<Vec<(String, bool)>>>) {
    match proto_shared::read(folder) {
        Ok(rows) => {
            *names.borrow_mut() = rows.iter().map(|r| (r.name.clone(), r.is_dir)).collect();
            let data: Vec<RowData> = rows
                .into_iter()
                .map(|r| RowData { name: r.name.into(), size: r.size.into(), modified: r.modified.into(), is_dir: r.is_dir })
                .collect();
            win.set_rows(ModelRc::new(VecModel::from(data)));
            win.set_folder(SharedString::from(folder));
            win.set_error(SharedString::new());
            win.set_selected(-1);
        }
        Err(e) => win.set_error(e.into()),
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let win = MainWindow::new()?;
    let places: Vec<Place> =
        proto_shared::places().into_iter().map(|(l, p)| Place { label: l.into(), path: p.into() }).collect();
    win.set_places(ModelRc::new(VecModel::from(places)));
    let names = Rc::new(std::cell::RefCell::new(Vec::new()));
    show(&win, &proto_shared::start_folder(), &names);

    let weak = win.as_weak();
    let n = names.clone();
    win.on_go(move |p| {
        if let Some(w) = weak.upgrade() {
            show(&w, &p, &n);
        }
    });
    let weak = win.as_weak();
    let n = names.clone();
    win.on_up(move || {
        if let Some(w) = weak.upgrade() {
            if let Some(p) = proto_shared::parent(&w.get_folder()) {
                show(&w, &p, &n);
            }
        }
    });
    let weak = win.as_weak();
    let n = names.clone();
    win.on_open_row(move |i| {
        if let Some(w) = weak.upgrade() {
            let target = n.borrow().get(i as usize).filter(|(_, d)| *d).map(|(name, _)| name.clone());
            if let Some(name) = target {
                show(&w, &proto_shared::join(&w.get_folder(), &name), &n);
            }
        }
    });
    win.run()
}
