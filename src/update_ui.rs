//! Kontrol pembaruan di halaman Pengaturan.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui;

use crate::theme::*;
use crate::update::{self, Release};

enum InstallMessage {
    Status(&'static str),
    Finished(Result<(), String>),
}

pub struct Update {
    can_install: bool,
    check: Option<Receiver<Result<Option<Release>, String>>>,
    release: Option<Release>,
    checked: bool,
    error: Option<String>,
    confirm: bool,
    jump: bool,
    install: Option<Receiver<InstallMessage>>,
    progress: &'static str,
    restarting: bool,
    has_result: bool,
}

impl Update {
    pub fn new(ctx: &egui::Context, can_install: bool) -> Self {
        let mut update = Self {
            can_install,
            check: None,
            release: None,
            checked: false,
            error: None,
            confirm: false,
            jump: false,
            install: None,
            progress: "Mengunduh paket pembaruan…",
            restarting: false,
            has_result: false,
        };
        update.check(ctx);
        update
    }

    fn check(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.error = None;
        self.check = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(update::check().map_err(|error| format!("{error:#}")));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(rx) = &self.check {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Pemeriksaan terhenti. Coba lagi.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.check = None;
                match result {
                    Ok(release) => {
                        self.checked = true;
                        self.release = release;
                    }
                    Err(error) => self.error = Some(error),
                }
            }
        }
        if let Some(rx) = &self.install {
            loop {
                let finished = match rx.try_recv() {
                    Ok(InstallMessage::Status(text)) => {
                        self.progress = text;
                        continue;
                    }
                    Ok(InstallMessage::Finished(result)) => result,
                    Err(TryRecvError::Disconnected) => Err("Unduhan terhenti. Coba lagi.".into()),
                    Err(TryRecvError::Empty) => break,
                };
                self.install = None;
                match finished {
                    Ok(()) => {
                        self.restarting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(error) => self.error = Some(error),
                }
                break;
            }
        }
        if self.install.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.restarting
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(release) = &self.release else {
            return false;
        };
        let button = egui::Button::new(
            egui::RichText::new(format!("Pembaruan v{}", release.version)).color(ACCENT),
        )
        .fill(ACCENT_WEAK)
        .stroke(egui::Stroke::NONE)
        .corner_radius(8);
        if ui.add(button).clicked() {
            self.jump = true;
            return true;
        }
        false
    }

    pub fn card(&mut self, ui: &mut egui::Ui, busy: bool, unsaved: bool, has_result: bool) {
        let blockers = [
            (
                !self.can_install,
                "Folder program tidak bisa ditulis. Hubungi admin.",
            ),
            (
                busy,
                "Tunggu sampai perhitungan gaji atau pembuatan slip selesai.",
            ),
            (
                unsaved,
                "Simpan atau batalkan perubahan pengaturan terlebih dahulu.",
            ),
        ];
        let blocked = blockers.iter().any(|(active, _)| *active);
        card(ui, |ui| {
            let title = ui.label(
                egui::RichText::new("Pembaruan program")
                    .family(semibold())
                    .size(17.0),
            );
            if std::mem::take(&mut self.jump) {
                title.scroll_to_me(Some(egui::Align::Center));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(label_kecil("VERSI SEKARANG"));
                ui.label(format!("v{}", update::CURRENT));
                if let Some(release) = &self.release {
                    ui.add_space(12.0);
                    ui.label(label_kecil("VERSI TERBARU"));
                    chip(ui, format!("v{}", release.version), ACCENT, ACCENT_WEAK);
                }
            });
            ui.add_space(8.0);
            if self.check.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(muted("Mengecek GitHub…"));
                });
            } else if let Some(error) = &self.error {
                banner(ui, ERR, ERR_BG, |ui| {
                    ui.label(error);
                });
            } else if self.release.is_none() && self.checked {
                banner(ui, OK, OK_BG, |ui| {
                    ui.label("Program sudah versi terbaru.");
                });
            }
            if self.release.is_some() && blocked {
                banner(ui, WARN, WARN_BG, |ui| {
                    for (active, message) in blockers {
                        if active {
                            ui.label(message);
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.check.is_none(),
                        egui::Button::new("Cek pembaruan").min_size(egui::vec2(0.0, 42.0)),
                    )
                    .clicked()
                {
                    self.check(ui.ctx());
                }
                if self.release.is_some()
                    && ui
                        .add_enabled(
                            !blocked && self.check.is_none(),
                            primary_button("Perbarui & mulai ulang"),
                        )
                        .clicked()
                {
                    self.has_result = has_result;
                    self.confirm = true;
                }
            });
        });
    }

    pub fn modal(&mut self, ctx: &egui::Context) {
        if !self.confirm && self.install.is_none() {
            return;
        }
        let Some(release) = &self.release else { return };
        let response = egui::Modal::new(egui::Id::new("modal_pembaruan"))
            .frame(egui::Frame::new().fill(CARD).corner_radius(12).inner_margin(egui::Margin::same(22)))
            .show(ctx, |ui| {
                ui.set_width(440.0);
                if self.install.is_some() {
                    ui.heading(format!("Memperbarui ke v{}", release.version));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.progress);
                    });
                    ui.label(muted("Biarkan jendela ini terbuka."));
                    return (false, false);
                }
                ui.heading(format!("Perbarui ke v{}?", release.version));
                ui.label("Program akan ditutup lalu dibuka kembali otomatis. File Excel, template, dan pengaturan tetap tersimpan.");
                if self.has_result {
                    ui.label(egui::RichText::new("Ringkasan hasil di layar akan ditutup.").color(WARN));
                }
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let start = ui.add(primary_button("Perbarui sekarang")).clicked();
                    (start, ui.button("Nanti").clicked())
                }).inner
            });
        let (start, cancel) = response.inner;
        if start {
            let release = release.clone();
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            self.confirm = false;
            self.error = None;
            self.install = Some(rx);
            self.progress = "Mengunduh paket pembaruan…";
            thread::spawn(move || {
                let result = update::stage_and_launch(&release, |text| {
                    let _ = tx.send(InstallMessage::Status(text));
                    ctx.request_repaint();
                });
                let _ = tx.send(InstallMessage::Finished(
                    result.map_err(|error| format!("{error:#}")),
                ));
                ctx.request_repaint();
            });
        } else if cancel || response.should_close() {
            self.confirm = false;
        }
    }
}
