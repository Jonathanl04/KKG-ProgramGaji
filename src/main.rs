#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod calc;
mod config;
mod input;
mod output;
mod proses;
mod slip;
mod theme;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Program Gaji KKG")
            .with_inner_size([1180.0, 860.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Program Gaji KKG",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
