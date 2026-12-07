//! Tema tampilan: warna, font, dan komponen kecil (kartu, chip, tombol utama).

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Stroke, TextStyle, Visuals,
};

pub const BG: Color32 = Color32::from_rgb(0xF3, 0xF5, 0xF9);
pub const CARD: Color32 = Color32::WHITE;
pub const BORDER: Color32 = Color32::from_rgb(0xE2, 0xE6, 0xEE);
pub const TEXT: Color32 = Color32::from_rgb(0x1F, 0x29, 0x37);
pub const MUTED: Color32 = Color32::from_rgb(0x6B, 0x72, 0x80);
pub const ACCENT: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const ACCENT_WEAK: Color32 = Color32::from_rgb(0xE0, 0xEA, 0xFF);
pub const OK: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
pub const OK_BG: Color32 = Color32::from_rgb(0xDC, 0xFC, 0xE7);
pub const WARN: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
pub const WARN_BG: Color32 = Color32::from_rgb(0xFE, 0xF3, 0xC7);
pub const ERR: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
pub const ERR_BG: Color32 = Color32::from_rgb(0xFE, 0xE2, 0xE2);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x1E, 0x29, 0x3B);

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn load_font(fonts: &mut FontDefinitions, name: &str, file: &str) -> bool {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    match std::fs::read(std::path::Path::new(&dir).join("Fonts").join(file)) {
        Ok(bytes) => {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            true
        }
        Err(_) => false,
    }
}

pub fn setup(ctx: &egui::Context) {
    // Font: Segoe UI (bawaan Windows) jika ada, dengan font bawaan egui sebagai cadangan.
    let mut fonts = FontDefinitions::default();
    let defaults = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut prop = Vec::new();
    if load_font(&mut fonts, "segoe", "segoeui.ttf") {
        prop.push("segoe".to_string());
    }
    if load_font(&mut fonts, "segoe-symbol", "seguisym.ttf") {
        prop.push("segoe-symbol".to_string());
    }
    let mut bold = Vec::new();
    if load_font(&mut fonts, "segoe-sb", "seguisb.ttf") {
        bold.push("segoe-sb".to_string());
    }
    bold.extend(prop.iter().cloned());
    bold.extend(defaults.iter().cloned());
    prop.extend(defaults);
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(semibold(), bold);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::ThemePreference::Light);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (
                TextStyle::Small,
                FontId::new(12.5, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(15.0, FontFamily::Proportional),
            ),
            (TextStyle::Heading, FontId::new(24.0, semibold())),
            (
                TextStyle::Monospace,
                FontId::new(13.5, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.combo_width = 200.0;

        let mut v = Visuals::light();
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = Color32::WHITE; // latar text box
        v.faint_bg_color = Color32::from_rgb(0xF7, 0xF8, 0xFB);
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT_WEAK;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        let r = CornerRadius::same(6);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.bg_fill = Color32::from_rgb(0xF1, 0xF3, 0xF7);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xF1, 0xF3, 0xF7);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0xE8, 0xEE, 0xFB);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE8, 0xEE, 0xFB);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xA9, 0xC1, 0xF5));
        v.widgets.active.bg_fill = ACCENT_WEAK;
        v.widgets.active.weak_bg_fill = ACCENT_WEAK;
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        style.visuals = v;
    });
}

/// Menampilkan frame selebar ruang yang tersedia (memperhitungkan margin & border).
pub fn full<R>(ui: &mut egui::Ui, frame: Frame, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let w = ui.available_width() - frame.inner_margin.sum().x - 2.0 * frame.stroke.width;
    frame
        .show(ui, |ui| {
            ui.set_width(w.max(0.0));
            add(ui)
        })
        .inner
}

/// Kartu putih dengan border tipis, lebar penuh.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let f = Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18));
    full(ui, f, add)
}

/// Kotak pesan berwarna (info / peringatan / error).
pub fn banner(ui: &mut egui::Ui, fg: Color32, bg: Color32, add: impl FnOnce(&mut egui::Ui)) {
    let f = Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 10));
    full(ui, f, |ui| {
        ui.visuals_mut().override_text_color = Some(fg);
        add(ui);
    });
}

pub fn chip(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    fg: Color32,
    bg: Color32,
) -> egui::Response {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text.into()).color(fg).size(13.0))
        })
        .response
}

/// Judul langkah: lingkaran nomor (hijau ✔ jika selesai) + judul + keterangan.
pub fn step_header(ui: &mut egui::Ui, nomor: usize, judul: &str, ket: &str, selesai: bool) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
        let (fill, teks) = if selesai {
            (OK, "✔".to_string())
        } else {
            (ACCENT, nomor.to_string())
        };
        ui.painter().circle_filled(rect.center(), 15.0, fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            teks,
            FontId::new(14.0, semibold()),
            Color32::WHITE,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(RichText::new(judul).family(semibold()).size(17.0));
            if !ket.is_empty() {
                ui.label(RichText::new(ket).color(MUTED).size(13.0));
            }
        });
    });
    ui.add_space(6.0);
}

pub fn section_title(ui: &mut egui::Ui, judul: &str, ket: &str) {
    ui.label(RichText::new(judul).family(semibold()).size(17.0));
    if !ket.is_empty() {
        ui.label(RichText::new(ket).color(MUTED).size(13.0));
    }
    ui.add_space(4.0);
}

pub fn primary_button(teks: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(teks.to_string())
            .color(Color32::WHITE)
            .family(semibold())
            .size(16.0),
    )
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(8))
    .min_size(egui::vec2(240.0, 42.0))
}

pub fn muted(teks: impl Into<String>) -> RichText {
    RichText::new(teks.into()).color(MUTED).size(13.0)
}

pub fn label_kecil(teks: &str) -> RichText {
    RichText::new(teks)
        .color(MUTED)
        .size(12.5)
        .family(semibold())
}
