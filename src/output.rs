//! Menulis file output Excel "Perhitungan Gaji".

use std::path::Path;

use anyhow::{Context, Result};
use rust_xlsxwriter::{Color, Format, FormatBorder, Formula, Workbook, Worksheet, XlsxError};

use crate::calc::{nama_hari, BarisHari, Gaji, HasilAbsen, InputGrup, Periode};
use crate::config::{Aturan, GrupJadwal, JenisFile, Profil};
use crate::input::{date_ke_serial, time_ke_serial, Karyawan, Nilai};

pub struct HasilKaryawan {
    pub karyawan: Karyawan,
    /// `None` jika nama tidak ditemukan di absensi.
    pub absen: Option<HasilAbsen>,
    pub gaji: Option<Gaji>,
}

pub struct HasilProfil {
    pub profil: Profil,
    pub grup: GrupJadwal,
    pub input: InputGrup,
    pub karyawan: Vec<HasilKaryawan>,
}

pub struct TidakTerdaftar {
    pub nama: String,
    pub baris: Vec<BarisHari>,
}

struct Fmt {
    header: Format,
    tanggal: Format,
    jam: Format,
    uang: Format,
    angka: Format,
}

impl Fmt {
    fn new() -> Self {
        Self {
            header: Format::new()
                .set_bold()
                .set_background_color(Color::RGB(0xD9E1F2))
                .set_border(FormatBorder::Thin),
            tanggal: Format::new().set_num_format("dd/mm/yyyy"),
            jam: Format::new().set_num_format("hh:mm:ss"),
            uang: Format::new().set_num_format("#,##0"),
            angka: Format::new().set_num_format("0.##"),
        }
    }
}

fn header(ws: &mut Worksheet, f: &Fmt, cols: &[&str]) -> Result<(), XlsxError> {
    for (i, c) in cols.iter().enumerate() {
        ws.write_string_with_format(0, i as u16, *c, &f.header)?;
    }
    ws.set_freeze_panes(1, 1)?;
    Ok(())
}

fn tulis_nilai(ws: &mut Worksheet, f: &Fmt, r: u32, c: u16, v: &Nilai) -> Result<(), XlsxError> {
    match v {
        Nilai::Kosong => {}
        Nilai::Angka(x) => {
            ws.write_number(r, c, *x)?;
        }
        Nilai::Teks(s) => {
            ws.write_string(r, c, s)?;
        }
        Nilai::Tanggal(x) => {
            let fmt = if *x < 1.0 { &f.jam } else { &f.tanggal };
            ws.write_number_with_format(r, c, *x, fmt)?;
        }
    }
    Ok(())
}

fn tulis_jam(
    ws: &mut Worksheet,
    f: &Fmt,
    r: u32,
    c: u16,
    t: Option<chrono::NaiveTime>,
) -> Result<(), XlsxError> {
    if let Some(t) = t {
        ws.write_number_with_format(r, c, time_ke_serial(t), &f.jam)?;
    }
    Ok(())
}

pub fn nama_file(format: &str, profil: &str, periode: &Periode) -> String {
    let bulan = periode.sampai.format("%b'%y").to_string().to_uppercase();
    let s = format
        .replace("{profil}", profil)
        .replace("{dari}", &periode.dari.format("%Y-%m-%d").to_string())
        .replace("{sampai}", &periode.sampai.format("%Y-%m-%d").to_string())
        .replace("{bulan}", &bulan);
    // karakter yang tidak boleh di nama file Windows
    s.chars()
        .map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect()
}

fn sheet_keypad(
    wb: &mut Workbook,
    f: &Fmt,
    data: &[(String, &[BarisHari])],
    tanpa_data: bool,
) -> Result<(), XlsxError> {
    let ws = wb.add_worksheet().set_name("Data Keypad")?;
    let mut cols = vec![
        "Nama",
        "Tanggal",
        "Hari",
        "Tap Pertama",
        "Tap Terakhir",
        "Cek Ulang",
        "Absen",
        "Pulang Awal",
        "Menit PA",
        "Telat",
        "Menit Telat",
        "Lembur",
        "Jam Lembur",
        "Hari Libur",
        "Keterangan",
    ];
    if tanpa_data {
        cols.push("Tidak Ada Data");
    }
    header(ws, f, &cols)?;
    let mut r = 1u32;
    for (nama, baris) in data {
        for b in baris.iter() {
            ws.write_string(r, 0, nama)?;
            if let Some(d) = b.tanggal {
                ws.write_number_with_format(r, 1, date_ke_serial(d), &f.tanggal)?;
                ws.write_string(r, 2, nama_hari(d))?;
            }
            tulis_jam(ws, f, r, 3, b.tap_pertama)?;
            tulis_jam(ws, f, r, 4, b.tap_terakhir)?;
            if b.cek_ulang {
                ws.write_string(r, 5, "Cek Ulang")?;
            }
            if b.absen {
                ws.write_string(r, 6, "Absen")?;
            }
            if let Some(m) = b.menit_pulang_awal {
                ws.write_string(r, 7, "Pulang Awal")?;
                ws.write_number(r, 8, m as f64)?;
            }
            if let Some(m) = b.menit_telat {
                ws.write_string(r, 9, "Telat")?;
                ws.write_number(r, 10, m as f64)?;
            }
            if let Some(j) = b.jam_lembur {
                ws.write_string(r, 11, "Lembur")?;
                ws.write_number_with_format(r, 12, j, &f.angka)?;
            }
            if b.hari_libur {
                ws.write_string(r, 13, "Libur")?;
            }
            if !b.keterangan.is_empty() {
                ws.write_string(r, 14, &b.keterangan)?;
            }
            if tanpa_data {
                ws.write_string(r, 15, "Tidak Ada Data")?;
            }
            r += 1;
        }
    }
    ws.autofilter(0, 0, r.saturating_sub(1).max(1), cols.len() as u16 - 1)?;
    ws.autofit();
    Ok(())
}

fn sheet_info(
    wb: &mut Workbook,
    f: &Fmt,
    h: Option<&HasilProfil>,
    aturan: &Aturan,
    periode: &Periode,
) -> Result<(), XlsxError> {
    let ws = wb.add_worksheet().set_name("Info")?;
    let mut rows: Vec<(String, String)> = vec![
        (
            "Dibuat".into(),
            chrono::Local::now().format("%d/%m/%Y %H:%M").to_string(),
        ),
        (
            "Periode".into(),
            format!(
                "{} s/d {}",
                periode.dari.format("%d/%m/%Y"),
                periode.sampai.format("%d/%m/%Y")
            ),
        ),
        (
            "Tanggal libur".into(),
            if periode.libur.is_empty() {
                "-".into()
            } else {
                periode
                    .libur
                    .iter()
                    .map(|d| d.format("%d/%m/%Y").to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        ),
    ];
    if let Some(h) = h {
        let g = &h.grup;
        rows.extend([
            ("Profil".into(), h.profil.nama.clone()),
            ("Jenis".into(), h.profil.jenis.label().into()),
            ("Grup jadwal".into(), g.nama.clone()),
            ("Hari kerja".into(), g.ringkasan_hari()),
            (
                "Hadir di hari libur".into(),
                g.hadir_hari_libur.label().into(),
            ),
            (
                "Istirahat lembur libur (menit)".into(),
                g.istirahat_libur_menit.to_string(),
            ),
            (
                "Pengali lembur libur".into(),
                g.pengali_lembur_libur.to_string(),
            ),
            (
                "Pembagi gaji pokok".into(),
                g.pembagi_gaji_pokok.to_string(),
            ),
            (
                "Input hari kerja (HK)".into(),
                h.input.hari_kerja.to_string(),
            ),
            (
                "Input premi hadir (PH)".into(),
                h.input.premi_hadir.to_string(),
            ),
        ]);
    }
    rows.extend([
        (
            "Batas lembur (menit)".into(),
            aturan.lembur_min_menit.to_string(),
        ),
        (
            "Satuan lembur (menit)".into(),
            aturan.lembur_satuan_menit.to_string(),
        ),
        (
            "Cek ulang jika ≤ (menit)".into(),
            aturan.cek_ulang_menit.to_string(),
        ),
        (
            "Toleransi premi (menit)".into(),
            aturan.premi_toleransi_menit.to_string(),
        ),
        (
            "Premi hadir % (0,1,2.. hari telat)".into(),
            aturan
                .premi_persen
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(" / "),
        ),
    ]);
    header(ws, f, &["Pengaturan", "Nilai"])?;
    for (i, (k, v)) in rows.iter().enumerate() {
        ws.write_string(i as u32 + 1, 0, k)?;
        ws.write_string(i as u32 + 1, 1, v)?;
    }
    ws.autofit();
    Ok(())
}

const KOL_GAJI: [&str; 26] = [
    "Nama",
    "Bagian",
    "Awal Kerja",
    "Gaji Pokok",
    "Gaji Harian",
    "Uang Makan",
    "Premi Hadir",
    "Tunjangan",
    "Lembur",
    "Angsuran",
    "Total Gaji",
    "Hari Kerja",
    "Terlambat / Pulang Awal",
    "Ijin",
    "Sakit",
    "Alpha",
    "Total Menit",
    "Jam Lembur",
    "Jam Lembur Libur",
    "Hari Absen",
    "Absensi From",
    "Absensi To",
    "Input Hari Kerja",
    "Input Premi Hadir",
    "Grup",
    "Keterangan",
];

fn sheet_gaji(
    wb: &mut Workbook,
    f: &Fmt,
    h: &HasilProfil,
    aturan: &Aturan,
    periode: &Periode,
) -> Result<(), XlsxError> {
    let ws = wb.add_worksheet().set_name("Gaji")?;
    header(ws, f, &KOL_GAJI)?;
    for (i, hk) in h.karyawan.iter().enumerate() {
        let r = i as u32 + 1;
        let k = &hk.karyawan;
        ws.write_string(r, 0, &k.nama)?;
        tulis_nilai(ws, f, r, 1, &k.bagian)?;
        tulis_nilai(ws, f, r, 2, &k.awal_kerja)?;
        if let (Some(a), Some(g)) = (&hk.absen, &hk.gaji) {
            for (c, v) in [
                g.gaji_pokok,
                g.gaji_harian,
                g.uang_makan,
                g.premi_hadir,
                g.tunjangan,
                g.lembur,
                g.angsuran,
            ]
            .iter()
            .enumerate()
            {
                ws.write_number_with_format(r, 3 + c as u16, *v as f64, &f.uang)?;
            }
            let jl_kerja = crate::calc::jam_lembur(a.detik_lembur_kerja, aturan);
            let jl_libur = crate::calc::jam_lembur(a.detik_lembur_libur, aturan);
            ws.write_number(r, 11, a.hari_masuk as f64)?;
            ws.write_number(r, 12, a.hari_telat as f64)?;
            ws.write_number(r, 16, a.menit_telat() as f64)?;
            ws.write_number_with_format(r, 17, jl_kerja + jl_libur, &f.angka)?;
            ws.write_number_with_format(r, 18, jl_libur, &f.angka)?;
            ws.write_number(r, 19, a.hari_absen as f64)?;
        } else {
            ws.write_string(r, 25, "Tidak ada data absensi")?;
        }
        let n = r + 1;
        ws.write_formula_with_format(
            r,
            10,
            Formula::new(format!("=SUM(D{n}:I{n})-J{n}")),
            &f.uang,
        )?;
        ws.write_string(r, 24, &h.grup.nama)?;
    }
    if !h.karyawan.is_empty() {
        ws.write_number_with_format(1, 20, date_ke_serial(periode.dari), &f.tanggal)?;
        ws.write_number_with_format(1, 21, date_ke_serial(periode.sampai), &f.tanggal)?;
        ws.write_number(1, 22, h.input.hari_kerja as f64)?;
        ws.write_number(1, 23, h.input.premi_hadir as f64)?;
        let last = h.karyawan.len() as u32 + 1;
        let tr = last;
        ws.write_string_with_format(tr, 0, "TOTAL", &f.header)?;
        for c in 3u16..=10 {
            let col = rust_xlsxwriter::utility::column_number_to_name(c);
            ws.write_formula_with_format(
                tr,
                c,
                Formula::new(format!("=SUM({col}2:{col}{last})")),
                &f.uang,
            )?;
        }
    }
    ws.autofit();
    Ok(())
}

const KOL_TF: [&str; 16] = [
    "NAMA",
    "Jam Masuk",
    "Jam Pulang",
    "Jam Masuk Sabtu",
    "Jam Pulang Sabtu",
    "BAGIAN",
    "AWAL MASUK KERJA",
    "Hari Kerja",
    "Terlambat / Pulang Awal",
    "Menit Telat",
    "Lembur",
    "Lembur Libur",
    "Hari Absen",
    "Absensi From",
    "Absensi To",
    "Keterangan",
];

fn sheet_tanpa_gaji(
    wb: &mut Workbook,
    f: &Fmt,
    h: &HasilProfil,
    aturan: &Aturan,
    periode: &Periode,
) -> Result<(), XlsxError> {
    let ws = wb.add_worksheet().set_name("Tanpa Gaji")?;
    header(ws, f, &KOL_TF)?;
    for (i, hk) in h.karyawan.iter().enumerate() {
        let r = i as u32 + 1;
        let k = &hk.karyawan;
        ws.write_string(r, 0, &k.nama)?;
        tulis_jam(ws, f, r, 1, k.jam_masuk)?;
        tulis_jam(ws, f, r, 2, k.jam_pulang)?;
        tulis_jam(ws, f, r, 3, k.jam_masuk_sabtu)?;
        tulis_jam(ws, f, r, 4, k.jam_pulang_sabtu)?;
        tulis_nilai(ws, f, r, 5, &k.bagian)?;
        tulis_nilai(ws, f, r, 6, &k.awal_kerja)?;
        match &hk.absen {
            Some(a) => {
                let jl_kerja = crate::calc::jam_lembur(a.detik_lembur_kerja, aturan);
                let jl_libur = crate::calc::jam_lembur(a.detik_lembur_libur, aturan);
                ws.write_number(r, 7, a.hari_masuk as f64)?;
                ws.write_number(r, 8, a.hari_telat as f64)?;
                ws.write_number(r, 9, a.menit_telat() as f64)?;
                ws.write_number_with_format(r, 10, jl_kerja + jl_libur, &f.angka)?;
                ws.write_number_with_format(r, 11, jl_libur, &f.angka)?;
                ws.write_number(r, 12, a.hari_absen as f64)?;
            }
            None => {
                for c in 7..=12 {
                    ws.write_string(r, c, "-")?;
                }
                ws.write_string(r, 15, "Tidak ada data absensi")?;
            }
        }
    }
    if !h.karyawan.is_empty() {
        ws.write_number_with_format(1, 13, date_ke_serial(periode.dari), &f.tanggal)?;
        ws.write_number_with_format(1, 14, date_ke_serial(periode.sampai), &f.tanggal)?;
    }
    ws.autofit();
    Ok(())
}

pub fn tulis_profil(
    path: &Path,
    h: &HasilProfil,
    aturan: &Aturan,
    periode: &Periode,
) -> Result<()> {
    let f = Fmt::new();
    let mut wb = Workbook::new();
    let build = |wb: &mut Workbook| -> Result<(), XlsxError> {
        match h.profil.jenis {
            JenisFile::Cash => sheet_gaji(wb, &f, h, aturan, periode)?,
            JenisFile::Transfer => sheet_tanpa_gaji(wb, &f, h, aturan, periode)?,
        }
        let data: Vec<(String, &[BarisHari])> = h
            .karyawan
            .iter()
            .filter_map(|k| {
                k.absen
                    .as_ref()
                    .map(|a| (k.karyawan.nama.clone(), a.baris.as_slice()))
            })
            .collect();
        sheet_keypad(wb, &f, &data, false)?;
        sheet_info(wb, &f, Some(h), aturan, periode)?;
        Ok(())
    };
    build(&mut wb).context("menyusun workbook")?;
    wb.save(path).with_context(|| {
        format!(
            "menyimpan {} (file sedang dibuka di Excel?)",
            path.display()
        )
    })?;
    Ok(())
}

pub fn tulis_tidak_terdaftar(
    path: &Path,
    data: &[TidakTerdaftar],
    aturan: &Aturan,
    periode: &Periode,
) -> Result<()> {
    let f = Fmt::new();
    let mut wb = Workbook::new();
    let rows: Vec<(String, &[BarisHari])> = data
        .iter()
        .map(|t| (t.nama.clone(), t.baris.as_slice()))
        .collect();
    sheet_keypad(&mut wb, &f, &rows, true).context("menyusun workbook")?;
    sheet_info(&mut wb, &f, None, aturan, periode).context("menyusun workbook")?;
    wb.save(path)
        .with_context(|| format!("menyimpan {}", path.display()))?;
    Ok(())
}
