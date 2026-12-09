//! Pembaruan executable Windows dari rilis publik GitHub.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use eframe::egui;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows_sys::core::BOOL;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WAIT_OBJECT_0},
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
};

use crate::{config::TEMPLATE_SLIP, theme};

const REPO: &str = "Jonathanl04/KKG-ProgramGaji";
const EXE: &str = "program-gaji.exe";
const PENDING_EXE: &str = "versi-baru.exe";
const BACKUP_EXE: &str = "versi-lama.exe";
const PENDING_TEMPLATE: &str = "template-baru.xlsx";
const BACKUP_TEMPLATE: &str = "template-lama.xlsx";
const HELPER_EXE: &str = "pembaruan.exe";
const STAGE_PREFIX: &str = ".pembaruan-gaji-";
const READY: &str = "siap";
const MAX_SIZE: u64 = 150 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(100);
const START_TIMEOUT: Duration = Duration::from_secs(30);
const HELPER_ARG: &str = "--pasang-pembaruan";
const CLEANUP_ARG: &str = "--bersihkan-pembaruan";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct Release {
    pub version: Version,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

fn select_release(release: GitHubRelease, current: &Version) -> Result<Option<Release>> {
    let tag = release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(&tag))
        .context("Tag rilis GitHub bukan versi yang valid")?;
    if !version.pre.is_empty() || version.cmp_precedence(current).is_le() {
        return Ok(None);
    }

    let package = format!("Program-Gaji-KKG-{tag}-windows-x64.zip");
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == package)
        .with_context(|| format!("Paket Windows x64 tidak ditemukan untuk v{version}"))?;
    let url = format!("https://github.com/{REPO}/releases/download/{tag}/{package}");
    ensure!(
        asset.browser_download_url == url,
        "Alamat unduhan tidak valid"
    );
    ensure!(
        (1..=MAX_SIZE).contains(&asset.size),
        "Ukuran paket tidak valid"
    );
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("SHA-256 paket tidak tersedia di GitHub")?
        .to_ascii_lowercase();
    Ok(Some(Release {
        version,
        url,
        size: asset.size,
        sha256,
    }))
}

fn http(timeout: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(timeout))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

pub fn check() -> Result<Option<Release>> {
    check_from(&Version::parse(CURRENT)?)
}

fn check_from(current: &Version) -> Result<Option<Release>> {
    let mut response = http(Duration::from_secs(15))
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("User-Agent", format!("Program-Gaji-KKG/{CURRENT}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("Gagal mengecek GitHub")?;
    let json = response
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_vec()?;
    select_release(serde_json::from_slice(&json)?, current)
}

pub fn stage_and_launch(release: &Release, report: impl Fn(&'static str)) -> Result<()> {
    let current = std::env::current_exe()?;
    let folder = current.parent().context("Folder program tidak ditemukan")?;
    let stage = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(folder)
        .context("Folder program tidak bisa ditulis. Hubungi admin")?;
    download(release, stage.path(), &report)?;
    report("Membuka jendela pemasangan…");
    launch_helper(stage, &current)
}

fn download(release: &Release, stage: &Path, report: impl Fn(&'static str)) -> Result<()> {
    let mut zip = tempfile::tempfile_in(stage)?;
    let response = http(Duration::from_secs(120))
        .get(&release.url)
        .header("User-Agent", format!("Program-Gaji-KKG/{CURRENT}"))
        .call()
        .context("Gagal mengunduh paket GitHub")?;
    let size = io::copy(
        &mut response.into_body().into_reader().take(release.size + 1),
        &mut zip,
    )?;
    ensure!(size == release.size, "Ukuran paket unduhan tidak cocok");

    report("Memeriksa file unduhan…");
    verify_and_extract(zip, stage, &release.sha256)
}

fn verify_and_extract(mut zip: File, folder: &Path, expected: &str) -> Result<()> {
    use std::io::Seek;

    zip.rewind()?;
    let mut hash = Sha256::new();
    io::copy(&mut zip, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "SHA-256 unduhan tidak cocok"
    );
    let mut archive = zip::ZipArchive::new(zip).context("Paket ZIP tidak valid")?;
    for (name, staged) in [(EXE, PENDING_EXE), (TEMPLATE_SLIP, PENDING_TEMPLATE)] {
        let mut file = archive
            .by_name(name)
            .with_context(|| format!("{name} tidak ditemukan di paket"))?;
        let size = file.size();
        ensure!(
            file.is_file() && (1..=MAX_SIZE).contains(&size),
            "{name} di paket tidak valid"
        );
        let mut out = File::create(folder.join(staged))?;
        ensure!(
            io::copy(&mut file.by_ref().take(size + 1), &mut out)? == size,
            "Ukuran {name} tidak cocok"
        );
        out.sync_all()?;
    }
    Ok(())
}

fn launch_helper(stage: tempfile::TempDir, current: &Path) -> Result<()> {
    let helper = stage.path().join(HELPER_EXE);
    fs::copy(current, &helper)?;
    let mut child = Command::new(helper)
        .arg(HELPER_ARG)
        .arg(process::id().to_string())
        .arg(
            current
                .file_name()
                .context("Nama executable tidak ditemukan")?,
        )
        .spawn()
        .context("Jendela pemasangan gagal dibuka")?;

    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            bail!("Jendela pemasangan tertutup sebelum siap");
        }
        if stage.path().join(READY).is_file() {
            let _ = stage.keep();
            return Ok(());
        }
        if start.elapsed() >= START_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Jendela pemasangan tidak siap tepat waktu");
        }
        thread::sleep(POLL);
    }
}

pub fn instance_lock(folder: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(".program-gaji.lock"))
}

fn process_handle(pid: u32) -> io::Result<OwnedHandle> {
    // Open once so PID reuse can't make the helper wait for the wrong process.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn wait_for_exit(handle: &OwnedHandle, timeout: Duration) -> bool {
    unsafe {
        WaitForSingleObject(handle.as_raw_handle(), timeout.as_millis() as u32) == WAIT_OBJECT_0
    }
}

fn window_visible(pid: u32) -> bool {
    unsafe extern "system" fn visit(window: HWND, param: LPARAM) -> BOOL {
        // EnumWindows calls this synchronously while state is still borrowed.
        let (pid, found) = unsafe { &mut *(param as *mut (u32, bool)) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == *pid && unsafe { IsWindowVisible(window) } != 0 {
            *found = true;
            return 0;
        }
        1
    }
    let mut state = (pid, false);
    unsafe { EnumWindows(Some(visit), &mut state as *mut _ as LPARAM) };
    state.1
}

fn cleanup_arg(stage: &Path, command: &mut Command) {
    command
        .arg(CLEANUP_ARG)
        .arg(process::id().to_string())
        .arg(stage);
}

fn restart(exe: &Path, stage: &Path) -> io::Result<Child> {
    let mut command = Command::new(exe);
    cleanup_arg(stage, &mut command);
    command.spawn()
}

fn wait_for_window(child: &mut Child) -> Result<()> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            bail!("Versi baru langsung tertutup ({status})");
        }
        if window_visible(child.id()) {
            return Ok(());
        }
        if start.elapsed() >= START_TIMEOUT {
            child.kill().context("Versi baru tidak bisa dihentikan")?;
            child.wait()?;
            bail!("Jendela versi baru tidak muncul tepat waktu");
        }
        thread::sleep(POLL);
    }
}

enum Progress {
    Step(f32, &'static str),
    Done,
    Error(String),
}

fn restore_template(stage: &Path, template: &Path) -> io::Result<()> {
    let backup = stage.join(BACKUP_TEMPLATE);
    if backup.try_exists()? {
        fs::rename(backup, template)
    } else {
        fs::remove_file(template)
    }
}

fn replace_files(
    stage: &Path,
    target: &Path,
    template: &Path,
    safe_to_clean: &mut bool,
) -> Result<()> {
    fs::copy(target, stage.join(BACKUP_EXE)).context("Cadangan executable gagal dibuat")?;
    if let Some(folder) = template.parent() {
        fs::create_dir_all(folder).context("Folder template tidak bisa dibuat")?;
    }
    if template.try_exists()? {
        fs::copy(template, stage.join(BACKUP_TEMPLATE))
            .context("Cadangan template gagal dibuat")?;
    }
    fs::rename(stage.join(PENDING_TEMPLATE), template).context("Template tidak bisa diganti")?;
    if let Err(error) = fs::rename(stage.join(PENDING_EXE), target) {
        if let Err(restore) = restore_template(stage, template) {
            *safe_to_clean = false;
            bail!("Executable tidak bisa diganti: {error}. Template gagal dipulihkan: {restore}. Cadangan: {}", stage.display());
        }
        return Err(error).context("Executable tidak bisa diganti");
    }
    Ok(())
}

fn install(
    parent: OwnedHandle,
    stage: &Path,
    target: &Path,
    step: impl Fn(f32, &'static str),
) -> Result<()> {
    let start = Instant::now();
    while !window_visible(process::id()) {
        ensure!(
            start.elapsed() < START_TIMEOUT,
            "Jendela pemasangan tidak tampil"
        );
        thread::sleep(POLL);
    }
    fs::write(stage.join(READY), [])?;
    ensure!(
        wait_for_exit(&parent, START_TIMEOUT),
        "Program lama belum ditutup"
    );
    step(0.50, "Mengganti program dan template…");

    let folder = target.parent().context("Folder program tidak ditemukan")?;
    let template = folder.join(TEMPLATE_SLIP);
    let backup = stage.join(BACKUP_EXE);
    let mut safe_to_clean = true;
    let replaced = (|| -> Result<()> {
        let lock = instance_lock(folder).context("Folder program tidak bisa ditulis")?;
        lock.try_lock()
            .context("Program Gaji masih terbuka di sesi lain")?;
        // Periksa lagi setelah penguncian. Sesi lain mungkin baru selesai memperbarui.
        let same = |path: &Path| -> Result<_> {
            let mut hash = Sha256::new();
            io::copy(&mut File::open(path)?, &mut hash)?;
            Ok(hash.finalize())
        };
        ensure!(
            same(target)? == same(&stage.join(HELPER_EXE))?,
            "Versi terpasang sudah berubah di sesi lain"
        );
        replace_files(stage, target, &template, &mut safe_to_clean)
    })();
    if let Err(err) = replaced {
        let reopened = if safe_to_clean {
            restart(target, stage)
        } else {
            Command::new(target).spawn()
        };
        return match reopened {
            Ok(_) => Err(err.context("Pembaruan ditunda. Program dibuka kembali")),
            Err(reopen) => Err(err.context(format!("Program gagal dibuka kembali: {reopen}"))),
        };
    }

    step(0.75, "Membuka program baru…");
    if let Err(err) = restart(target, stage)
        .map_err(anyhow::Error::from)
        .and_then(|mut child| wait_for_window(&mut child))
    {
        step(0.75, "Mengembalikan versi sebelumnya…");
        let lock = instance_lock(folder)?;
        lock.try_lock().with_context(|| {
            format!(
                "Versi sebelumnya tersimpan di {}. {err:#}",
                backup.display()
            )
        })?;
        fs::rename(&backup, target).with_context(|| {
            format!("Gagal memulihkan cadangan di {}. {err:#}", backup.display())
        })?;
        restore_template(stage, &template).with_context(|| {
            format!(
                "Gagal memulihkan template. Cadangan: {}. {err:#}",
                stage.display()
            )
        })?;
        drop(lock);
        restart(target, stage).context("Versi sebelumnya dipulihkan, tetapi gagal dibuka")?;
        return Err(err.context("Pembaruan gagal. Versi sebelumnya dibuka kembali"));
    }
    Ok(())
}

struct HelperWindow {
    job: Option<(OwnedHandle, PathBuf, PathBuf)>,
    rx: Receiver<Progress>,
    tx: Option<Sender<Progress>>,
    progress: f32,
    message: &'static str,
    error: Option<String>,
    done: Option<Instant>,
}

impl eframe::App for HelperWindow {
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some((parent, stage, target)) = self.job.take() {
            let tx = self.tx.take().expect("sender available for helper job");
            let repaint = ctx.clone();
            thread::spawn(move || {
                let result = install(parent, &stage, &target, |fraction, text| {
                    let _ = tx.send(Progress::Step(fraction, text));
                    repaint.request_repaint();
                });
                let _ = tx.send(match result {
                    Ok(()) => Progress::Done,
                    Err(err) => Progress::Error(format!("{err:#}")),
                });
                repaint.request_repaint();
            });
        }

        while let Ok(status) = self.rx.try_recv() {
            match status {
                Progress::Step(fraction, text) => {
                    self.progress = fraction;
                    self.message = text;
                }
                Progress::Done => {
                    self.progress = 1.0;
                    self.message = "Program baru sudah terbuka.";
                    self.done = Some(Instant::now());
                }
                Progress::Error(error) => self.error = Some(error),
            }
        }
        if self.error.is_none()
            && self.done.is_none()
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let Some(done) = self.done {
            let remaining = Duration::from_millis(700).saturating_sub(done.elapsed());
            if remaining.is_zero() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(remaining);
            }
        }

        egui::CentralPanel::default().show(ui, |ui| {
            theme::card(ui, |ui| {
                ui.heading("Memperbarui Program Gaji");
                ui.add_space(8.0);
                if let Some(error) = &self.error {
                    theme::banner(ui, theme::ERR, theme::ERR_BG, |ui| {
                        ui.label(error);
                    });
                    ui.add_space(6.0);
                    if ui.button("Tutup").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else {
                    ui.add(
                        egui::ProgressBar::new(self.progress).desired_width(ui.available_width()),
                    );
                    ui.label(self.message);
                    ui.label(theme::muted("Biarkan jendela ini terbuka."));
                }
            });
        });
    }
}

pub fn helper_mode() -> Option<eframe::Result> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.as_os_str() != HELPER_ARG {
        return None;
    }
    let pid = args.next()?.to_str()?.parse().ok()?;
    let filename = PathBuf::from(args.next()?);
    if filename.file_name() != Some(filename.as_os_str()) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let stage = exe.parent()?.to_path_buf();
    if exe.file_name() != Some(OsStr::new(HELPER_EXE)) || !is_stage(&stage) {
        return None;
    }
    let target = stage.parent()?.join(filename);
    let parent = process_handle(pid).ok()?;
    let (tx, rx) = mpsc::channel();
    let options = eframe::NativeOptions {
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([460.0, 215.0])
            .with_resizable(false)
            .with_minimize_button(false)
            .with_always_on_top(),
        // Jendela pemasangan selalu ukuran tetap: jangan pakai atau simpan state jendela.
        // File ini tidak pernah ditulis, jadi folder stage tetap bisa dihapus.
        persist_window: false,
        persistence_path: Some(stage.join("jendela.ron")),
        ..Default::default()
    };
    Some(eframe::run_native(
        "Memperbarui Program Gaji",
        options,
        Box::new(move |cc| {
            theme::setup(&cc.egui_ctx);
            Ok(Box::new(HelperWindow {
                job: Some((parent, stage, target)),
                rx,
                tx: Some(tx),
                progress: 0.25,
                message: "Menunggu program lama ditutup…",
                done: None,
                error: None,
            }))
        }),
    ))
}

fn is_stage(folder: &Path) -> bool {
    folder
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.starts_with(STAGE_PREFIX))
}

pub fn cleanup_after_restart(install_dir: &Path) {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(CLEANUP_ARG)) {
        return;
    }
    let Some(pid) = args.next().and_then(|pid| pid.to_str()?.parse().ok()) else {
        return;
    };
    let Some(stage) = args.next().map(PathBuf::from) else {
        return;
    };
    if stage.parent() != Some(install_dir) || !is_stage(&stage) {
        return;
    }
    let helper = process_handle(pid);
    thread::spawn(move || {
        if let Ok(handle) = helper {
            if !wait_for_exit(&handle, Duration::from_secs(180)) {
                return;
            }
        }
        for name in [
            HELPER_EXE,
            BACKUP_EXE,
            PENDING_EXE,
            BACKUP_TEMPLATE,
            PENDING_TEMPLATE,
            READY,
        ] {
            let _ = fs::remove_file(stage.join(name));
        }
        let _ = fs::remove_dir(stage);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_versions_that_are_not_newer_stable_releases() {
        for tag in ["v1.2.0", "v1.1.9", "v1.2.0+build", "v2.0.0-beta.1"] {
            let release = GitHubRelease {
                tag_name: tag.into(),
                assets: vec![],
            };
            assert!(select_release(release, &Version::new(1, 2, 0))
                .unwrap()
                .is_none());
        }
    }

    #[test]
    fn rejects_bad_digest_before_writing_an_executable() {
        let folder = tempfile::tempdir().unwrap();
        let zip = tempfile::tempfile().unwrap();
        assert!(verify_and_extract(zip, folder.path(), &"0".repeat(64)).is_err());
        assert!(!folder.path().join(PENDING_EXE).exists());
    }

    #[test]
    fn installer_cannot_lock_a_running_installation() {
        let folder = tempfile::tempdir().unwrap();
        let app = instance_lock(folder.path()).unwrap();
        app.try_lock_shared().unwrap();
        let installer = instance_lock(folder.path()).unwrap();
        assert!(matches!(
            installer.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(app);
        installer.try_lock().unwrap();
    }

    #[test]
    fn replaces_both_files_and_can_restore_the_previous_pair() {
        let folder = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(folder.path()).unwrap();
        let exe = folder.path().join(EXE);
        let template = folder.path().join(TEMPLATE_SLIP);
        fs::create_dir_all(template.parent().unwrap()).unwrap();
        fs::write(&exe, b"old exe").unwrap();
        fs::write(&template, b"old template").unwrap();
        fs::write(stage.path().join(PENDING_EXE), b"new exe").unwrap();
        fs::write(stage.path().join(PENDING_TEMPLATE), b"new template").unwrap();

        replace_files(stage.path(), &exe, &template, &mut true).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new exe");
        assert_eq!(fs::read(&template).unwrap(), b"new template");

        fs::rename(stage.path().join(BACKUP_EXE), &exe).unwrap();
        restore_template(stage.path(), &template).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"old exe");
        assert_eq!(fs::read(&template).unwrap(), b"old template");
    }

    #[test]
    fn failed_exe_install_restores_or_removes_the_template() {
        for previously_installed in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let stage = tempfile::tempdir_in(folder.path()).unwrap();
            let exe = folder.path().join(EXE);
            let template = folder.path().join(TEMPLATE_SLIP);
            fs::write(&exe, b"old exe").unwrap();
            if previously_installed {
                fs::create_dir_all(template.parent().unwrap()).unwrap();
                fs::write(&template, b"old template").unwrap();
            }
            fs::write(stage.path().join(PENDING_TEMPLATE), b"new template").unwrap();

            let mut safe_to_clean = true;
            assert!(replace_files(stage.path(), &exe, &template, &mut safe_to_clean).is_err());
            assert!(safe_to_clean);
            assert_eq!(fs::read(&exe).unwrap(), b"old exe");
            if previously_installed {
                assert_eq!(fs::read(&template).unwrap(), b"old template");
            } else {
                assert!(!template.exists());
            }
        }
    }

    #[test]
    #[ignore = "requires access to public GitHub Releases"]
    fn downloads_and_extracts_latest_public_package() {
        let release = check_from(&Version::new(0, 0, 0)).unwrap().unwrap();
        let folder = tempfile::tempdir().unwrap();
        download(&release, folder.path(), |_| {}).unwrap();
        let mut exe = File::open(folder.path().join(PENDING_EXE)).unwrap();
        let mut signature = [0; 2];
        exe.read_exact(&mut signature).unwrap();
        assert_eq!(&signature, b"MZ");
        let mut template = File::open(folder.path().join(PENDING_TEMPLATE)).unwrap();
        template.read_exact(&mut signature).unwrap();
        assert_eq!(&signature, b"PK");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
