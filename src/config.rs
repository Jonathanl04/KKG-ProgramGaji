//! Konfigurasi program (disimpan sebagai `program-gaji.toml` di samping .exe).
//!
//! Semua aturan perhitungan yang mungkin berubah (hari kerja, batas lembur,
//! toleransi premi, dll.) ada di sini,
//! sehingga perubahan kebijakan cukup diatur dari menu Pengaturan tanpa
//! mengubah kode.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "program-gaji.toml";
pub const TEMPLATE_SLIP: &str = "Setting/Print - Master.xlsx";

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
        self.folder_output.clear();
        for profil in &mut self.profil {
            profil.file.clear();
        }
    }

    pub fn path() -> PathBuf {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        dir.join(CONFIG_FILE)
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
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let cand = exe_dir.join(&p);
        if cand.exists() {
            cand
        } else {
            p
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            folder_output: "Hasil".into(),
            ..Config::default()
        };
        cfg.profil[0].file = "karyawan.xlsx".into();

        cfg.lupakan_file_kerja();

        assert!(cfg.file_absensi.is_empty());
        assert!(cfg.folder_output.is_empty());
        assert!(cfg.profil.iter().all(|p| p.file.is_empty()));
    }
}
