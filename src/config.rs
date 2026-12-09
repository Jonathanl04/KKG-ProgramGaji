//! Konfigurasi program (disimpan sebagai `program-gaji.toml` di samping .exe).
//!
//! Semua aturan perhitungan yang mungkin berubah (hari kerja, batas lembur,
//! toleransi premi, dll.) ada di sini,
//! sehingga perubahan kebijakan cukup diatur dari menu Pengaturan tanpa
//! mengubah kode.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "program-gaji.toml";
pub const TEMPLATE_SLIP: &str = "Setting/Print - Master.xlsx";
pub const FILE_KERJA_DIR: &str = "file-kerja";

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub const NAMA_HARI: [&str; 7] = [
    "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JenisFile {
    /// File berisi data gaji (biasanya dipassword). Output: sheet "Gaji".
    Cash,
    /// File jadwal tanpa data gaji. Output: sheet "Tanpa Gaji".
    Transfer,
}

impl JenisFile {
    pub fn label(&self) -> &'static str {
        match self {
            JenisFile::Cash => "Cash (dengan gaji)",
            JenisFile::Transfer => "Transfer (tanpa gaji)",
        }
    }
}

/// Perlakuan absensi di hari yang BUKAN hari kerja (mis. Sabtu untuk grup
/// "Sabtu Off", Minggu, atau tanggal merah).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HadirHariLibur {
    /// Seluruh jam hadir (tap pertama s/d tap terakhir) dihitung lembur.
    Lembur,
    /// Dihitung sebagai hari kerja biasa (perilaku program lama).
    HariKerja,
    /// Tidak dihitung sama sekali.
    Abaikan,
}

impl HadirHariLibur {
    pub const ALL: [HadirHariLibur; 3] = [
        HadirHariLibur::Lembur,
        HadirHariLibur::HariKerja,
        HadirHariLibur::Abaikan,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            HadirHariLibur::Lembur => "Dihitung lembur",
            HadirHariLibur::HariKerja => "Dihitung hari kerja",
            HadirHariLibur::Abaikan => "Diabaikan",
        }
    }
}

/// Grup jadwal kerja (mis. "Sabtu Off" / "Sabtu On").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrupJadwal {
    pub nama: String,
    /// Senin..Minggu
    pub hari_kerja: [bool; 7],
    pub hadir_hari_libur: HadirHariLibur,
    /// Potongan istirahat (menit) untuk lembur di hari libur.
    pub istirahat_libur_menit: i64,
    /// Pengali tarif lembur untuk lembur di hari libur.
    pub pengali_lembur_libur: f64,
    /// Pembagi gaji pokok untuk potongan tidak masuk (program lama: 25).
    pub pembagi_gaji_pokok: f64,
}

impl GrupJadwal {
    pub fn sabtu_off() -> Self {
        Self {
            nama: "Sabtu Off".into(),
            hari_kerja: [true, true, true, true, true, false, false],
            hadir_hari_libur: HadirHariLibur::Lembur,
            istirahat_libur_menit: 0,
            pengali_lembur_libur: 1.0,
            pembagi_gaji_pokok: 21.0,
        }
    }

    pub fn sabtu_on() -> Self {
        Self {
            nama: "Sabtu On".into(),
            hari_kerja: [true, true, true, true, true, true, false],
            hadir_hari_libur: HadirHariLibur::HariKerja,
            istirahat_libur_menit: 0,
            pengali_lembur_libur: 1.0,
            pembagi_gaji_pokok: 25.0,
        }
    }

    pub fn ringkasan_hari(&self) -> String {
        let v: Vec<&str> = NAMA_HARI
            .iter()
            .zip(self.hari_kerja.iter())
            .filter(|(_, k)| **k)
            .map(|(n, _)| *n)
            .collect();
        if v.is_empty() {
            "-".into()
        } else {
            v.join(", ")
        }
    }
}

/// Satu file input (mis. "SABTU OFF-CASH").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profil {
    pub nama: String,
    pub jenis: JenisFile,
    /// Nama grup jadwal yang dipakai.
    pub grup: String,
    pub aktif: bool,
    /// Path file terakhir yang dipilih.
    #[serde(default)]
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aturan {
    /// Lembur dihitung jika pulang ≥ N menit setelah jam pulang.
    pub lembur_min_menit: i64,
    /// Satuan pembulatan jam lembur (menit). 30 = per setengah jam.
    pub lembur_satuan_menit: i64,
    /// Tandai "Cek Ulang" jika tap pertama & terakhir ≤ N menit.
    pub cek_ulang_menit: i64,
    /// Premi hadir hanya jika total telat + pulang awal < N menit.
    pub premi_toleransi_menit: i64,
    /// Persentase premi hadir berdasarkan jumlah hari telat (index 0 = tidak pernah telat).
    pub premi_persen: Vec<f64>,
    /// Nama dicocokkan tanpa membedakan huruf besar/kecil & spasi ganda.
    pub nama_abaikan_kapital: bool,
}

impl Default for Aturan {
    fn default() -> Self {
        Self {
            lembur_min_menit: 30,
            lembur_satuan_menit: 30,
            cek_ulang_menit: 60,
            premi_toleransi_menit: 90,
            premi_persen: vec![100.0, 75.0, 50.0],
            nama_abaikan_kapital: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub aturan: Aturan,
    /// Template nama file output. Placeholder: {profil} {dari} {sampai} {bulan}
    pub format_nama_output: String,
    #[serde(default)]
    pub file_absensi: String,
    /// Folder file absensi terakhir; dialog "Pilih file absensi" dibuka di sini.
    #[serde(default)]
    pub folder_absensi: String,
    #[serde(default)]
    pub folder_output: String,
    pub grup: Vec<GrupJadwal>,
    pub profil: Vec<Profil>,
}

impl Default for Config {
    fn default() -> Self {
        let p = |nama: &str, jenis, grup: &str| Profil {
            nama: nama.into(),
            jenis,
            grup: grup.into(),
            aktif: true,
            file: String::new(),
        };
        Self {
            aturan: Aturan::default(),
            format_nama_output: "{profil} - Perhitungan Gaji {dari} to {sampai}.xlsx".into(),
            file_absensi: String::new(),
            folder_absensi: String::new(),
            folder_output: String::new(),
            grup: vec![GrupJadwal::sabtu_off(), GrupJadwal::sabtu_on()],
            profil: vec![
                p("SABTU OFF-CASH", JenisFile::Cash, "Sabtu Off"),
                p("SABTU OFF-TF", JenisFile::Transfer, "Sabtu Off"),
                p("SABTU ON-CASH", JenisFile::Cash, "Sabtu On"),
                p("SABTU ON-TF", JenisFile::Transfer, "Sabtu On"),
            ],
        }
    }
}

impl Config {
    pub fn lupakan_file_kerja(&mut self) {
        self.file_absensi.clear();
        self.folder_absensi.clear();
        self.folder_output.clear();
        for profil in &mut self.profil {
            profil.file.clear();
        }
    }

    /// Dipanggil saat program dibuka. File absensi tidak dipilih ulang (absensi baru tiap
    /// periode), hanya foldernya yang diingat. File karyawan dan folder yang sudah tidak ada
    /// (`ada` = false) dilupakan. Mengembalikan nama profil yang filenya dilupakan.
    pub fn mulai_sesi(&mut self, ada: impl Fn(&Path, bool) -> bool) -> Vec<String> {
        if let Some(folder) = Path::new(&self.file_absensi).parent() {
            if !folder.as_os_str().is_empty() {
                self.folder_absensi = folder.display().to_string();
            }
        }
        self.file_absensi.clear();
        for folder in [&mut self.folder_absensi, &mut self.folder_output] {
            if !folder.is_empty() && !ada(Path::new(folder.as_str()), true) {
                folder.clear();
            }
        }
        let mut hilang = Vec::new();
        for profil in &mut self.profil {
            if !profil.file.is_empty() && !ada(Path::new(&profil.file), false) {
                profil.file.clear();
                hilang.push(profil.nama.clone());
            }
        }
        hilang
    }

    pub fn path() -> PathBuf {
        exe_dir().join(CONFIG_FILE)
    }

    pub fn load() -> (Self, Option<String>) {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(s) => match toml::from_str::<Config>(&s) {
                Ok(c) => (c, None),
                Err(e) => (
                    Config::default(),
                    Some(format!(
                        "Gagal membaca {}: {e}. Memakai pengaturan default.",
                        path.display()
                    )),
                ),
            },
            Err(_) => (Config::default(), None),
        }
    }

    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::path();
        let s = toml::to_string_pretty(self)?;
        std::fs::write(&path, s).with_context(|| format!("menyimpan {}", path.display()))?;
        Ok(path)
    }

    pub fn grup(&self, nama: &str) -> Option<&GrupJadwal> {
        self.grup.iter().find(|g| g.nama == nama)
    }

    /// Path template slip; relatif terhadap folder .exe jika bukan path absolut.
    pub fn template_slip_path() -> PathBuf {
        let p = PathBuf::from(TEMPLATE_SLIP);
        let cand = exe_dir().join(&p);
        if cand.exists() {
            cand
        } else {
            p
        }
    }
}

/// File kerja (absensi, file karyawan, folder hasil) yang diingat per pengguna Windows.
///
/// Dipakai di RemoteApp: `program-gaji.toml` di folder program dipakai bersama semua
/// pengguna server, jadi path file tiap pengguna disimpan di file terpisah per nama
/// pengguna Windows, di folder `file-kerja` di samping .exe.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileKerja {
    pub file_absensi: String,
    pub folder_absensi: String,
    pub folder_output: String,
    /// Nama profil → path file karyawan.
    pub profil: BTreeMap<String, String>,
}

impl FileKerja {
    pub fn dari(cfg: &Config) -> Self {
        Self {
            file_absensi: cfg.file_absensi.clone(),
            folder_absensi: cfg.folder_absensi.clone(),
            folder_output: cfg.folder_output.clone(),
            profil: cfg
                .profil
                .iter()
                .filter(|p| !p.file.is_empty())
                .map(|p| (p.nama.clone(), p.file.clone()))
                .collect(),
        }
    }

    /// Mengisi path ke `cfg`, hanya yang lolos `boleh` (mis. masih ada di drive pengguna).
    pub fn terapkan(&self, cfg: &mut Config, boleh: impl Fn(&Path, bool) -> bool) {
        if boleh(Path::new(&self.file_absensi), false) {
            cfg.file_absensi = self.file_absensi.clone();
        }
        if boleh(Path::new(&self.folder_absensi), true) {
            cfg.folder_absensi = self.folder_absensi.clone();
        }
        if boleh(Path::new(&self.folder_output), true) {
            cfg.folder_output = self.folder_output.clone();
        }
        for p in &mut cfg.profil {
            if let Some(file) = self.profil.get(&p.nama) {
                if boleh(Path::new(file), false) {
                    p.file = file.clone();
                }
            }
        }
    }

    /// `<folder program>\file-kerja\<nama pengguna Windows>.toml`.
    pub fn path() -> Option<PathBuf> {
        let user: String = std::env::var("USERNAME")
            .ok()?
            .trim()
            .chars()
            .map(|c| {
                if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        if user.is_empty() || user.chars().all(|c| c == '.') {
            return None;
        }
        Some(exe_dir().join(FILE_KERJA_DIR).join(format!("{user}.toml")))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path().context("Nama pengguna Windows tidak ditemukan")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, toml::to_string_pretty(self)?)
            .with_context(|| format!("menyimpan {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulai_sesi_mengingat_folder_absensi_dan_melupakan_file_hilang() {
        let mut cfg = Config {
            file_absensi: r"C:\Absen\maret.csv".into(),
            folder_output: r"C:\Hilang".into(),
            ..Config::default()
        };
        cfg.profil[0].file = r"C:\Data\ada.xlsx".into();
        cfg.profil[1].file = r"C:\Data\pindah.xlsx".into();

        let hilang = cfg.mulai_sesi(|p, _| {
            !p.to_string_lossy().contains("ilang") && !p.ends_with("pindah.xlsx")
        });

        assert!(cfg.file_absensi.is_empty());
        assert_eq!(cfg.folder_absensi, r"C:\Absen");
        assert!(cfg.folder_output.is_empty());
        assert_eq!(cfg.profil[0].file, r"C:\Data\ada.xlsx");
        assert!(cfg.profil[1].file.is_empty());
        assert_eq!(hilang, vec![cfg.profil[1].nama.clone()]);
    }

    #[test]
    fn file_kerja_hanya_menerapkan_path_yang_boleh() {
        let mut asal = Config {
            file_absensi: "ada.csv".into(),
            folder_output: "hilang".into(),
            ..Config::default()
        };
        asal.profil[0].file = "ada.xlsx".into();
        asal.profil[1].file = "hilang.xlsx".into();
        let simpan = FileKerja::dari(&asal);
        let simpan: FileKerja = toml::from_str(&toml::to_string(&simpan).unwrap()).unwrap();

        let mut cfg = Config::default();
        simpan.terapkan(&mut cfg, |p, _| p.to_string_lossy().starts_with("ada"));

        assert_eq!(cfg.file_absensi, "ada.csv");
        assert!(cfg.folder_output.is_empty());
        assert_eq!(cfg.profil[0].file, "ada.xlsx");
        assert!(cfg.profil[1].file.is_empty());
    }

    #[test]
    fn config_roundtrip() {
        let c = Config::default();
        let s = toml::to_string_pretty(&c).unwrap();
        let c2: Config = toml::from_str(&s).unwrap();
        assert_eq!(c2.profil.len(), 4);
    }

    #[test]
    fn melupakan_file_kerja() {
        let mut cfg = Config {
            file_absensi: "absensi.csv".into(),
            folder_absensi: "Absen".into(),
            folder_output: "Hasil".into(),
            ..Config::default()
        };
        cfg.profil[0].file = "karyawan.xlsx".into();

        cfg.lupakan_file_kerja();

        assert!(cfg.file_absensi.is_empty());
        assert!(cfg.folder_absensi.is_empty());
        assert!(cfg.folder_output.is_empty());
        assert!(cfg.profil.iter().all(|p| p.file.is_empty()));
    }
}
