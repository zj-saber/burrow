//! Prototype: egui (draws everything itself with OpenGL). Same job as the others: sidebar,
//! path bar with Up, a list that only lays out the rows on screen, double-click to open.
#![windows_subsystem = "windows"]

use eframe::egui;

struct App {
    places: Vec<(String, String)>,
    folder: String,
    rows: Vec<proto_shared::Row>,
    error: Option<String>,
    selected: Option<usize>,
}

impl App {
    fn open(&mut self, folder: String) {
        match proto_shared::read(&folder) {
            Ok(rows) => {
                self.rows = rows;
                self.folder = folder;
                self.error = None;
                self.selected = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut go: Option<String> = None;
        egui::SidePanel::left("places").exact_width(190.0).show(ctx, |ui| {
            for (label, path) in &self.places {
                if ui.selectable_label(*path == self.folder, label).clicked() {
                    go = Some(path.clone());
                }
            }
        });
        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Up").clicked() {
                    go = proto_shared::parent(&self.folder);
                }
                ui.label(&self.folder);
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::RED, e);
                }
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            let h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
            let total = self.rows.len();
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, total, |ui, range| {
                for i in range {
                    let r = &self.rows[i];
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
                    if self.selected == Some(i) {
                        ui.painter().rect_filled(rect, 2.0, ui.visuals().selection.bg_fill);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    let color = ui.visuals().text_color();
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let y = rect.center().y;
                    let icon = if r.is_dir { "📁" } else { "📄" };
                    ui.painter().text(egui::pos2(rect.left() + 4.0, y), egui::Align2::LEFT_CENTER,
                                      format!("{icon} {}", r.name), font.clone(), color);
                    ui.painter().text(egui::pos2(rect.right() - 170.0, y), egui::Align2::RIGHT_CENTER,
                                      &r.size, font.clone(), color);
                    ui.painter().text(egui::pos2(rect.right() - 150.0, y), egui::Align2::LEFT_CENTER,
                                      &r.modified, font, color);
                    if resp.clicked() {
                        self.selected = Some(i);
                    }
                    if resp.double_clicked() && r.is_dir {
                        go = Some(proto_shared::join(&self.folder, &r.name));
                    }
                }
            });
        });
        if let Some(f) = go {
            self.open(f);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Burrow prototype – egui")
            .with_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native("burrow-egui", options, Box::new(|_cc| {
        let mut app = App { places: proto_shared::places(), folder: String::new(), rows: vec![], error: None, selected: None };
        app.open(proto_shared::start_folder());
        Ok(Box::new(app))
    }))
}
