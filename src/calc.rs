//! Logika perhitungan absensi & gaji (diterjemahkan dari Gaji.py, dengan hari
//! kerja yang bisa diatur per grup).

use std::collections::BTreeSet;

use chrono::{Datelike, NaiveDate, NaiveTime, Weekday};

use crate::config::{Aturan, GrupJadwal, HadirHariLibur, NAMA_HARI};
use crate::input::{HariAbsen, Karyawan};

#[derive(Debug, Clone)]
pub struct Periode {
    pub dari: NaiveDate,
    pub sampai: NaiveDate,
    /// Tanggal merah / libur bersama (bukan hari kerja untuk semua grup).
    pub libur: BTreeSet<NaiveDate>,
}

impl Periode {
    pub fn tanggal(&self) -> impl Iterator<Item = NaiveDate> + '_ {
        self.dari.iter_days().take_while(move |d| *d <= self.sampai)
    }

    pub fn hari_kerja(&self, grup: &GrupJadwal, d: NaiveDate) -> bool {
        grup.hari_kerja[d.weekday().num_days_from_monday() as usize] && !self.libur.contains(&d)
    }

    /// Jumlah hari kerja dalam periode untuk grup (saran nilai "Hari Kerja").
    pub fn jumlah_hari_kerja(&self, grup: &GrupJadwal) -> u32 {
        self.tanggal().filter(|d| self.hari_kerja(grup, *d)).count() as u32
    }
}

pub fn nama_hari(d: NaiveDate) -> &'static str {
    NAMA_HARI[d.weekday().num_days_from_monday() as usize]
}

/// Baris "Data Keypad" per karyawan per tanggal.
#[derive(Debug, Clone, Default)]
pub struct BarisHari {
    pub tanggal: Option<NaiveDate>,
    pub tap_pertama: Option<NaiveTime>,
    pub tap_terakhir: Option<NaiveTime>,
    pub cek_ulang: bool,
    pub absen: bool,
    /// Hari ini bukan hari kerja untuk grup ini.
    pub hari_libur: bool,
    pub menit_pulang_awal: Option<i64>,
    pub menit_telat: Option<i64>,
    pub jam_lembur: Option<f64>,
    pub keterangan: String,
}

#[derive(Debug, Clone, Default)]
pub struct HasilAbsen {
    /// Hari masuk (HM).
    pub hari_masuk: u32,
    /// Jumlah hari telat / pulang awal (HT).
    pub hari_telat: u32,
    /// Total detik telat + pulang awal.
    pub detik_telat: i64,
    pub detik_lembur_kerja: i64,
    pub detik_lembur_libur: i64,
    pub hari_absen: u32,
    pub hari_hadir_libur: u32,
    pub baris: Vec<BarisHari>,
}

impl HasilAbsen {
    pub fn menit_telat(&self) -> i64 {
        self.detik_telat / 60
    }
}

pub fn jam_lembur(detik: i64, aturan: &Aturan) -> f64 {
    let satuan = (aturan.lembur_satuan_menit.max(1) * 60) as i64;
    (detik / satuan) as f64 * satuan as f64 / 3600.0
}

fn selisih(a: NaiveTime, b: NaiveTime) -> i64 {
    (a - b).num_seconds()
}

/// Menghitung statistik absensi seorang karyawan dalam periode.
pub fn hitung_absen(
    k: &Karyawan,
    hari: &[HariAbsen],
    grup: &GrupJadwal,
    aturan: &Aturan,
    periode: &Periode,
) -> HasilAbsen {
    let mut h = HasilAbsen::default();
    let hadir: BTreeSet<NaiveDate> = hari.iter().map(|x| x.tanggal).collect();

    // Hari kerja yang tidak hadir → Absen
    for d in periode.tanggal() {
        if periode.hari_kerja(grup, d) && !hadir.contains(&d) {
            h.hari_absen += 1;
            h.baris.push(BarisHari {
                tanggal: Some(d),
                absen: true,
                ..Default::default()
            });
        }
    }

    for x in hari
        .iter()
        .filter(|x| x.tanggal >= periode.dari && x.tanggal <= periode.sampai)
    {
        let mut b = BarisHari {
            tanggal: Some(x.tanggal),
            tap_pertama: Some(x.tap_pertama),
            tap_terakhir: Some(x.tap_terakhir),
            ..Default::default()
        };
        if selisih(x.tap_terakhir, x.tap_pertama).abs() <= aturan.cek_ulang_menit * 60 {
            b.cek_ulang = true;
        }

        let kerja = periode.hari_kerja(grup, x.tanggal);
        let mode = if kerja {
            HadirHariLibur::HariKerja
        } else {
            grup.hadir_hari_libur
        };
        b.hari_libur = !kerja;

        match mode {
            HadirHariLibur::Abaikan => {
                b.keterangan = "Hari libur (diabaikan)".into();
            }
            HadirHariLibur::Lembur => {
                h.hari_hadir_libur += 1;
                let durasi =
                    selisih(x.tap_terakhir, x.tap_pertama) - grup.istirahat_libur_menit * 60;
                if durasi >= aturan.lembur_min_menit * 60 {
                    h.detik_lembur_libur += durasi;
                    b.jam_lembur = Some(jam_lembur(durasi, aturan));
                    b.keterangan = "Lembur hari libur".into();
                } else {
                    b.keterangan = "Hadir hari libur (< batas lembur)".into();
                }
            }
            HadirHariLibur::HariKerja => {
                h.hari_masuk += 1;
                if !kerja {
                    b.keterangan = "Hari libur (dihitung hari kerja)".into();
                }
                let (masuk, pulang) = if x.tanggal.weekday() == Weekday::Sat {
                    (k.jam_masuk_sabtu, k.jam_pulang_sabtu)
                } else {
                    (k.jam_masuk, k.jam_pulang)
                };
                let pa = pulang.map(|p| selisih(x.tap_terakhir, p)).unwrap_or(0);
                let telat = masuk.map(|m| selisih(x.tap_pertama, m)).unwrap_or(0);

                if pa < 0 || telat > 0 {
                    h.hari_telat += 1;
                }
                if pa < 0 {
                    h.detik_telat += -pa;
                    b.menit_pulang_awal = Some(-pa / 60);
                } else if pa >= aturan.lembur_min_menit * 60 {
                    h.detik_lembur_kerja += pa;
                    b.jam_lembur = Some(jam_lembur(pa, aturan));
                }
                if telat > 0 {
                    h.detik_telat += telat;
                    b.menit_telat = Some(telat / 60);
                }
            }
        }
        h.baris.push(b);
    }
    h.baris.sort_by_key(|b| b.tanggal);
    h
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Gaji {
    pub gaji_pokok: i64,
    pub gaji_harian: i64,
    pub uang_makan: i64,
    pub premi_hadir: i64,
    pub tunjangan: i64,
    pub lembur: i64,
    pub angsuran: i64,
}

impl Gaji {
    pub fn total(&self) -> i64 {
        self.gaji_pokok
            + self.gaji_harian
            + self.uang_makan
            + self.premi_hadir
            + self.tunjangan
            + self.lembur
            - self.angsuran
    }
}

/// Input per grup yang diisi saat proses (sama seperti program lama).
#[derive(Debug, Clone, Copy)]
pub struct InputGrup {
    /// Jumlah hari kerja dalam periode (HK).
    pub hari_kerja: u32,
    /// Jumlah hari masuk yang disyaratkan untuk premi hadir (PH).
    pub premi_hadir: u32,
}

pub fn hitung_gaji(
    k: &Karyawan,
    a: &HasilAbsen,
    grup: &GrupJadwal,
    aturan: &Aturan,
    input: InputGrup,
) -> Gaji {
    let t = &k.tarif;
    let hm = a.hari_masuk as f64;
    let ht = a.hari_telat as f64;

    let gaji_pokok = t
        .gaji_pokok
        .map(|gp| {
            let tidak_masuk = input.hari_kerja as f64 - hm;
            let pembagi = if grup.pembagi_gaji_pokok > 0.0 {
                grup.pembagi_gaji_pokok
            } else {
                25.0
            };
            gp - tidak_masuk * gp / pembagi
        })
        .unwrap_or(0.0);

    let gaji_harian = t.gaji_harian.unwrap_or(0.0) * hm;
    let uang_makan = t.uang_makan.unwrap_or(0.0) * (hm - ht).max(0.0);

    let premi_hadir = t
        .premi_hadir
        .map(|p| {
            let hari_telat = a.hari_telat as usize;
            if input.premi_hadir == a.hari_masuk
                && a.menit_telat() < aturan.premi_toleransi_menit
                && hari_telat < aturan.premi_persen.len()
            {
                p * aturan.premi_persen[hari_telat] / 100.0
            } else {
                0.0
            }
        })
        .unwrap_or(0.0);

    let lembur = t
        .lembur
        .map(|tarif| {
            tarif * jam_lembur(a.detik_lembur_kerja, aturan)
                + tarif * jam_lembur(a.detik_lembur_libur, aturan) * grup.pengali_lembur_libur
        })
        .unwrap_or(0.0);

    Gaji {
        gaji_pokok: gaji_pokok as i64,
        gaji_harian: gaji_harian as i64,
        uang_makan: uang_makan as i64,
        premi_hadir: premi_hadir as i64,
        tunjangan: t.tunjangan.unwrap_or(0.0) as i64,
        lembur: lembur as i64,
        angsuran: t.angsuran.unwrap_or(0.0) as i64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Nilai, Tarif};

    fn t(h: u32, m: u32, s: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, s).unwrap()
    }
    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }
    fn karyawan() -> Karyawan {
        Karyawan {
            nama: "Test".into(),
            bagian: Nilai::Teks("POLES".into()),
            awal_kerja: Nilai::Kosong,
            jam_masuk: Some(t(7, 0, 59)),
            jam_pulang: Some(t(17, 0, 0)),
            jam_masuk_sabtu: Some(t(0, 0, 0)),
            jam_pulang_sabtu: Some(t(0, 0, 0)),
            tarif: Tarif {
                gaji_pokok: Some(735_000.0),
                gaji_harian: Some(108_000.0),
                uang_makan: Some(18_000.0),
                premi_hadir: Some(350_000.0),
                tunjangan: Some(12_500.0),
                lembur: Some(18_000.0),
                angsuran: Some(100_000.0),
            },
        }
    }
    fn hadir(day: u32, a: NaiveTime, b: NaiveTime) -> HariAbsen {
        HariAbsen {
            tanggal: d(day),
            tap_pertama: a,
            tap_terakhir: b,
        }
    }

    #[test]
    fn sabtu_off_sabtu_jadi_lembur() {
        // 7 Des 2026 = Senin, 12 Des = Sabtu, 13 Des = Minggu
        let periode = Periode {
            dari: d(7),
            sampai: d(13),
            libur: Default::default(),
        };
        let grup = GrupJadwal::sabtu_off();
        let aturan = Aturan::default();
        assert_eq!(periode.jumlah_hari_kerja(&grup), 5);
        assert_eq!(periode.jumlah_hari_kerja(&GrupJadwal::sabtu_on()), 6);

        let hari = vec![
            hadir(7, t(6, 50, 0), t(17, 5, 0)),
            hadir(8, t(7, 10, 0), t(17, 0, 0)),   // telat 9 menit
            hadir(9, t(6, 55, 0), t(18, 0, 0)),   // lembur 1 jam
            hadir(10, t(6, 55, 0), t(16, 30, 0)), // pulang awal 30 menit
            // 11 Des tidak masuk
            hadir(12, t(8, 0, 0), t(12, 15, 0)), // Sabtu: lembur 4,25 jam → 4 jam
        ];
        let k = karyawan();
        let a = hitung_absen(&k, &hari, &grup, &aturan, &periode);
        assert_eq!(a.hari_masuk, 4);
        assert_eq!(a.hari_absen, 1);
        assert_eq!(a.hari_telat, 2);
        assert_eq!(a.menit_telat(), 9 + 30);
        assert_eq!(a.detik_lembur_kerja, 3600);
        assert_eq!(jam_lembur(a.detik_lembur_libur, &aturan), 4.0);

        let input = InputGrup {
            hari_kerja: 5,
            premi_hadir: 5,
        };
        let g = hitung_gaji(&k, &a, &grup, &aturan, input);
        assert_eq!(g.gaji_pokok, 735_000 - 735_000 / 21);
        let g_sabtu_on = hitung_gaji(&k, &a, &GrupJadwal::sabtu_on(), &aturan, input);
        assert_eq!(g_sabtu_on.gaji_pokok, 735_000 - 735_000 / 25);
        assert_eq!(g.gaji_harian, 108_000 * 4);
        assert_eq!(g.uang_makan, 18_000 * 2);
        assert_eq!(g.premi_hadir, 0); // tidak masuk 1 hari
        assert_eq!(g.lembur, 18_000 * 5);
        assert_eq!(g.tunjangan, 12_500);
        assert_eq!(g.angsuran, 100_000);
    }

    #[test]
    fn premi_hadir_persen() {
        let periode = Periode {
            dari: d(7),
            sampai: d(11),
            libur: Default::default(),
        };
        let grup = GrupJadwal::sabtu_off();
        let aturan = Aturan::default();
        let mut hari: Vec<_> = (7..=11)
            .map(|x| hadir(x, t(7, 0, 0), t(17, 0, 0)))
            .collect();
        hari[0].tap_pertama = t(7, 5, 0);
        let k = karyawan();
        let a = hitung_absen(&k, &hari, &grup, &aturan, &periode);
        let g = hitung_gaji(
            &k,
            &a,
            &grup,
            &aturan,
            InputGrup {
                hari_kerja: 5,
                premi_hadir: 5,
            },
        );
        assert_eq!(a.hari_telat, 1);
        assert_eq!(g.premi_hadir, 262_500);
        assert_eq!(g.gaji_pokok, 735_000);
    }

    #[test]
    fn tanggal_merah_bukan_absen() {
        let mut libur = BTreeSet::new();
        libur.insert(d(8));
        let periode = Periode {
            dari: d(7),
            sampai: d(11),
            libur,
        };
        let grup = GrupJadwal::sabtu_off();
        assert_eq!(periode.jumlah_hari_kerja(&grup), 4);
        let a = hitung_absen(&karyawan(), &[], &grup, &Aturan::default(), &periode);
        assert_eq!(a.hari_absen, 4);
    }
}
