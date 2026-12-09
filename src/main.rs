#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod calc;
mod config;
mod input;
mod output;
mod proses;
mod slip;
mod theme;
#[cfg(all(windows, target_arch = "x86_64"))]
mod update;
#[cfg(all(windows, target_arch = "x86_64"))]
mod update_ui;

fn main() -> eframe::Result {
    #[cfg(all(windows, target_arch = "x86_64"))]
    if let Some(result) = update::helper_mode() {
        return result;
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    let install_lock = {
        let exe = std::env::current_exe().ok();
        let folder = exe.as_deref().and_then(std::path::Path::parent);
        let lock = folder.and_then(|folder| update::instance_lock(folder).ok());
        match lock.map(|file| file.try_lock_shared().map(|()| file)) {
            Some(Ok(file)) => {
                if let Some(folder) = folder {
                    update::cleanup_after_restart(folder);
                }
                Some(file)
            }
            Some(Err(std::fs::TryLockError::WouldBlock)) => {
                rfd::MessageDialog::new()
                    .set_title("Program Gaji KKG")
                    .set_description(
                        "Pembaruan sedang dipasang. Coba buka program lagi setelah selesai.",
                    )
                    .show();
                return Ok(());
            }
            _ => None,
        }
    };

    let icon = std::sync::Arc::new(
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/program-gaji-kkg-icon.png"))
            .expect("Logo program harus berupa PNG yang valid"),
    );
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Program Gaji KKG")
            .with_icon(icon.clone())
            .with_inner_size([1180.0, 860.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Program Gaji KKG",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                &icon,
                #[cfg(all(windows, target_arch = "x86_64"))]
                install_lock.is_some(),
            )))
        }),
    )
}
