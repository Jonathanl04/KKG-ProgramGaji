//! Membuat slip gaji dari file "Perhitungan Gaji" (sheet "Gaji") memakai
//! template `Print - Master.xlsx` (3 slip per baris, 23 baris per slip).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use calamine::{open_workbook_auto, Data, Reader};
use chrono::Datelike;

use crate::input::serial_ke_datetime;

const BARIS_PER_SLIP: u32 = 23;
const SLIP_PER_BARIS: u32 = 3;
const KOLOM_PER_SLIP: u32 = 4;
const BULAN: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

fn angka(d: Option<&Data>) -> Option<f64> {
    match d? {
        Data::Int(i) => Some(*i as f64),
        Data::Float(f) => Some(*f),
        Data::DateTime(dt) => Some(dt.as_f64()),
        Data::String(s) => s.trim().replace(',', "").parse().ok(),
        _ => None,
    }
}

fn teks(d: Option<&Data>) -> String {
    match d {
        Some(Data::String(s)) => s.trim().to_string(),
        Some(Data::Int(i)) => i.to_string(),
        Some(Data::Float(f)) => f.to_string(),
        _ => String::new(),
    }
}

fn fmt_jam(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// File hasil dibuka dari atas (A1), apa pun posisi gulir/sel aktif saat template disimpan.
fn tampilan_ke_awal(sheet: &mut umya_spreadsheet::Worksheet) {
    sheet.set_active_cell("A1");
    for view in sheet.get_sheet_views_mut().get_sheet_view_list_mut().iter_mut() {
        view.set_top_left_cell("A1");
        for sel in view.get_selection_mut().iter_mut() {
            let mut a1 = umya_spreadsheet::Coordinate::default();
            a1.set_coordinate("A1");
            sel.set_active_cell(a1);
            sel.get_sequence_of_references_mut().set_sqref("A1");
        }
    }
}

pub fn buat_slip(
    file_gaji: &Path,
    template: &Path,
    folder_output: &Path,
) -> Result<(PathBuf, usize)> {
    let mut wb = open_workbook_auto(file_gaji)
        .map_err(|e| anyhow!("Gagal membuka {}: {e}", file_gaji.display()))?;
    let range = wb.worksheet_range("Gaji").map_err(|e| {
        anyhow!(
            "Sheet 'Gaji' tidak ditemukan di {} ({e}). Pilih file output CASH.",
            file_gaji.display()
        )
    })?;
    let mut rows = range.rows();
    let header: HashMap<String, usize> = rows
        .next()
        .ok_or_else(|| anyhow!("Sheet Gaji kosong"))?
        .iter()
        .enumerate()
        .map(|(i, d)| (teks(Some(d)).to_lowercase(), i))
        .collect();
    let col = |n: &str| header.get(&n.to_lowercase()).copied();
    let c_nama = col("Nama").ok_or_else(|| anyhow!("Kolom Nama tidak ada"))?;

    let data: Vec<Vec<Data>> = rows.map(|r| r.to_vec()).collect();
    let periode = col("Absensi To")
        .and_then(|c| data.first().and_then(|r| angka(r.get(c))))
        .map(|s| {
            let dt = serial_ke_datetime(s);
            format!("{} '{:02}", BULAN[dt.month0() as usize], dt.year() % 100)
        })
        .unwrap_or_default();

    let mut book = umya_spreadsheet::reader::xlsx::read(template)
        .map_err(|e| anyhow!("Gagal membuka template slip {}: {e:?}", template.display()))?;
    let sheet = book
        .get_sheet_mut(&0)
        .ok_or_else(|| anyhow!("Template slip tidak memiliki sheet"))?;

    let mut n = 0usize;
    for row in &data {
        let nama = teks(row.get(c_nama));
        if nama.is_empty() || nama.eq_ignore_ascii_case("total") {
            continue;
        }
        let get = |k: &str| col(k).and_then(|c| angka(row.get(c)));
        let i = (n as u32) / SLIP_PER_BARIS;
        let c0 = (n as u32 % SLIP_PER_BARIS) * KOLOM_PER_SLIP;
        let base = BARIS_PER_SLIP * i;
        n += 1;

        sheet
            .get_cell_mut((c0 + 2, 2 + base))
            .set_value(periode.clone());
        sheet.get_cell_mut((c0 + 2, 4 + base)).set_value(nama);
        sheet
            .get_cell_mut((c0 + 2, 5 + base))
            .set_value(col("Bagian").map(|c| teks(row.get(c))).unwrap_or_default());

        // Kode S(akit) I(jin) T(elat) L(embur) A(lpha)
        let mut kode = Vec::new();
        for (huruf, kol, jam) in [
            ("S", "Sakit", false),
            ("I", "Ijin", false),
            ("T", "Terlambat / Pulang Awal", false),
            ("L", "Jam Lembur", true),
            ("A", "Alpha", false),
        ] {
            if let Some(v) = get(kol).filter(|v| *v != 0.0) {
                kode.push(if jam {
                    format!("{huruf}{}", fmt_jam(v))
                } else {
                    format!("{huruf}{}", v as i64)
                });
            }
        }
        sheet
            .get_cell_mut((c0 + 1, 15 + base))
            .set_value(kode.join(", "));

        let hari_kerja = get("Hari Kerja").unwrap_or(0.0);
        let telat = get("Terlambat / Pulang Awal").unwrap_or(0.0);
        let mut baris = 0u32;
        for kol in [
            "Gaji Pokok",
            "Gaji Harian",
            "Uang Makan",
            "Premi Hadir",
            "Tunjangan",
            "Lembur",
            "Angsuran",
        ] {
            let Some(v) = get(kol).filter(|v| *v != 0.0) else {
                continue;
            };
            let label = match kol {
                "Gaji Harian" => format!("Gaji Harian {} hari", hari_kerja as i64),
                "Uang Makan" => format!("Uang Makan {} hari", (hari_kerja - telat) as i64),
                _ => kol.to_string(),
            };
            let v = if kol == "Angsuran" { -v } else { v };
            sheet
                .get_cell_mut((c0 + 1, 7 + base + baris))
                .set_value(label);
            sheet
                .get_cell_mut((c0 + 3, 7 + base + baris))
                .set_value_number(v);
            baris += 1;
        }
        let kol_nilai = umya_spreadsheet::helper::coordinate::string_from_column_index(&(c0 + 3));
        sheet.get_cell_mut((c0 + 3, 16 + base)).set_formula(format!(
            "SUM({kol_nilai}{}:{kol_nilai}{})",
            7 + base,
            13 + base
        ));
    }

    tampilan_ke_awal(sheet);

    let stem = file_gaji.file_stem().unwrap_or_default().to_string_lossy();
    let out = folder_output.join(format!("{stem} - Print.xlsx"));
    umya_spreadsheet::writer::xlsx::write(&book, &out)
        .map_err(|e| anyhow!("{e:?}"))
        .with_context(|| format!("menyimpan {} (file sedang dibuka?)", out.display()))?;
    Ok((out, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slip_dibuka_dari_a1_walau_template_tergulir() {
        let template = Path::new(env!("CARGO_MANIFEST_DIR")).join(crate::config::TEMPLATE_SLIP);
        let mut book = umya_spreadsheet::reader::xlsx::read(&template).unwrap();
        tampilan_ke_awal(book.get_sheet_mut(&0).unwrap());
        let dir = std::env::temp_dir().join(format!("slip-a1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("slip.xlsx");
        umya_spreadsheet::writer::xlsx::write(&book, &out).unwrap();

        let book = umya_spreadsheet::reader::xlsx::read(&out).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let sheet = book.get_sheet(&0).unwrap();
        for view in sheet.get_sheets_views().get_sheet_view_list() {
            assert!(matches!(view.get_top_left_cell(), "" | "A1"));
            for sel in view.get_selection() {
                assert_eq!(sel.get_active_cell().unwrap().to_string(), "A1");
            }
        }
    }
}
