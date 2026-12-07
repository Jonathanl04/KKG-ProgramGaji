//! Membaca file absensi (CSV mesin absen) dan file karyawan (Excel, boleh dipassword).

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};

// ---------------------------------------------------------------------------
// Nilai sel
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Nilai {
    Kosong,
    Angka(f64),
    Teks(String),
    /// Serial tanggal/jam Excel.
    Tanggal(f64),
}

impl Nilai {
    fn from_data(d: &Data) -> Self {
        match d {
            Data::Empty | Data::Error(_) => Nilai::Kosong,
            Data::Int(i) => Nilai::Angka(*i as f64),
            Data::Float(f) => Nilai::Angka(*f),
            Data::Bool(b) => Nilai::Angka(if *b { 1.0 } else { 0.0 }),
            Data::DateTime(dt) => Nilai::Tanggal(dt.as_f64()),
            Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Nilai::Kosong
                } else {
                    Nilai::Teks(t.to_string())
                }
            }
        }
    }

    pub fn teks(&self) -> String {
        match self {
            Nilai::Kosong => String::new(),
            Nilai::Angka(f) => {
                if f.fract() == 0.0 {
                    format!("{}", *f as i64)
                } else {
                    f.to_string()
                }
            }
            Nilai::Teks(s) => s.clone(),
            Nilai::Tanggal(f) => serial_ke_datetime(*f).format("%d/%m/%Y").to_string(),
        }
    }

    pub fn angka(&self) -> Option<f64> {
        match self {
            Nilai::Angka(f) | Nilai::Tanggal(f) => Some(*f),
            Nilai::Teks(s) => s.replace(',', "").parse().ok(),
            Nilai::Kosong => None,
        }
    }

    /// Jam dari sel (format jam Excel atau teks "07:00:59").
    pub fn jam(&self) -> Option<NaiveTime> {
        match self {
            Nilai::Tanggal(f) | Nilai::Angka(f) => Some(serial_ke_datetime(*f).time()),
            Nilai::Teks(s) => NaiveTime::parse_from_str(s, "%H:%M:%S")
                .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M"))
                .or_else(|_| NaiveTime::parse_from_str(s, "%H.%M"))
                .ok(),
            Nilai::Kosong => None,
        }
    }
}

pub fn excel_epoch() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(1899, 12, 30)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
}

pub fn serial_ke_datetime(f: f64) -> NaiveDateTime {
    let detik = (f * 86_400.0).round() as i64;
    excel_epoch() + Duration::seconds(detik)
}

pub fn datetime_ke_serial(dt: NaiveDateTime) -> f64 {
    (dt - excel_epoch()).num_seconds() as f64 / 86_400.0
}

pub fn date_ke_serial(d: NaiveDate) -> f64 {
    datetime_ke_serial(d.and_hms_opt(0, 0, 0).unwrap())
}

pub fn time_ke_serial(t: NaiveTime) -> f64 {
    (t - NaiveTime::MIN).num_seconds() as f64 / 86_400.0
}

pub fn normalisasi_nama(nama: &str, abaikan_kapital: bool) -> String {
    let n = nama.split_whitespace().collect::<Vec<_>>().join(" ");
    if abaikan_kapital {
        n.to_lowercase()
    } else {
        n
    }
}

// ---------------------------------------------------------------------------
// Absensi
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct HariAbsen {
    pub tanggal: NaiveDate,
    pub tap_pertama: NaiveTime,
    pub tap_terakhir: NaiveTime,
}

#[derive(Debug, Clone, Default)]
pub struct Absensi {
    /// Nama (seperti di CSV) → hari-hari hadir (urut tanggal).
    pub per_nama: BTreeMap<String, Vec<HariAbsen>>,
    pub waktu_min: Option<NaiveDateTime>,
    pub waktu_max: Option<NaiveDateTime>,
    pub jumlah_baris: usize,
}

fn parse_waktu(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    const FMT: [&str; 6] = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%d/%m/%Y %H:%M:%S",
        "%d/%m/%Y %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%d-%m-%Y %H:%M:%S",
    ];
    FMT.iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
}

/// Membaca CSV export mesin absen (kolom wajib: `Name`, `Time`).
/// Semua tap dikelompokkan per nama per tanggal; diambil tap pertama & terakhir.
pub fn baca_absensi(path: &Path) -> Result<Absensi> {
    let bytes = std::fs::read(path).with_context(|| format!("membuka {}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers = rdr.headers()?.clone();
    let cari = |nama: &str| {
        headers
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(nama))
    };
    let i_nama = cari("Name")
        .or_else(|| cari("Nama"))
        .ok_or_else(|| anyhow!("Kolom 'Name' tidak ditemukan di CSV absensi"))?;
    let i_waktu = cari("Time")
        .or_else(|| cari("Waktu"))
        .ok_or_else(|| anyhow!("Kolom 'Time' tidak ditemukan di CSV absensi"))?;

    let mut tap: BTreeMap<String, BTreeMap<NaiveDate, Vec<NaiveTime>>> = BTreeMap::new();
    let mut abs = Absensi::default();
    for (n, rec) in rdr.records().enumerate() {
        let rec = rec.with_context(|| format!("CSV baris {}", n + 2))?;
        let nama = rec.get(i_nama).unwrap_or("").trim().to_string();
        let w = rec.get(i_waktu).unwrap_or("");
        if nama.is_empty() || w.trim().is_empty() {
            continue;
        }
        let Some(dt) = parse_waktu(w) else {
            bail!("CSV baris {}: format waktu tidak dikenal: '{}'", n + 2, w);
        };
        abs.jumlah_baris += 1;
        abs.waktu_min = Some(abs.waktu_min.map_or(dt, |m| m.min(dt)));
        abs.waktu_max = Some(abs.waktu_max.map_or(dt, |m| m.max(dt)));
        tap.entry(nama)
            .or_default()
            .entry(dt.date())
            .or_default()
            .push(dt.time());
    }
    for (nama, hari) in tap {
        let v = hari
            .into_iter()
            .map(|(tanggal, mut jam)| {
                jam.sort();
                HariAbsen {
                    tanggal,
                    tap_pertama: jam[0],
                    tap_terakhir: *jam.last().unwrap(),
                }
            })
            .collect();
        abs.per_nama.insert(nama, v);
    }
    if abs.per_nama.is_empty() {
        bail!("CSV absensi tidak berisi data");
    }
    Ok(abs)
}

// ---------------------------------------------------------------------------
// File karyawan
// ---------------------------------------------------------------------------

/// Tarif gaji per karyawan. `None` = "-" / tidak berlaku.
#[derive(Debug, Clone, Default)]
pub struct Tarif {
    pub gaji_pokok: Option<f64>,
    pub gaji_harian: Option<f64>,
    pub uang_makan: Option<f64>,
    pub premi_hadir: Option<f64>,
    pub tunjangan: Option<f64>,
    pub lembur: Option<f64>,
    pub angsuran: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Karyawan {
    pub nama: String,
    pub bagian: Nilai,
    pub awal_kerja: Nilai,
    pub jam_masuk: Option<NaiveTime>,
    pub jam_pulang: Option<NaiveTime>,
    pub jam_masuk_sabtu: Option<NaiveTime>,
    pub jam_pulang_sabtu: Option<NaiveTime>,
    pub tarif: Tarif,
}

#[derive(Debug, Clone)]
pub struct FileKaryawan {
    pub karyawan: Vec<Karyawan>,
}

/// True jika file Excel dipassword (disimpan sebagai OLE compound file).
pub fn perlu_password(path: &Path) -> bool {
    use std::io::Read;
    let mut buf = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok()
        && buf == [0xD0, 0xCF, 0x11, 0xE0]
}

fn baca_bytes_excel(path: &Path, password: &str) -> Result<Vec<u8>> {
    let raw = std::fs::read(path).with_context(|| format!("membuka {}", path.display()))?;
    // File Office terenkripsi disimpan sebagai OLE compound file (D0 CF 11 E0).
    let ole = raw.len() > 8 && raw[..4] == [0xD0, 0xCF, 0x11, 0xE0];
    if !ole {
        return Ok(raw);
    }
    if password.is_empty() {
        bail!(
            "File {} dipassword. Isi password file gaji terlebih dahulu.",
            path.display()
        );
    }
    let dec = office_crypto::decrypt_from_bytes(raw, password)
        .map_err(|e| anyhow!("Gagal membuka {} (password salah?): {e:?}", path.display()))?;
    Ok(dec)
}

fn nilai_tarif(v: Option<&Nilai>) -> Option<f64> {
    match v? {
        Nilai::Kosong => None,
        Nilai::Teks(s) if s.trim() == "-" => None,
        n => n.angka(),
    }
}

/// Membaca sheet pertama file karyawan. Kolom dicari berdasarkan judul (baris 1),
/// jadi urutan kolom boleh berbeda.
pub fn baca_karyawan(path: &Path, password: &str) -> Result<FileKaryawan> {
    let bytes = baca_bytes_excel(path, password)?;
    let mut wb = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|e| anyhow!("Gagal membaca Excel {}: {e}", path.display()))?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or_else(|| anyhow!("{} tidak memiliki sheet", path.display()))?
        .map_err(|e| anyhow!("Gagal membaca sheet {}: {e}", path.display()))?;

    let mut rows = range.rows();
    let header: Vec<String> = rows
        .next()
        .ok_or_else(|| anyhow!("{} kosong", path.display()))?
        .iter()
        .map(|d| Nilai::from_data(d).teks().trim().to_lowercase())
        .collect();
    let col = |alias: &[&str]| {
        alias
            .iter()
            .find_map(|a| header.iter().position(|h| h == a))
    };

    let c_nama = col(&["nama", "name"])
        .ok_or_else(|| anyhow!("Kolom 'Nama' tidak ditemukan di {}", path.display()))?;
    let c_bagian = col(&["bagian"]);
    let c_awal = col(&["awal kerja", "awal masuk kerja"]);
    let c_masuk = col(&["jam masuk"]);
    let c_pulang = col(&["jam pulang"]);
    let c_masuk_s = col(&["jam masuk sabtu"]);
    let c_pulang_s = col(&["jam pulang sabtu"]);
    let c_gp = col(&["gaji pokok"]);
    let c_gh = col(&["gaji harian"]);
    let c_um = col(&["uang makan"]);
    let c_ph = col(&["premi hadir"]);
    let c_tj = col(&["tunjangan"]);
    let c_lb = col(&["lembur"]);
    let c_an = col(&["angsuran"]);

    let mut karyawan = Vec::new();
    for row in rows {
        let cells: Vec<Nilai> = row.iter().map(Nilai::from_data).collect();
        let get = |c: Option<usize>| c.and_then(|i| cells.get(i));
        let nama = get(Some(c_nama)).map(Nilai::teks).unwrap_or_default();
        let nama = nama.trim().to_string();
        if nama.is_empty() {
            continue;
        }
        karyawan.push(Karyawan {
            nama,
            bagian: get(c_bagian).cloned().unwrap_or(Nilai::Kosong),
            awal_kerja: get(c_awal).cloned().unwrap_or(Nilai::Kosong),
            jam_masuk: get(c_masuk).and_then(Nilai::jam),
            jam_pulang: get(c_pulang).and_then(Nilai::jam),
            jam_masuk_sabtu: get(c_masuk_s).and_then(Nilai::jam),
            jam_pulang_sabtu: get(c_pulang_s).and_then(Nilai::jam),
            tarif: Tarif {
                gaji_pokok: nilai_tarif(get(c_gp)),
                gaji_harian: nilai_tarif(get(c_gh)),
                uang_makan: nilai_tarif(get(c_um)),
                premi_hadir: nilai_tarif(get(c_ph)),
                tunjangan: nilai_tarif(get(c_tj)),
                lembur: nilai_tarif(get(c_lb)),
                angsuran: nilai_tarif(get(c_an)),
            },
        });
    }
    Ok(FileKaryawan { karyawan })
}
