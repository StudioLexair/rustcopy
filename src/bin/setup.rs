#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! El instalador de RustCopy: una ventana pequeña con dos botones y la lista de lo que hace.
//!
//! Lleva dentro el programa de verdad (lo mete `build.rs` con `include_bytes!`), así que un solo
//! archivo, `RustCopy-Setup.exe`, basta para instalarlo. Instala en `%LOCALAPPDATA%\Programs\RustCopy`
//! y escribe el menú contextual en `HKCU`: no pide administrador.


use eframe::egui::{self, Align2, Color32, FontId, Margin, RichText, Rounding, Stroke, Vec2};
use rustcopy::i18n::{Key, Lang};
use rustcopy::sysint;

const BG: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x14);
const PANEL: Color32 = Color32::from_rgb(0x11, 0x16, 0x20);
const LINE: Color32 = Color32::from_rgb(0x23, 0x2C, 0x3D);
const TEXT: Color32 = Color32::from_rgb(0xE7, 0xEC, 0xF5);
const MUTED: Color32 = Color32::from_rgb(0x89, 0x94, 0xA8);
const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x38);
const OK: Color32 = Color32::from_rgb(0x35, 0xC0, 0x8A);
const ERR: Color32 = Color32::from_rgb(0xF2, 0x55, 0x5A);

/// El programa empaquetado por `build.rs` en tiempo de compilación.
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

fn main() -> eframe::Result<()> {
    let lang = Lang::detect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([620.0, 560.0])
            .with_min_inner_size([560.0, 480.0])
            .with_title("RustCopy Setup")
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "RustCopy Setup",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(Setup::new(lang)))
        }),
    )
}

fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x0E, 0x12, 0x1A);
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    ctx.set_style(style);
}

struct Setup {
    lang: Lang,
    log: Vec<(bool, String)>,
    running: bool,
    installed: bool,
}

impl Setup {
    fn new(lang: Lang) -> Self {
        Setup { lang, log: Vec::new(), running: false, installed: sysint::is_installed() }
    }

    fn t(&self, k: Key) -> &'static str {
        k.text(self.lang)
    }

    fn say(&mut self, ok: bool, text: impl Into<String>) {
        self.log.push((ok, text.into()));
    }

    fn install(&mut self) {
        self.log.clear();
        let dir = sysint::install_dir();
        if PAYLOAD.is_empty() {
            self.say(false, format!("{} (build.rs no encontro el programa)", dir.display()));
        } else if let Err(e) = std::fs::create_dir_all(&dir) {
            self.say(false, format!("crear {}: {e}", dir.display()));
        } else {
            let exe = sysint::installed_exe();
            match std::fs::write(&exe, PAYLOAD) {
                Ok(()) => {
                    self.say(true, format!("programa escrito en {}", exe.display()));
                    let rep = sysint::install(&exe, self.lang);
                    let install_ok = rep.failures() == 0;
                    for (ok, line) in rep.lines() {
                        self.say(ok, line);
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
                    }
                    self.installed = install_ok && sysint::is_installed();
                }
                Err(e) => self.say(false, format!("escribir {}: {e}", exe.display())),
            }
        }
    }

    fn uninstall(&mut self) {
        self.log.clear();
        for (ok, line) in sysint::uninstall().lines() {
            self.say(ok, line);
        }
        sysint::remove_self_later();
        self.installed = false;
        self.say(true, self.t(Key::UninstallDone).to_string());
    }
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(Margin::same(22.0)))
            .show(ctx, |ui| {
                // cabecera
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(38.0, 38.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, Rounding::same(10.0), ACCENT);
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(rect.center(), Vec2::new(18.0, 4.0)),
                        Rounding::same(2.0),
                        Color32::WHITE,
                    );
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(RichText::new("RustCopy").size(21.0).strong());
                        ui.label(
                            RichText::new(format!("v{}  ·  {}", env!("CARGO_PKG_VERSION"), self.t(Key::Tagline)))
                                .size(12.0)
                                .color(MUTED),
                        );
                    });
                });

                ui.add_space(16.0);

                egui::Frame::none()
                    .fill(PANEL)
                    .rounding(Rounding::same(12.0))
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(self.t(Key::Install)).size(15.0).strong());
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{}: {}", "Carpeta", sysint::install_dir().display()))
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {}",
                                self.t(Key::MenuCopy),
                                self.t(Key::MenuPaste)
                            ))
                            .size(12.0)
                            .color(MUTED),
                        );
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if big_button(ui, self.t(Key::Install), true).clicked() && !self.running {
                                self.running = true;
                                self.install();
                                self.running = false;
                            }
                            if outline_button(ui, self.t(Key::Uninstall)).clicked() && !self.running {
                                self.running = true;
                                self.uninstall();
                                self.running = false;
                            }
                            if self.installed {
                                ui.label(RichText::new("•").color(OK));
                            }
                        });
                    });

                ui.add_space(12.0);

                if !self.log.is_empty() {
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for (ok, line) in &self.log {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(if *ok { "OK" } else { "!" }).size(11.0).color(if *ok { OK } else { ERR }));
                                ui.label(RichText::new(line).size(12.0).color(if *ok { MUTED } else { ERR }));
                            });
                        }
                    });
                }
            });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.043, 0.055, 0.078, 1.0]
    }
}

fn big_button(ui: &mut egui::Ui, text: &str, accent: bool) -> egui::Response {
    let h = 36.0;
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.0), TEXT);
    let w = galley.size().x + 36.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
    let hovered = resp.hovered();
    let fill = if accent {
        if hovered { lighten(ACCENT) } else { ACCENT }
    } else if hovered {
        Color32::from_rgb(0x1C, 0x24, 0x33)
    } else {
        Color32::from_rgb(0x15, 0x1B, 0x26)
    };
    ui.painter().rect_filled(rect, Rounding::same(9.0), fill);
    if !accent {
        ui.painter().rect_stroke(rect, Rounding::same(9.0), Stroke::new(1.0_f32, LINE));
    }
    let color = if accent { Color32::WHITE } else { TEXT };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(14.0), color);
    resp
}

fn outline_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    big_button(ui, text, false)
}

fn lighten(c: Color32) -> Color32 {
    Color32::from_rgb(
        (c.r() as u16 + 14).min(255) as u8,
        (c.g() as u16 + 14).min(255) as u8,
        (c.b() as u16 + 14).min(255) as u8,
    )
}
