//! Menjalankan seluruh proses: baca absensi + file karyawan → hitung → tulis Excel.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};

use crate::calc::{hitung_absen, hitung_gaji, BarisHari, InputGrup, Periode};
use crate::config::{Config, JenisFile};
use crate::input::{baca_karyawan, normalisasi_nama, Absensi};
use crate::output::{
    nama_file, tulis_profil, tulis_tidak_terdaftar, HasilKaryawan, HasilProfil, TidakTerdaftar,
};

pub struct Permintaan {
    pub folder_output: PathBuf,
    pub password: String,
    pub periode: Periode,
    /// Nama grup → input HK / PH
    pub input_grup: HashMap<String, InputGrup>,
}

/// Ringkasan satu file output (untuk ditampilkan di UI).
#[derive(Debug, Clone)]
pub struct RingkasanFile {
    pub judul: String,
    pub path: PathBuf,
    pub jenis: Option<JenisFile>,
    pub jumlah: usize,
    pub tanpa_absen: usize,
    pub total_gaji: Option<i64>,
}

#[derive(Default)]
pub struct Laporan {
    pub log: Vec<String>,
    pub file: Vec<PathBuf>,
    pub ringkasan: Vec<RingkasanFile>,
}

pub fn proses(cfg: &Config, absensi: &Absensi, req: &Permintaan) -> Result<Laporan> {
    let mut lap = Laporan::default();
    let aturan = &cfg.aturan;
    let p = &req.periode;
    if p.dari > p.sampai {
        bail!("Periode tidak valid: tanggal awal setelah tanggal akhir");
    }
    if !req.folder_output.is_dir() {
        bail!(
            "Folder output tidak ditemukan: {}",
            req.folder_output.display()
        );
    }

    let norm = |s: &str| normalisasi_nama(s, aturan.nama_abaikan_kapital);
    let mut indeks: HashMap<String, &str> = HashMap::new();
    for nama in absensi.per_nama.keys() {
        indeks.insert(norm(nama), nama.as_str());
    }

    let mut terpakai: BTreeSet<String> = BTreeSet::new();
    let mut asal: BTreeMap<String, String> = BTreeMap::new(); // nama → profil pertama

    let aktif: Vec<_> = cfg.profil.iter().filter(|p| p.aktif).collect();
    if aktif.is_empty() {
        bail!("Tidak ada file karyawan yang aktif");
    }

    for profil in aktif {
        if profil.file.trim().is_empty() {
            lap.log
                .push(format!("⚠ {}: file belum dipilih, dilewati.", profil.nama));
            continue;
        }
        let grup = cfg
            .grup(&profil.grup)
            .ok_or_else(|| {
                anyhow!(
                    "{}: grup jadwal '{}' tidak ada di pengaturan",
                    profil.nama,
                    profil.grup
                )
            })?
            .clone();
        let input = *req
            .input_grup
            .get(&grup.nama)
            .ok_or_else(|| anyhow!("Input hari kerja untuk grup '{}' belum diisi", grup.nama))?;

        let fk = baca_karyawan(Path::new(&profil.file), &req.password)
            .map_err(|e| anyhow!("{}: {e:#}", profil.nama))?;
        let mut hasil = Vec::with_capacity(fk.karyawan.len());
        let mut tanpa_absen = 0;
        for k in fk.karyawan {
            let key = norm(&k.nama);
            if let Some(prev) = asal.get(&key) {
                lap.log.push(format!(
                    "⚠ '{}' ada di {} dan {}",
                    k.nama, prev, profil.nama
                ));
            } else {
                asal.insert(key.clone(), profil.nama.clone());
            }
            let hari = indeks.get(&key).and_then(|n| absensi.per_nama.get(*n));
            let (absen, gaji) = match hari {
                Some(h) => {
                    terpakai.insert(key);
                    let a = hitung_absen(&k, h, &grup, aturan, p);
                    let g = (profil.jenis == JenisFile::Cash)
                        .then(|| hitung_gaji(&k, &a, &grup, aturan, input));
                    (Some(a), g)
                }
                None => {
                    tanpa_absen += 1;
                    (None, None)
                }
            };
            hasil.push(HasilKaryawan {
                karyawan: k,
                absen,
                gaji,
            });
        }
        hasil.sort_by(|a, b| {
            a.karyawan
                .nama
                .to_lowercase()
                .cmp(&b.karyawan.nama.to_lowercase())
        });

        let hp = HasilProfil {
            profil: profil.clone(),
            grup,
            input,
            karyawan: hasil,
        };
        let path = req
            .folder_output
            .join(nama_file(&cfg.format_nama_output, &profil.nama, p));
        tulis_profil(&path, &hp, aturan, p)?;

        let total: i64 = hp
            .karyawan
            .iter()
            .filter_map(|k| k.gaji.map(|g| g.total()))
            .sum();
        let mut msg = format!(
            "✔ {} [{}]: {} karyawan: {}",
            profil.nama,
            hp.grup.nama,
            hp.karyawan.len(),
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        if profil.jenis == JenisFile::Cash {
            msg += &format!(" (total gaji Rp {})", format_rupiah(total));
        }
        lap.log.push(msg);
        if tanpa_absen > 0 {
            lap.log.push(format!(
                "   ⚠ {tanpa_absen} karyawan tidak ditemukan di absensi (lihat kolom Keterangan)"
            ));
        }
        lap.ringkasan.push(RingkasanFile {
            judul: profil.nama.clone(),
            path: path.clone(),
            jenis: Some(profil.jenis),
            jumlah: hp.karyawan.len(),
            tanpa_absen,
            total_gaji: (profil.jenis == JenisFile::Cash).then_some(total),
        });
        lap.file.push(path);
    }

    // Nama di absensi yang tidak ada di file karyawan mana pun.
    let mut tt = Vec::new();
    for (nama, hari) in &absensi.per_nama {
        if terpakai.contains(&norm(nama)) {
            continue;
        }
        let baris: Vec<BarisHari> = hari
            .iter()
            .filter(|h| h.tanggal >= p.dari && h.tanggal <= p.sampai)
            .map(|h| BarisHari {
                tanggal: Some(h.tanggal),
                tap_pertama: Some(h.tap_pertama),
                tap_terakhir: Some(h.tap_terakhir),
                cek_ulang: (h.tap_terakhir - h.tap_pertama).num_seconds().abs()
                    <= aturan.cek_ulang_menit * 60,
                ..Default::default()
            })
            .collect();
        if !baris.is_empty() {
            tt.push(TidakTerdaftar {
                nama: nama.clone(),
                baris,
            });
        }
    }
    if !tt.is_empty() {
        let path = req
            .folder_output
            .join(nama_file(&cfg.format_nama_output, "TIDAK TERDAFTAR", p));
        tulis_tidak_terdaftar(&path, &tt, aturan, p)?;
        lap.log.push(format!(
            "⚠ {} nama di absensi tidak ada di file karyawan: {}",
            tt.len(),
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        lap.ringkasan.push(RingkasanFile {
            judul: "Tidak terdaftar".into(),
            path: path.clone(),
            jenis: None,
            jumlah: tt.len(),
            tanpa_absen: 0,
            total_gaji: None,
        });
        lap.file.push(path);
    }
    Ok(lap)
}

pub fn format_rupiah(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if v < 0 {
        format!("-{out}")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rupiah() {
        assert_eq!(super::format_rupiah(1_234_567), "1.234.567");
        assert_eq!(super::format_rupiah(-500), "-500");
    }
}

/// Uji end-to-end dengan file contoh asli:
/// `GAJI_SAMPLE_DIR=... GAJI_OUT_DIR=... GAJI_PASSWORD=... cargo test e2e -- --ignored --nocapture`
#[cfg(test)]
mod e2e {
    use super::*;

    #[test]
    #[ignore]
    fn proses_file_contoh() {
        let dir = PathBuf::from(std::env::var("GAJI_SAMPLE_DIR").expect("GAJI_SAMPLE_DIR"));
        let out = PathBuf::from(std::env::var("GAJI_OUT_DIR").expect("GAJI_OUT_DIR"));
        let mut cfg = Config::default();
        for p in cfg.profil.iter_mut() {
            p.file = dir
                .join("Sample")
                .join(format!("{}.xlsx", p.nama))
                .display()
                .to_string();
        }
        let abs = crate::input::baca_absensi(&dir.join("kkg_absensi (1).csv")).unwrap();
        let periode = Periode {
            dari: abs.waktu_min.unwrap().date(),
            sampai: abs.waktu_max.unwrap().date(),
            libur: Default::default(),
        };
        let input_grup = cfg
            .grup
            .iter()
            .map(|g| {
                let hk = periode.jumlah_hari_kerja(g);
                (
                    g.nama.clone(),
                    InputGrup {
                        hari_kerja: hk,
                        premi_hadir: hk,
                    },
                )
            })
            .collect();
        let req = Permintaan {
            folder_output: out.clone(),
            password: std::env::var("GAJI_PASSWORD").unwrap_or_default(),
            periode,
            input_grup,
        };
        let lap = proses(&cfg, &abs, &req).unwrap();
        for l in &lap.log {
            println!("{l}");
        }
        let cash = lap
            .file
            .iter()
            .find(|f| f.to_string_lossy().contains("OFF-CASH"))
            .unwrap();
        let (slip, n) =
            crate::slip::buat_slip(cash, &dir.join("Setting").join("Print - Master.xlsx"), &out)
                .unwrap();
        println!("slip {n} → {}", slip.display());
    }
}
