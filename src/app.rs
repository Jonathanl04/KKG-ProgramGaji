//! Tampilan (UI) program.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use chrono::{Local, NaiveDate};
use eframe::egui::{self, Color32, RichText, Stroke, StrokeKind};

use crate::calc::{InputGrup, Periode};
use crate::config::{Config, FileKerja, GrupJadwal, HadirHariLibur, JenisFile, Profil, NAMA_HARI};
use crate::input::{baca_absensi, baca_karyawan, normalisasi_nama, perlu_password, Absensi};
use crate::proses::{format_rupiah, proses, Laporan, Permintaan, RingkasanFile};
use crate::slip::buat_slip;
use crate::theme::{self, *};

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(PartialEq, Clone, Copy)]
enum Halaman {
    Hitung,
    Slip,
    Pengaturan,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Info,
    Ok,
    Warn,
    Err,
}

#[derive(Clone)]
enum StatusFile {
    Memeriksa,
    PerluPassword,
    Ok { jumlah: usize, cocok: Option<usize> },
    Gagal(String),
}

enum Pesan {
    Proses(Result<Laporan, String>),
    Cek {
        path: String,
        gen: u64,
        status: StatusFile,
    },
    Slip(Vec<(PathBuf, Result<(PathBuf, usize), String>)>),
}

struct HasilProses {
    waktu: String,
    folder: PathBuf,
    ringkasan: Vec<RingkasanFile>,
    peringatan: Vec<String>,
}

pub struct App {
    cfg: Config,
    logo: egui::TextureHandle,
    sesi_remote: bool,
    halaman: Halaman,
    password: String,
    lihat_password: bool,
    absensi: Option<Arc<Absensi>>,
    absensi_error: Option<String>,
    dari: String,
    sampai: String,
    libur: BTreeSet<NaiveDate>,
    libur_input: String,
    libur_error: bool,
    input_grup: HashMap<String, (u32, u32)>,
    auto_grup: HashMap<String, (u32, u32)>,
    status_file: HashMap<String, (u64, StatusFile)>,
    gen: u64,
    log: Vec<(Level, String)>,
    tampil_log: bool,
    tx: Sender<Pesan>,
    rx: Receiver<Pesan>,
    sedang_proses: bool,
    hasil: Option<HasilProses>,
    tampil_hasil: bool,
    proses_error: Option<String>,
    slip_files: Vec<(bool, PathBuf)>,
    sedang_slip: bool,
    slip_hasil: Vec<(PathBuf, Result<(PathBuf, usize), String>)>,
    tersimpan: String,
    /// File kerja yang terakhir disimpan untuk pengguna ini (RemoteApp).
    file_kerja: FileKerja,
    status_simpan: Option<(Level, String)>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    update: crate::update_ui::Update,
}

const FMT_TGL: &str = "%d/%m/%Y";

fn parse_tgl(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    ["%d/%m/%Y", "%d-%m-%Y", "%Y-%m-%d", "%d/%m/%y", "%d.%m.%Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(s, f).ok())
}

fn buka(p: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}

fn nama_file(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string())
}

fn sesi_remote() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
        return unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 };
    }
    #[cfg(not(windows))]
    false
}

fn path_komputer_pengguna(path: &Path) -> bool {
    use std::path::{Component, Prefix};

    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => {
                server.eq_ignore_ascii_case("tsclient")
            }
            _ => false,
        },
        _ => false,
    }
}

/// Path untuk ditampilkan: `\\tsclient\C\Hasil` → `C:\Hasil` (lokasi di komputer pengguna).
fn tampil_path(path: &Path) -> String {
    use std::path::{Component, Prefix};

    let mut parts = path.components();
    if let Some(Component::Prefix(prefix)) = parts.next() {
        if let Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) = prefix.kind() {
            let share = share.to_string_lossy();
            let mut huruf = share.chars();
            if let (Some(drive), None) = (huruf.next(), huruf.next()) {
                if server.eq_ignore_ascii_case("tsclient") && drive.is_ascii_alphabetic() {
                    let sisa: PathBuf = parts.filter(|c| *c != Component::RootDir).collect();
                    return format!(r"{}:\{}", drive.to_ascii_uppercase(), sisa.display());
                }
            }
        }
    }
    path.display().to_string()
}

/// Bagian konfigurasi yang dianggap "pengaturan" (tanpa path file yang sering berganti).
fn sidik_pengaturan(c: &Config) -> String {
    let mut c = c.clone();
    c.lupakan_file_kerja();
    toml::to_string(&c).unwrap_or_default()
}

/// Memendekkan teks panjang (mis. path) dari depan.
fn singkat(s: &str, maks: usize) -> String {
    let n = s.chars().count();
    if n <= maks {
        s.to_string()
    } else {
        format!("…{}", s.chars().skip(n - maks + 1).collect::<String>())
    }
}

fn kunci(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        icon: &egui::IconData,
        #[cfg(all(windows, target_arch = "x86_64"))] can_update: bool,
    ) -> Self {
        theme::setup(&cc.egui_ctx);
        let logo = cc.egui_ctx.load_texture(
            "logo-program-gaji",
            egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            ),
            egui::TextureOptions::LINEAR,
        );
        let (mut cfg, err) = Config::load();
        let sesi_remote = sesi_remote();
        let mut file_kerja = None;
        if sesi_remote {
            // Path di program-gaji.toml milik bersama; pakai file kerja milik pengguna ini.
            cfg.lupakan_file_kerja();
            let simpanan = FileKerja::load();
            simpanan.terapkan(&mut cfg, |p, _| path_komputer_pengguna(p));
            file_kerja = Some(simpanan);
        }
        let hilang = cfg.mulai_sesi(|p, folder| if folder { p.is_dir() } else { p.is_file() });
        // RemoteApp: dibandingkan dengan isi file apa adanya, supaya versi yang sudah
        // dibersihkan langsung disimpan pada frame pertama.
        let file_kerja = file_kerja.unwrap_or_else(|| FileKerja::dari(&cfg));
        let (tx, rx) = channel();
        let tersimpan = sidik_pengaturan(&cfg);
        let mut app = Self {
            cfg,
            logo,
            sesi_remote,
            halaman: Halaman::Hitung,
            password: String::new(),
            lihat_password: false,
            absensi: None,
            absensi_error: None,
            dari: String::new(),
            sampai: String::new(),
            libur: BTreeSet::new(),
            libur_input: String::new(),
            libur_error: false,
            input_grup: HashMap::new(),
            auto_grup: HashMap::new(),
            status_file: HashMap::new(),
            gen: 0,
            log: Vec::new(),
            tampil_log: false,
            tx,
            rx,
            sedang_proses: false,
            hasil: None,
            tampil_hasil: false,
            proses_error: None,
            slip_files: Vec::new(),
            sedang_slip: false,
            slip_hasil: Vec::new(),
            tersimpan,
            file_kerja,
            status_simpan: None,
            #[cfg(all(windows, target_arch = "x86_64"))]
            update: crate::update_ui::Update::new(&cc.egui_ctx, can_update),
        };
        if let Some(e) = err {
            app.catat(Level::Warn, e);
        }
        for nama in hilang {
            app.catat(
                Level::Warn,
                format!(
                    "File karyawan {nama} tidak ditemukan lagi (dipindah/dihapus), pilih ulang."
                ),
            );
        }
        app.cek_semua_file(&cc.egui_ctx);
        app
    }

    fn catat(&mut self, level: Level, m: impl Into<String>) {
        self.log.push((
            level,
            format!("[{}] {}", Local::now().format("%H:%M:%S"), m.into()),
        ));
    }

    fn pilih_absensi(&mut self, path: &Path) {
        self.cfg.file_absensi = path.display().to_string();
        if let Some(folder) = path.parent() {
            self.cfg.folder_absensi = folder.display().to_string();
        }
    }

    /// RemoteApp: simpan file kerja ke profil pengguna begitu ada yang berubah.
    fn simpan_file_kerja(&mut self) {
        if !self.sesi_remote {
            return;
        }
        let sekarang = FileKerja::dari(&self.cfg);
        if sekarang == self.file_kerja {
            return;
        }
        if let Err(e) = sekarang.save() {
            self.catat(
                Level::Warn,
                format!("Pilihan file tidak bisa diingat: {e:#}"),
            );
        }
        self.file_kerja = sekarang;
    }

    fn dialog_file_kerja(&self, awal: Option<&Path>) -> rfd::FileDialog {
        let dir = awal
            .filter(|p| (!self.sesi_remote || path_komputer_pengguna(p)) && p.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| {
                if !self.sesi_remote {
                    return None;
                }
                (b'C'..=b'Z')
                    .chain(b'A'..=b'B')
                    .map(|drive| PathBuf::from(format!(r"\\tsclient\{}\", char::from(drive))))
                    .find(|p| p.is_dir())
            });
        let dialog = rfd::FileDialog::new();
        match dir {
            Some(dir) => dialog.set_directory(dir),
            None => dialog,
        }
    }

    fn terima_path_kerja(&mut self, path: &Path) -> bool {
        if self.sesi_remote && !path_komputer_pengguna(path) {
            self.catat(Level::Warn, "Pilih file atau folder dari drive komputer Anda (\\\\tsclient). Pastikan pengalihan drive RemoteApp aktif.");
            return false;
        }
        true
    }

    fn periode(&self) -> Option<Periode> {
        let dari = parse_tgl(&self.dari)?;
        let sampai = parse_tgl(&self.sampai)?;
        (dari <= sampai).then(|| Periode {
            dari,
            sampai,
            libur: self.libur.clone(),
        })
    }

    fn muat_absensi(&mut self, ctx: &egui::Context) {
        match baca_absensi(Path::new(&self.cfg.file_absensi)) {
            Ok(a) => {
                if let (Some(min), Some(max)) = (a.waktu_min, a.waktu_max) {
                    self.dari = min.date().format(FMT_TGL).to_string();
                    self.sampai = max.date().format(FMT_TGL).to_string();
                }
                self.catat(
                    Level::Ok,
                    format!(
                        "Absensi dimuat: {} tap, {} nama ({} s/d {})",
                        a.jumlah_baris,
                        a.per_nama.len(),
                        self.dari,
                        self.sampai
                    ),
                );
                self.absensi = Some(Arc::new(a));
                self.absensi_error = None;
                self.hitung_hari_kerja(true);
            }
            Err(e) => {
                self.absensi = None;
                let m = format!("{e:#}");
                self.catat(Level::Err, format!("Gagal membaca absensi: {m}"));
                self.absensi_error = Some(m);
            }
        }
        self.cek_semua_file(ctx);
    }

    /// Menghitung HK/PH otomatis. `timpa` = juga menimpa nilai yang diubah manual.
    fn hitung_hari_kerja(&mut self, timpa: bool) {
        let Some(p) = self.periode() else { return };
        for g in &self.cfg.grup {
            let hk = p.jumlah_hari_kerja(g);
            let lama_auto = self.auto_grup.get(&g.nama).copied();
            let sekarang = self.input_grup.get(&g.nama).copied();
            // Nilai manual dipertahankan kecuali diminta menimpa.
            let manual = matches!((lama_auto, sekarang), (Some(a), Some(s)) if a != s);
            if timpa || !manual {
                self.input_grup.insert(g.nama.clone(), (hk, hk));
            }
            self.auto_grup.insert(g.nama.clone(), (hk, hk));
        }
    }

    fn cek_semua_file(&mut self, ctx: &egui::Context) {
        let files: Vec<String> = self
            .cfg
            .profil
            .iter()
            .map(|p| p.file.clone())
            .filter(|f| !f.is_empty())
            .collect();
        for f in files {
            self.cek_file(ctx, f);
        }
    }

    /// Memeriksa file karyawan di thread terpisah (dekripsi bisa memakan waktu).
    fn cek_file(&mut self, ctx: &egui::Context, path: String) {
        self.gen += 1;
        let gen = self.gen;
        let p = PathBuf::from(&path);
        if !p.exists() {
            self.status_file.insert(
                path,
                (gen, StatusFile::Gagal("File tidak ditemukan".into())),
            );
            return;
        }
        if perlu_password(&p) && self.password.is_empty() {
            self.status_file
                .insert(path, (gen, StatusFile::PerluPassword));
            return;
        }
        self.status_file
            .insert(path.clone(), (gen, StatusFile::Memeriksa));
        let pwd = self.password.clone();
        let abaikan = self.cfg.aturan.nama_abaikan_kapital;
        let nama_absen: Option<HashSet<String>> = self.absensi.as_ref().map(|a| {
            a.per_nama
                .keys()
                .map(|n| normalisasi_nama(n, abaikan))
                .collect()
        });
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let status = match baca_karyawan(&p, &pwd) {
                Ok(fk) => StatusFile::Ok {
                    jumlah: fk.karyawan.len(),
                    cocok: nama_absen.map(|set| {
                        fk.karyawan
                            .iter()
                            .filter(|k| set.contains(&normalisasi_nama(&k.nama, abaikan)))
                            .count()
                    }),
                },
                Err(e) => {
                    let m = format!("{e:#}");
                    StatusFile::Gagal(if m.contains("password") {
                        "Password salah".into()
                    } else {
                        m
                    })
                }
            };
            let _ = tx.send(Pesan::Cek { path, gen, status });
            ctx.request_repaint();
        });
    }

    fn set_file_profil(&mut self, ctx: &egui::Context, idx: usize, path: PathBuf) {
        let s = path.display().to_string();
        self.cfg.profil[idx].file = s.clone();
        self.cfg.profil[idx].aktif = true;
        self.cek_file(ctx, s);
    }

    /// File yang diseret ke jendela: CSV → absensi, Excel → dicocokkan dengan nama profil.
    fn terima_drop(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        let mut dikenal = Vec::new();
        for f in files {
            if !self.terima_path_kerja(&f) {
                continue;
            }
            let ext = f
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let stem = kunci(&f.file_stem().unwrap_or_default().to_string_lossy());
            if ext == "csv" {
                self.pilih_absensi(&f);
                self.muat_absensi(ctx);
                dikenal.push(format!("absensi ← {}", nama_file(&self.cfg.file_absensi)));
            } else if ["xlsx", "xlsm", "xls"].contains(&ext.as_str()) {
                if self.halaman == Halaman::Slip {
                    self.slip_files.push((true, f));
                    continue;
                }
                // Cocokkan nama profil terpanjang dulu (mis. "SABTU OFF-TF" vs "SABTU OFF").
                let mut idx: Vec<usize> = (0..self.cfg.profil.len()).collect();
                idx.sort_by_key(|i| std::cmp::Reverse(self.cfg.profil[*i].nama.len()));
                match idx.into_iter().find(|i| stem.contains(&kunci(&self.cfg.profil[*i].nama))) {
                    Some(i) => {
                        let nama = self.cfg.profil[i].nama.clone();
                        self.set_file_profil(ctx, i, f.clone());
                        dikenal.push(format!("{nama} ← {}", f.file_name().unwrap_or_default().to_string_lossy()));
                    }
                    None => self.catat(
                        Level::Warn,
                        format!(
                            "'{}' tidak cocok dengan nama file mana pun. Pilih manual dengan tombol Pilih.",
                            f.file_name().unwrap_or_default().to_string_lossy()
                        ),
                    ),
                }
            }
        }
        for d in dikenal {
            self.catat(Level::Ok, d);
        }
    }

    fn folder_output(&self) -> PathBuf {
        if self.cfg.folder_output.trim().is_empty() {
            Path::new(&self.cfg.file_absensi)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
        } else {
            PathBuf::from(&self.cfg.folder_output)
        }
    }

    /// Daftar hal yang masih kurang sebelum bisa memproses.
    fn kekurangan(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.absensi.is_none() {
            v.push("Pilih file absensi (CSV)".to_string());
        }
        if self.periode().is_none() {
            v.push("Periode tidak valid (format dd/mm/yyyy, tanggal awal ≤ akhir)".into());
        }
        let aktif: Vec<&Profil> = self.cfg.profil.iter().filter(|p| p.aktif).collect();
        if aktif.is_empty() {
            v.push("Centang minimal satu file karyawan".into());
        }
        for p in &aktif {
            if p.file.trim().is_empty() {
                v.push(format!("Pilih file {} (atau hilangkan centangnya)", p.nama));
                continue;
            }
            match self.status_file.get(&p.file).map(|s| &s.1) {
                Some(StatusFile::PerluPassword) => {
                    v.push(format!("Isi password untuk membuka {}", p.nama))
                }
                Some(StatusFile::Gagal(e)) => v.push(format!("{}: {e}", p.nama)),
                _ => {}
            }
            if self.cfg.grup(&p.grup).is_none() {
                v.push(format!(
                    "{}: grup '{}' tidak ada (cek Pengaturan)",
                    p.nama, p.grup
                ));
            }
        }
        if !self.cfg.folder_output.trim().is_empty() && !Path::new(&self.cfg.folder_output).is_dir()
        {
            v.push("Folder output tidak ditemukan".into());
        }
        v.dedup();
        v
    }

    fn jalankan(&mut self, ctx: &egui::Context) {
        let (Some(abs), Some(periode)) = (self.absensi.clone(), self.periode()) else {
            return;
        };
        let folder = self.folder_output();
        let input_grup = self
            .cfg
            .grup
            .iter()
            .map(|g| {
                let (hk, ph) = self.input_grup.get(&g.nama).copied().unwrap_or((0, 0));
                (
                    g.nama.clone(),
                    InputGrup {
                        hari_kerja: hk,
                        premi_hadir: ph,
                    },
                )
            })
            .collect();
        let req = Permintaan {
            folder_output: folder,
            password: self.password.clone(),
            periode,
            input_grup,
        };
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.sedang_proses = true;
        self.proses_error = None;
        self.catat(Level::Info, "Memproses…");
        std::thread::spawn(move || {
            let r = proses(&cfg, &abs, &req).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Pesan::Proses(r));
            ctx.request_repaint();
        });
    }

    fn buat_slip(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = self
            .slip_files
            .iter()
            .filter(|(c, _)| *c)
            .map(|(_, p)| p.clone())
            .collect();
        let tpl = Config::template_slip_path();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.sedang_slip = true;
        self.slip_hasil.clear();
        std::thread::spawn(move || {
            let hasil = files
                .into_iter()
                .map(|f| {
                    let out_dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
                    let r = buat_slip(&f, &tpl, &out_dir).map_err(|e| format!("{e:#}"));
                    (f, r)
                })
                .collect();
            let _ = tx.send(Pesan::Slip(hasil));
            ctx.request_repaint();
        });
    }

    fn terima_pesan(&mut self) {
        while let Ok(p) = self.rx.try_recv() {
            match p {
                Pesan::Cek { path, gen, status } => {
                    if self.status_file.get(&path).is_some_and(|(g, _)| *g == gen) {
                        self.status_file.insert(path, (gen, status));
                    }
                }
                Pesan::Proses(r) => {
                    self.sedang_proses = false;
                    match r {
                        Ok(l) => {
                            for m in &l.log {
                                let lv = if m.trim_start().starts_with('⚠') {
                                    Level::Warn
                                } else {
                                    Level::Ok
                                };
                                self.log.push((
                                    lv,
                                    format!("[{}] {}", Local::now().format("%H:%M:%S"), m.trim()),
                                ));
                            }
                            let peringatan: Vec<String> = l
                                .log
                                .iter()
                                .filter(|m| {
                                    m.trim_start().starts_with('⚠') && m.contains("' ada di ")
                                })
                                .map(|m| m.trim_start_matches(['⚠', ' ']).to_string())
                                .collect();
                            self.slip_files = l
                                .ringkasan
                                .iter()
                                .filter(|r| r.jenis == Some(JenisFile::Cash))
                                .map(|r| (true, r.path.clone()))
                                .collect();
                            self.hasil = Some(HasilProses {
                                waktu: Local::now().format("%H:%M").to_string(),
                                folder: self.folder_output(),
                                ringkasan: l.ringkasan,
                                peringatan,
                            });
                            self.catat(Level::Ok, format!("Selesai: {} file dibuat", l.file.len()));
                            self.tampil_hasil = true;
                            if !self.sesi_remote {
                                let _ = self.cfg.save();
                            }
                        }
                        Err(e) => {
                            self.catat(Level::Err, format!("Gagal: {e}"));
                            self.proses_error = Some(e);
                        }
                    }
                }
                Pesan::Slip(h) => {
                    self.sedang_slip = false;
                    for (f, r) in &h {
                        match r {
                            Ok((out, n)) => self
                                .catat(Level::Ok, format!("Slip {n} karyawan: {}", out.display())),
                            Err(e) => {
                                self.catat(Level::Err, format!("Slip gagal ({}): {e}", f.display()))
                            }
                        }
                    }
                    self.slip_hasil = h;
                    if !self.sesi_remote {
                        let _ = self.cfg.save();
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ Halaman: Hitung

    fn ui_hitung(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Hitung Gaji");
        if self.sesi_remote {
            ui.label(muted(
                "Pilih file dan folder hasil dari drive komputer Anda di RemoteApp.",
            ));
        }
        ui.label(muted("Lengkapi langkah 1–3, lalu klik Proses di bawah. Tip: file CSV / Excel bisa langsung diseret ke jendela ini."));
        ui.add_space(10.0);

        // 1. Absensi -------------------------------------------------------
        card(ui, |ui| {
            step_header(
                ui,
                1,
                "Data absensi",
                "File CSV hasil export mesin absen",
                self.absensi.is_some(),
            );
            let mut pilih = false;
            let mut muat = false;
            match &self.absensi {
                Some(a) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("📄 {}", nama_file(&self.cfg.file_absensi)))
                                .family(semibold()),
                        )
                        .on_hover_text(&self.cfg.file_absensi);
                        chip(ui, format!("{} tap", a.jumlah_baris), MUTED, BG);
                        chip(ui, format!("{} nama", a.per_nama.len()), MUTED, BG);
                        if let (Some(mn), Some(mx)) = (a.waktu_min, a.waktu_max) {
                            chip(
                                ui,
                                format!("{} – {}", mn.format("%d/%m/%Y"), mx.format("%d/%m/%Y")),
                                MUTED,
                                BG,
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        pilih = ui.button("Ganti file…").clicked();
                        muat = ui
                            .button("Muat ulang")
                            .on_hover_text("Baca ulang file yang sama")
                            .clicked();
                    });
                }
                None => {
                    if let Some(e) = &self.absensi_error {
                        banner(ui, ERR, ERR_BG, |ui| {
                            ui.label(format!("Gagal membaca absensi: {e}"));
                        });
                    }
                    pilih = ui
                        .add(
                            egui::Button::new("📂  Pilih file absensi (CSV)…")
                                .min_size(egui::vec2(240.0, 36.0)),
                        )
                        .clicked();
                }
            }
            if pilih {
                let awal = Path::new(&self.cfg.file_absensi)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from(&self.cfg.folder_absensi));
                if let Some(p) = self
                    .dialog_file_kerja(Some(&awal))
                    .set_title("Pilih file absensi")
                    .add_filter("CSV absensi", &["csv"])
                    .pick_file()
                    .filter(|p| self.terima_path_kerja(p))
                {
                    self.pilih_absensi(&p);
                    muat = true;
                }
            }
            if muat {
                self.muat_absensi(&ctx);
            }
        });
        ui.add_space(12.0);

        // 2. Periode & hari kerja ---------------------------------------------
        card(ui, |ui| {
            let periode = self.periode();
            step_header(ui, 2, "Periode & hari kerja", "Hari kerja (HK) dihitung otomatis dari periode, hari kerja grup, dan tanggal merah", periode.is_some());
            let mut ubah_periode = false;
            ui.horizontal(|ui| {
                ui.label("Dari");
                let r1 = ui.add(
                    egui::TextEdit::singleline(&mut self.dari)
                        .desired_width(110.0)
                        .hint_text("dd/mm/yyyy"),
                );
                if parse_tgl(&self.dari).is_none() {
                    ui.painter().rect_stroke(
                        r1.rect,
                        6.0,
                        Stroke::new(1.5, ERR),
                        StrokeKind::Outside,
                    );
                }
                ui.label("sampai");
                let r2 = ui.add(
                    egui::TextEdit::singleline(&mut self.sampai)
                        .desired_width(110.0)
                        .hint_text("dd/mm/yyyy"),
                );
                if parse_tgl(&self.sampai).is_none() {
                    ui.painter().rect_stroke(
                        r2.rect,
                        6.0,
                        Stroke::new(1.5, ERR),
                        StrokeKind::Outside,
                    );
                }
                ubah_periode = r1.changed() || r2.changed();
                match &periode {
                    Some(p) => {
                        ui.label(muted(format!(
                            "{} hari",
                            (p.sampai - p.dari).num_days() + 1
                        )));
                    }
                    None if !self.dari.is_empty() || !self.sampai.is_empty() => {
                        ui.label(RichText::new("Periode tidak valid").color(ERR).size(13.0));
                    }
                    None => {}
                }
            });

            ui.add_space(4.0);
            ui.label(label_kecil("TANGGAL MERAH / LIBUR"));
            let mut hapus = None;
            let mut tambah = false;
            ui.horizontal_wrapped(|ui| {
                for d in &self.libur {
                    egui::Frame::new()
                        .fill(WARN_BG)
                        .corner_radius(12)
                        .inner_margin(egui::Margin {
                            left: 10,
                            right: 4,
                            top: 2,
                            bottom: 2,
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        crate::calc::nama_hari(*d),
                                        d.format("%d/%m/%Y")
                                    ))
                                    .color(WARN)
                                    .size(13.0),
                                );
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("✖").size(11.0).color(WARN),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("Hapus")
                                    .clicked()
                                {
                                    hapus = Some(*d);
                                }
                            });
                        });
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.libur_input)
                        .desired_width(110.0)
                        .hint_text("dd/mm/yyyy"),
                );
                if self.libur_error {
                    ui.painter().rect_stroke(
                        r.rect,
                        6.0,
                        Stroke::new(1.5, ERR),
                        StrokeKind::Outside,
                    );
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                tambah = ui.button("+ Tambah").clicked() || enter;
            });
            if let Some(d) = hapus {
                self.libur.remove(&d);
                self.hitung_hari_kerja(false);
            }
            if tambah {
                match parse_tgl(&self.libur_input) {
                    Some(d) => {
                        self.libur.insert(d);
                        self.libur_input.clear();
                        self.libur_error = false;
                        self.hitung_hari_kerja(false);
                    }
                    None => self.libur_error = !self.libur_input.trim().is_empty(),
                }
            }
            if ubah_periode {
                self.hitung_hari_kerja(false);
            }

            ui.add_space(8.0);
            egui::Grid::new("grid_hk")
                .num_columns(5)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    ui.label(label_kecil("GRUP"));
                    ui.label(label_kecil("HARI KERJA"));
                    ui.label(label_kecil("HARI KERJA (HK)")).on_hover_text(
                        "Jumlah hari kerja dalam periode. Dipakai untuk potongan gaji pokok.",
                    );
                    ui.label(label_kecil("SYARAT PREMI (PH)"))
                        .on_hover_text("Premi hadir hanya diberikan jika hari masuk = PH.");
                    ui.label("");
                    ui.end_row();
                    for g in &self.cfg.grup {
                        let auto = self.auto_grup.get(&g.nama).copied();
                        let e = self.input_grup.entry(g.nama.clone()).or_insert((0, 0));
                        ui.label(RichText::new(&g.nama).family(semibold()));
                        ui.label(muted(g.ringkasan_hari()));
                        ui.add(egui::DragValue::new(&mut e.0).range(0..=31).suffix(" hari"));
                        ui.add(egui::DragValue::new(&mut e.1).range(0..=31).suffix(" hari"));
                        match auto {
                            Some(a) if a != *e => {
                                ui.horizontal(|ui| {
                                    chip(ui, "manual", WARN, WARN_BG);
                                    if ui
                                        .small_button("↺ Otomatis")
                                        .on_hover_text(format!("Kembalikan ke {} hari", a.0))
                                        .clicked()
                                    {
                                        *e = a;
                                    }
                                });
                            }
                            Some(_) => {
                                chip(ui, "otomatis", OK, OK_BG);
                            }
                            None => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        ui.add_space(12.0);

        // 3. File karyawan --------------------------------------------------------
        card(ui, |ui| {
            let aktif: Vec<&Profil> = self.cfg.profil.iter().filter(|p| p.aktif).collect();
            let siap = !aktif.is_empty()
                && aktif.iter().all(|p| {
                    matches!(
                        self.status_file.get(&p.file).map(|s| &s.1),
                        Some(StatusFile::Ok { .. })
                    )
                });
            step_header(
                ui,
                3,
                "File karyawan",
                "File jadwal & gaji per kelompok. Hilangkan centang untuk melewati file.",
                siap,
            );

            let mut cek_ulang = false;
            ui.horizontal(|ui| {
                ui.label("Password file gaji");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(!self.lihat_password)
                        .desired_width(180.0),
                );
                if ui
                    .small_button(if self.lihat_password {
                        "Sembunyikan"
                    } else {
                        "Lihat"
                    })
                    .clicked()
                {
                    self.lihat_password = !self.lihat_password;
                }
                if r.lost_focus() {
                    cek_ulang = true;
                }
                ui.label(muted("tidak disimpan"));
            });
            if cek_ulang {
                self.cek_semua_file(&ctx);
            }
            ui.add_space(4.0);

            let mut pilih = None;
            let n = self.cfg.profil.len();
            for i in 0..n {
                let p = &mut self.cfg.profil[i];
                let fr = egui::Frame::new()
                    .fill(if p.aktif {
                        Color32::from_rgb(0xFA, 0xFB, 0xFD)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(12, 8));
                theme::full(ui, fr, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut p.aktif, "");
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.set_width(170.0);
                            ui.label(RichText::new(&p.nama).family(semibold()));
                            ui.label(muted(format!(
                                "{} · {}",
                                p.grup,
                                if p.jenis == JenisFile::Cash {
                                    "Cash"
                                } else {
                                    "Transfer"
                                }
                            )));
                        });
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.set_width((ui.available_width() - 90.0).max(200.0));
                            if p.file.is_empty() {
                                ui.label(RichText::new("Belum dipilih").color(MUTED).italics());
                            } else {
                                ui.label(nama_file(&p.file)).on_hover_text(&p.file);
                                let (fg, teks) = match self.status_file.get(&p.file).map(|s| &s.1) {
                                    Some(StatusFile::Memeriksa) => {
                                        (MUTED, "Memeriksa…".to_string())
                                    }
                                    Some(StatusFile::PerluPassword) => {
                                        (WARN, "🔒 Dipassword: isi password di atas".into())
                                    }
                                    Some(StatusFile::Ok {
                                        jumlah,
                                        cocok: Some(c),
                                    }) => {
                                        if *c < *jumlah {
                                            (
                                                WARN,
                                                format!("✔ {jumlah} karyawan · {c} ada di absensi"),
                                            )
                                        } else {
                                            (
                                                OK,
                                                format!(
                                                    "✔ {jumlah} karyawan · semua ada di absensi"
                                                ),
                                            )
                                        }
                                    }
                                    Some(StatusFile::Ok {
                                        jumlah,
                                        cocok: None,
                                    }) => (OK, format!("✔ {jumlah} karyawan")),
                                    Some(StatusFile::Gagal(e)) => (ERR, format!("✖ {e}")),
                                    None => (MUTED, String::new()),
                                };
                                if !teks.is_empty() {
                                    ui.label(RichText::new(teks).color(fg).size(13.0));
                                }
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Pilih…").clicked() {
                                pilih = Some(i);
                            }
                        });
                    });
                });
            }
            if let Some(i) = pilih {
                let p = &self.cfg.profil[i];
                if let Some(f) = self
                    .dialog_file_kerja(Path::new(&p.file).parent())
                    .set_title(format!("Pilih file {}", p.nama))
                    .add_filter("Excel", &["xlsx", "xlsm", "xls"])
                    .pick_file()
                    .filter(|p| self.terima_path_kerja(p))
                {
                    self.set_file_profil(&ctx, i, f);
                }
            }
        });
        ui.add_space(12.0);

        // Hasil ---------------------------------------------------------------------
        let mut ke_slip = false;
        if let Some(h) = &self.hasil {
            ui.add_space(12.0);
            card(ui, |ui| {
                ke_slip = tampil_hasil(ui, h, self.sesi_remote);
            });
        }
        if ke_slip {
            self.halaman = Halaman::Slip;
        }
        ui.add_space(20.0);
    }

    // ------------------------------------------------------------------ Halaman: Slip

    fn ui_slip(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Cetak Slip");
        ui.label(muted("Buat slip gaji dari file hasil CASH. Isi dulu kolom Ijin / Sakit / Alpha di Excel jika perlu."));
        ui.add_space(10.0);
        let _ = &ctx;

        card(ui, |ui| {
            section_title(ui, "File perhitungan", "File hasil proses (sheet \"Gaji\"). Setelah proses, file CASH otomatis masuk ke sini.");
            if self.slip_files.is_empty() {
                ui.label(
                    RichText::new(
                        "Belum ada file. Proses gaji dulu, atau tambahkan file secara manual.",
                    )
                    .color(MUTED)
                    .italics(),
                );
            }
            let mut hapus = None;
            for (i, (c, f)) in self.slip_files.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.checkbox(c, "");
                    ui.label(f.file_name().unwrap_or_default().to_string_lossy())
                        .on_hover_text(f.display().to_string());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Hapus").clicked() {
                            hapus = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = hapus {
                self.slip_files.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.button("+ Tambah file…").clicked() {
                    let awal = self
                        .sesi_remote
                        .then(|| self.slip_files.last())
                        .flatten()
                        .and_then(|(_, p)| p.parent());
                    if let Some(v) = self
                        .dialog_file_kerja(awal)
                        .add_filter("Excel", &["xlsx"])
                        .pick_files()
                    {
                        for path in v {
                            if self.terima_path_kerja(&path) {
                                self.slip_files.push((true, path));
                            }
                        }
                    }
                }
            });
        });
        ui.add_space(12.0);

        if !self.slip_hasil.is_empty() {
            ui.add_space(12.0);
            card(ui, |ui| {
                section_title(ui, "Hasil", "");
                for (f, r) in &self.slip_hasil {
                    ui.horizontal(|ui| match r {
                        Ok((out, n)) => {
                            ui.label(RichText::new("✔").color(OK));
                            ui.label(format!(
                                "{} ({n} slip)",
                                out.file_name().unwrap_or_default().to_string_lossy()
                            ))
                            .on_hover_text(tampil_path(out));
                            if !self.sesi_remote {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Buka").clicked() {
                                            buka(out);
                                        }
                                    },
                                );
                            }
                        }
                        Err(e) => {
                            ui.label(RichText::new("✖").color(ERR));
                            ui.label(
                                RichText::new(format!(
                                    "{}: {e}",
                                    f.file_name().unwrap_or_default().to_string_lossy()
                                ))
                                .color(ERR),
                            );
                        }
                    });
                }
            });
        }
        ui.add_space(20.0);
    }

    // ------------------------------------------------------------------ Halaman: Pengaturan

    fn ui_pengaturan(&mut self, ui: &mut egui::Ui) {
        ui.heading("Pengaturan");
        ui.label(muted("Aturan perhitungan. Perubahan langsung dipakai; klik Simpan (di bawah) agar tetap ada saat program dibuka lagi."));
        ui.add_space(10.0);

        // Grup jadwal ----------------------------------------------------------
        card(ui, |ui| {
            section_title(
                ui,
                "Grup jadwal",
                "Hari kerja tiap kelompok karyawan dan cara menghitung kehadiran di hari libur.",
            );
            let mut hapus = None;
            let n = self.cfg.grup.len();
            for (gi, g) in self.cfg.grup.iter_mut().enumerate() {
                theme::full(
                    ui,
                    egui::Frame::new()
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::same(14)),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut g.nama)
                                    .desired_width(180.0)
                                    .font(egui::FontId::new(16.0, semibold())),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if n > 1 && ui.small_button("Hapus grup").clicked() {
                                        hapus = Some(gi);
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(label_kecil("HARI KERJA"));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (i, h) in NAMA_HARI.iter().enumerate() {
                                let on = g.hari_kerja[i];
                                let btn = egui::Button::new(RichText::new(&h[..3]).color(if on {
                                    Color32::WHITE
                                } else {
                                    MUTED
                                }))
                                .fill(if on {
                                    ACCENT
                                } else {
                                    Color32::from_rgb(0xF1, 0xF3, 0xF7)
                                })
                                .corner_radius(15)
                                .min_size(egui::vec2(52.0, 30.0));
                                if ui.add(btn).on_hover_text(*h).clicked() {
                                    g.hari_kerja[i] = !on;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(label_kecil("JIKA MASUK DI HARI LIBUR"));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("hl", gi)).selected_text(g.hadir_hari_libur.label()).show_ui(ui, |ui| {
                                for m in HadirHariLibur::ALL {
                                    ui.selectable_value(&mut g.hadir_hari_libur, m, m.label());
                                }
                            });
                            ui.label(muted(match g.hadir_hari_libur {
                                HadirHariLibur::Lembur => "Jam tap pertama s/d terakhir masuk lembur libur; tidak menambah hari masuk.",
                                HadirHariLibur::HariKerja => "Dihitung seperti hari kerja biasa (cara program lama).",
                                HadirHariLibur::Abaikan => "Kehadiran di hari libur tidak dihitung.",
                            }));
                        });
                        if g.hadir_hari_libur == HadirHariLibur::Lembur {
                            ui.horizontal(|ui| {
                                ui.label("Potong istirahat");
                                ui.add(
                                    egui::DragValue::new(&mut g.istirahat_libur_menit)
                                        .range(0..=480)
                                        .suffix(" menit"),
                                );
                                ui.add_space(12.0);
                                ui.label("Pengali tarif lembur");
                                ui.add(
                                    egui::DragValue::new(&mut g.pengali_lembur_libur)
                                        .speed(0.05)
                                        .range(0.0..=10.0)
                                        .prefix("× "),
                                );
                            });
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Pembagi gaji pokok");
                            ui.add(
                                egui::DragValue::new(&mut g.pembagi_gaji_pokok)
                                    .speed(0.5)
                                    .range(1.0..=31.0),
                            );
                            ui.label(muted(
                                "potongan per hari tidak masuk = gaji pokok ÷ pembagi",
                            ));
                        });
                    },
                );
                ui.add_space(8.0);
            }
            if let Some(i) = hapus {
                self.cfg.grup.remove(i);
            }
            if ui.button("+ Tambah grup").clicked() {
                let mut g = GrupJadwal::sabtu_on();
                g.nama = format!("Grup {}", self.cfg.grup.len() + 1);
                self.cfg.grup.push(g);
            }
        });
        ui.add_space(12.0);

        // Profil --------------------------------------------------------------------
        card(ui, |ui| {
            section_title(
                ui,
                "File karyawan",
                "Daftar file yang diproses. Nama dipakai sebagai awalan file hasil dan untuk mengenali file yang diseret.",
            );
            let grup: Vec<String> = self.cfg.grup.iter().map(|g| g.nama.clone()).collect();
            let mut hapus = None;
            egui::Grid::new("grid_set_profil")
                .num_columns(4)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(label_kecil("NAMA"));
                    ui.label(label_kecil("JENIS"));
                    ui.label(label_kecil("GRUP JADWAL"));
                    ui.label("");
                    ui.end_row();
                    for (i, p) in self.cfg.profil.iter_mut().enumerate() {
                        ui.add_sized([180.0, 30.0], egui::TextEdit::singleline(&mut p.nama));
                        egui::ComboBox::from_id_salt(("jenis", i))
                            .selected_text(p.jenis.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut p.jenis,
                                    JenisFile::Cash,
                                    JenisFile::Cash.label(),
                                );
                                ui.selectable_value(
                                    &mut p.jenis,
                                    JenisFile::Transfer,
                                    JenisFile::Transfer.label(),
                                );
                            });
                        let ada = grup.contains(&p.grup);
                        egui::ComboBox::from_id_salt(("grup", i))
                            .selected_text(if ada {
                                RichText::new(&p.grup)
                            } else {
                                RichText::new(format!("{} (tidak ada)", p.grup)).color(ERR)
                            })
                            .show_ui(ui, |ui| {
                                for g in &grup {
                                    ui.selectable_value(&mut p.grup, g.clone(), g);
                                }
                            });
                        if ui.small_button("Hapus").clicked() {
                            hapus = Some(i);
                        }
                        ui.end_row();
                    }
                });
            if let Some(i) = hapus {
                self.cfg.profil.remove(i);
            }
            if ui.button("+ Tambah file").clicked() {
                self.cfg.profil.push(Profil {
                    nama: format!("FILE {}", self.cfg.profil.len() + 1),
                    jenis: JenisFile::Cash,
                    grup: grup.first().cloned().unwrap_or_default(),
                    aktif: true,
                    file: String::new(),
                });
            }
        });
        ui.add_space(12.0);

        // Aturan --------------------------------------------------------------------
        card(ui, |ui| {
            section_title(ui, "Aturan perhitungan", "Berlaku untuk semua grup.");
            let a = &mut self.cfg.aturan;
            let lebar_label = (ui.available_width() * 0.5).min(440.0);
            egui::Grid::new("grid_aturan")
                .num_columns(2)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    let baris = |ui: &mut egui::Ui, judul: &str, ket: &str| {
                        ui.vertical(|ui| {
                            ui.set_width(lebar_label);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(judul);
                            ui.label(muted(ket));
                        });
                    };
                    baris(
                        ui,
                        "Batas lembur",
                        "Lembur dihitung jika pulang minimal sekian menit setelah jam pulang",
                    );
                    ui.add(
                        egui::DragValue::new(&mut a.lembur_min_menit)
                            .range(0..=600)
                            .suffix(" menit"),
                    );
                    ui.end_row();
                    baris(
                        ui,
                        "Satuan lembur",
                        "Jam lembur dibulatkan ke bawah per satuan ini",
                    );
                    ui.add(
                        egui::DragValue::new(&mut a.lembur_satuan_menit)
                            .range(1..=120)
                            .suffix(" menit"),
                    );
                    ui.end_row();
                    baris(
                        ui,
                        "Tanda \"Cek Ulang\"",
                        "Jika tap pertama dan terakhir berjarak kurang dari ini",
                    );
                    ui.add(
                        egui::DragValue::new(&mut a.cek_ulang_menit)
                            .range(0..=600)
                            .suffix(" menit"),
                    );
                    ui.end_row();
                    baris(
                        ui,
                        "Toleransi premi hadir",
                        "Premi hanya jika total telat + pulang awal kurang dari ini",
                    );
                    ui.add(
                        egui::DragValue::new(&mut a.premi_toleransi_menit)
                            .range(0..=6000)
                            .suffix(" menit"),
                    );
                    ui.end_row();
                    baris(
                        ui,
                        "Persentase premi hadir",
                        "Berdasarkan jumlah hari telat: 0, 1, 2, … hari",
                    );
                    ui.horizontal(|ui| {
                        let mut kurangi = false;
                        for (i, v) in a.premi_persen.iter_mut().enumerate() {
                            ui.add(egui::DragValue::new(v).range(0.0..=100.0).suffix("%"))
                                .on_hover_text(format!("Telat {i} hari"));
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text("Tambah tingkat")
                            .clicked()
                        {
                            a.premi_persen.push(0.0);
                        }
                        if a.premi_persen.len() > 1
                            && ui
                                .small_button("−")
                                .on_hover_text("Hapus tingkat terakhir")
                                .clicked()
                        {
                            kurangi = true;
                        }
                        if kurangi {
                            a.premi_persen.pop();
                        }
                    });
                    ui.end_row();
                    baris(
                        ui,
                        "Pencocokan nama",
                        "Abaikan huruf besar/kecil dan spasi ganda saat mencocokkan nama",
                    );
                    ui.checkbox(&mut a.nama_abaikan_kapital, "Aktif");
                    ui.end_row();
                });
        });
        ui.add_space(12.0);

        card(ui, |ui| {
            section_title(ui, "Lainnya", "");
            ui.horizontal(|ui| {
                ui.label("Format nama file hasil");
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.format_nama_output)
                        .desired_width(380.0),
                );
            });
            ui.label(muted("Kode: {profil} {dari} {sampai} {bulan}"));
            ui.add_space(6.0);
            let path = Config::path();
            ui.horizontal(|ui| {
                ui.label(muted(format!("File pengaturan: {}", path.display())));
                if !self.sesi_remote && ui.small_button("Buka folder").clicked() {
                    if let Some(d) = path.parent() {
                        buka(d);
                    }
                }
            });
            ui.add_space(4.0);
            if ui.button("Kembalikan semua ke default").clicked() {
                let mut d = Config::default();
                d.file_absensi = self.cfg.file_absensi.clone();
                d.folder_absensi = self.cfg.folder_absensi.clone();
                d.folder_output = self.cfg.folder_output.clone();
                for p in d.profil.iter_mut() {
                    if let Some(lama) = self.cfg.profil.iter().find(|x| x.nama == p.nama) {
                        p.file = lama.file.clone();
                    }
                }
                self.cfg = d;
            }
        });
        ui.add_space(10.0);
        card(ui, |ui| {
            section_title(ui, "Template slip", "Format slip (3 slip per baris).");
            let template = Config::template_slip_path();
            ui.horizontal(|ui| {
                if template.exists() {
                    chip(ui, "✔ ditemukan", OK, OK_BG);
                } else {
                    chip(ui, "✖ tidak ditemukan", ERR, ERR_BG);
                }
                ui.label(nama_file(crate::config::TEMPLATE_SLIP));
            });
        });
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            ui.add_space(10.0);
            self.update.card(
                ui,
                self.sedang_proses || self.sedang_slip,
                sidik_pengaturan(&self.cfg) != self.tersimpan,
                self.hasil.is_some(),
            );
        }
        ui.add_space(20.0);
    }

    // ------------------------------------------------------------------ Bar aksi (bawah)

    fn ui_aksi_hitung(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let kurang = self.kekurangan();
        ui.horizontal(|ui| {
            let kiri = (ui.available_width() - 420.0).max(260.0);
            ui.vertical(|ui| {
                ui.set_max_width(kiri);
                ui.spacing_mut().item_spacing.y = 2.0;
                if self.sedang_proses {
                    ui.label(RichText::new("Sedang memproses…").family(semibold()));
                } else if kurang.is_empty() {
                    ui.label(
                        RichText::new("✔ Siap diproses")
                            .color(OK)
                            .family(semibold()),
                    );
                } else {
                    let r = ui.label(
                        RichText::new(format!("⚠ {}", kurang[0]))
                            .color(WARN)
                            .family(semibold()),
                    );
                    if kurang.len() > 1 {
                        r.on_hover_text(kurang.join("\n"));
                        ui.label(muted(format!(
                            "+{} hal lain belum lengkap (arahkan kursor untuk detail)",
                            kurang.len() - 1
                        )));
                    }
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let folder = self.folder_output();
                    let teks = if folder.as_os_str().is_empty() {
                        "-".to_string()
                    } else {
                        singkat(&tampil_path(&folder), 42)
                    };
                    ui.label(muted("Hasil disimpan ke:"));
                    ui.label(RichText::new(teks).size(13.0))
                        .on_hover_text("Kosongkan untuk memakai folder file absensi");
                    if ui.small_button("Ganti…").clicked() {
                        if let Some(d) = self
                            .dialog_file_kerja(self.sesi_remote.then_some(folder.as_path()))
                            .set_title("Pilih folder hasil")
                            .pick_folder()
                            .filter(|p| self.terima_path_kerja(p))
                        {
                            self.cfg.folder_output = d.display().to_string();
                        }
                    }
                    if !self.cfg.folder_output.is_empty()
                        && ui.small_button("Pakai folder absensi").clicked()
                    {
                        self.cfg.folder_output.clear();
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let aktif = kurang.is_empty() && !self.sedang_proses;
                let teks = if self.sedang_proses {
                    "Memproses…"
                } else {
                    "▶   Proses hitung gaji"
                };
                if ui.add_enabled(aktif, primary_button(teks)).clicked() {
                    self.jalankan(&ctx);
                }
                if self.sedang_proses {
                    ui.add(egui::Spinner::new().size(22.0));
                }
                if self.hasil.is_some()
                    && !self.sedang_proses
                    && ui.button("Lihat hasil terakhir").clicked()
                {
                    self.tampil_hasil = true;
                }
            });
        });
    }

    fn ui_aksi_slip(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let n = self.slip_files.iter().filter(|(c, _)| *c).count();
        let ada_tpl = Config::template_slip_path().exists();
        ui.horizontal(|ui| {
            if !ada_tpl {
                ui.label(
                    RichText::new("⚠ Template slip tidak ditemukan. Hubungi admin.")
                        .color(WARN)
                        .family(semibold()),
                );
            } else if n == 0 {
                ui.label(
                    RichText::new("⚠ Pilih minimal satu file perhitungan")
                        .color(WARN)
                        .family(semibold()),
                );
            } else {
                ui.label(
                    RichText::new(format!("✔ {n} file siap dibuat slip"))
                        .color(OK)
                        .family(semibold()),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let teks = if self.sedang_slip {
                    "Membuat slip…".to_string()
                } else {
                    "🖨   Buat slip".to_string()
                };
                if ui
                    .add_enabled(n > 0 && ada_tpl && !self.sedang_slip, primary_button(&teks))
                    .clicked()
                {
                    self.buat_slip(&ctx);
                }
                if self.sedang_slip {
                    ui.add(egui::Spinner::new().size(22.0));
                }
            });
        });
    }

    fn ui_aksi_pengaturan(&mut self, ui: &mut egui::Ui) {
        let berubah = sidik_pengaturan(&self.cfg) != self.tersimpan;
        ui.horizontal(|ui| {
            if berubah {
                ui.label(
                    RichText::new("● Ada perubahan yang belum disimpan")
                        .color(WARN)
                        .family(semibold()),
                );
            } else if let Some((lv, m)) = &self.status_simpan {
                let c = if *lv == Level::Err { ERR } else { OK };
                ui.label(RichText::new(m).color(c).size(13.5));
            } else {
                ui.label(muted("Semua pengaturan sudah tersimpan"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(berubah, primary_button("Simpan pengaturan"))
                    .clicked()
                {
                    self.simpan();
                }
                if ui
                    .add_enabled(
                        berubah,
                        egui::Button::new("Batalkan perubahan").min_size(egui::vec2(0.0, 42.0)),
                    )
                    .clicked()
                {
                    self.batalkan();
                }
            });
        });
    }

    fn batalkan(&mut self) {
        if let Ok(lama) = toml::from_str::<Config>(&self.tersimpan) {
            let simpan_path = (
                self.cfg.file_absensi.clone(),
                self.cfg.folder_absensi.clone(),
                self.cfg.folder_output.clone(),
            );
            let files: HashMap<String, String> = self
                .cfg
                .profil
                .iter()
                .map(|p| (p.nama.clone(), p.file.clone()))
                .collect();
            self.cfg = lama;
            (
                self.cfg.file_absensi,
                self.cfg.folder_absensi,
                self.cfg.folder_output,
            ) = simpan_path;
            for p in self.cfg.profil.iter_mut() {
                if let Some(f) = files.get(&p.nama) {
                    p.file = f.clone();
                }
            }
            self.hitung_hari_kerja(false);
        }
    }

    fn ui_modal_hasil(&mut self, ctx: &egui::Context) {
        if !self.tampil_hasil {
            return;
        }
        let Some(h) = &self.hasil else { return };
        let mut ke_slip = false;
        let mut tutup = false;
        let resp = egui::Modal::new(egui::Id::new("modal_hasil"))
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .corner_radius(12)
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(620.0);
                ke_slip = tampil_hasil(ui, h, self.sesi_remote);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(primary_button("Tutup").min_size(egui::vec2(120.0, 36.0)))
                        .clicked()
                    {
                        tutup = true;
                    }
                });
            });
        if resp.should_close() || tutup {
            self.tampil_hasil = false;
        }
        if ke_slip {
            self.tampil_hasil = false;
            self.halaman = Halaman::Slip;
        }
    }

    fn simpan(&mut self) {
        let hasil = if self.sesi_remote {
            let mut cfg = self.cfg.clone();
            cfg.lupakan_file_kerja();
            cfg.save()
        } else {
            self.cfg.save()
        };
        self.status_simpan = Some(match hasil {
            Ok(p) => {
                self.tersimpan = sidik_pengaturan(&self.cfg);
                (Level::Ok, format!("Tersimpan ({})", p.display()))
            }
            Err(e) => (Level::Err, format!("Gagal menyimpan: {e:#}")),
        });
        // HK otomatis mungkin berubah jika hari kerja grup diubah.
        self.hitung_hari_kerja(false);
    }

    // ------------------------------------------------------------------ Kerangka

    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.image((self.logo.id(), egui::vec2(52.0, 52.0)));
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Program Gaji")
                        .family(semibold())
                        .size(17.0)
                        .color(Color32::WHITE),
                );
                ui.label(
                    RichText::new("KKG")
                        .size(13.0)
                        .color(Color32::from_rgb(0x94, 0xA3, 0xB8)),
                );
            });
        });
        ui.add_space(22.0);
        let berubah = sidik_pengaturan(&self.cfg) != self.tersimpan;
        for (h, ikon, teks) in [
            (Halaman::Hitung, "▶", "Hitung Gaji"),
            (Halaman::Slip, "🖨", "Cetak Slip"),
            (Halaman::Pengaturan, "⚙", "Pengaturan"),
        ] {
            let aktif = self.halaman == h;
            let label = if h == Halaman::Pengaturan && berubah {
                format!("{ikon}   {teks}  •")
            } else {
                format!("{ikon}   {teks}")
            };
            let btn = egui::Button::new(RichText::new(label).size(15.5).color(if aktif {
                Color32::WHITE
            } else {
                Color32::from_rgb(0xCB, 0xD5, 0xE1)
            }))
            .fill(if aktif { ACCENT } else { Color32::TRANSPARENT })
            .stroke(Stroke::NONE)
            .corner_radius(8)
            .min_size(egui::vec2(ui.available_width(), 40.0));
            if ui.add(btn.wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                self.halaman = h;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .size(12.0)
                    .color(Color32::from_rgb(0x64, 0x74, 0x8B)),
            );
            #[cfg(all(windows, target_arch = "x86_64"))]
            if self.update.sidebar(ui) {
                self.halaman = Halaman::Pengaturan;
            }
        });
    }

    fn ui_statusbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some((lv, m)) = self.log.last() {
                let warna = match lv {
                    Level::Info => MUTED,
                    Level::Ok => OK,
                    Level::Warn => WARN,
                    Level::Err => ERR,
                };
                ui.label(RichText::new(m).color(warna).size(13.0));
            } else {
                ui.label(muted("Siap"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let teks = if self.tampil_log {
                    "Tutup log".to_string()
                } else {
                    format!("Log ({})", self.log.len())
                };
                if ui.small_button(teks).clicked() {
                    self.tampil_log = !self.tampil_log;
                }
            });
        });
    }

    fn ui_log(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Log").family(semibold()));
            if ui.small_button("Bersihkan").clicked() {
                self.log.clear();
            }
        });
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (lv, m) in &self.log {
                    let warna = match lv {
                        Level::Info => TEXT,
                        Level::Ok => OK,
                        Level::Warn => WARN,
                        Level::Err => ERR,
                    };
                    ui.label(RichText::new(m).color(warna).size(13.0));
                }
            });
    }
}

/// Isi ringkasan hasil proses. Mengembalikan true jika tombol "Cetak slip" diklik.
fn tampil_hasil(ui: &mut egui::Ui, h: &HasilProses, sesi_remote: bool) -> bool {
    let mut ke_slip = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("✔").color(OK).size(22.0));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(
                RichText::new(format!("Selesai pukul {}", h.waktu))
                    .family(semibold())
                    .size(18.0),
            );
            ui.label(muted(format!(
                "{} file di {}",
                h.ringkasan.len(),
                singkat(&tampil_path(&h.folder), 70)
            )));
        });
    });
    ui.add_space(6.0);
    for r in &h.ringkasan {
        theme::full(
            ui,
            egui::Frame::new()
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(12, 8)),
            |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(&r.judul).family(semibold()));
                        let mut info = match r.jenis {
                            Some(_) => format!("{} karyawan", r.jumlah),
                            None => {
                                format!("{} nama di absensi tidak ada di file karyawan", r.jumlah)
                            }
                        };
                        if let Some(t) = r.total_gaji {
                            info += &format!("  ·  Total Rp {}", format_rupiah(t));
                        }
                        ui.label(muted(info));
                        if r.tanpa_absen > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "⚠ {} karyawan tidak ada di absensi",
                                    r.tanpa_absen
                                ))
                                .color(WARN)
                                .size(13.0),
                            );
                        }
                        if r.jenis.is_none() {
                            ui.label(
                                RichText::new(
                                    "⚠ Cek apakah penulisan nama berbeda atau karyawan baru",
                                )
                                .color(WARN)
                                .size(13.0),
                            );
                        }
                    });
                    if !sesi_remote {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button("Buka")
                                .on_hover_text(r.path.display().to_string())
                                .clicked()
                            {
                                buka(&r.path);
                            }
                        });
                    }
                });
            },
        );
    }
    for w in &h.peringatan {
        ui.label(RichText::new(format!("⚠ {w}")).color(WARN).size(13.0));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if !sesi_remote && ui.button("📂  Buka folder").clicked() {
            buka(&h.folder);
        }
        if ui.button("🖨  Lanjut cetak slip").clicked() {
            ke_slip = true;
        }
    });
    ke_slip
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.terima_pesan();
        self.simpan_file_kerja();
        let ctx = ui.ctx().clone();

        #[cfg(all(windows, target_arch = "x86_64"))]
        if self.update.poll(&ctx) {
            return;
        }

        // Drag & drop file
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.terima_drop(&ctx, dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::Panel::left("sidebar")
            .exact_size(190.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| self.ui_sidebar(ui));
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(ui, |ui| self.ui_statusbar(ui));
        if self.tampil_log {
            egui::Panel::bottom("log")
                .resizable(true)
                .default_size(180.0)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.0, BORDER))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(ui, |ui| self.ui_log(ui));
        }
        egui::Panel::bottom("aksi")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin {
                        left: 28,
                        right: 28,
                        top: 12,
                        bottom: 12,
                    }),
            )
            .show(ui, |ui| match self.halaman {
                Halaman::Hitung => self.ui_aksi_hitung(ui),
                Halaman::Slip => self.ui_aksi_slip(ui),
                Halaman::Pengaturan => self.ui_aksi_pengaturan(ui),
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin {
                left: 28,
                right: 28,
                top: 22,
                bottom: 0,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let w = ui.available_width().min(980.0);
                        ui.set_max_width(w);
                        match self.halaman {
                            Halaman::Hitung => self.ui_hitung(ui),
                            Halaman::Slip => self.ui_slip(ui),
                            Halaman::Pengaturan => self.ui_pengaturan(ui),
                        }
                    });
            });

        self.ui_modal_hasil(&ctx);
        #[cfg(all(windows, target_arch = "x86_64"))]
        self.update.modal(&ctx);

        if hovering {
            let rect = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop"),
            ));
            painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(37, 99, 235, 40));
            painter.rect_stroke(
                rect.shrink(10.0),
                12.0,
                Stroke::new(3.0, ACCENT),
                StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Lepaskan file di sini\nCSV = absensi · Excel = file karyawan (dikenali dari nama file)",
                egui::FontId::new(20.0, semibold()),
                ACCENT,
            );
        }
    }

    /// Hanya ukuran/posisi jendela yang diingat eframe, bukan state tampilan egui.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self) {
        if !self.sesi_remote {
            let _ = self.cfg.save();
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn path_kerja_remote_hanya_menerima_drive_klien() {
        for path in [
            r"\\tsclient\C\",
            r"\\TSCLIENT\D\Hasil",
            r"\\?\UNC\tsclient\C\absensi.csv",
        ] {
            assert!(path_komputer_pengguna(Path::new(path)), "{path}");
        }
        for path in [
            r"C:\Hasil",
            r"\\server\Payroll\Hasil",
            r"\\tsclient-lain\C\Hasil",
            "Hasil",
        ] {
            assert!(!path_komputer_pengguna(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn path_tsclient_ditampilkan_sebagai_drive_lokal() {
        for (path, tampil) in [
            (r"\\tsclient\C\Hasil\gaji.xlsx", r"C:\Hasil\gaji.xlsx"),
            (r"\\TSCLIENT\d\", r"D:\"),
            (r"\\?\UNC\tsclient\E\Gaji", r"E:\Gaji"),
            (r"\\server\Payroll", r"\\server\Payroll"),
            (r"C:\Hasil", r"C:\Hasil"),
        ] {
            assert_eq!(tampil_path(Path::new(path)), tampil, "{path}");
        }
    }
}
