# Program Gaji KKG

Program penghitungan gaji karyawan (Rust + egui), pengganti `Gaji.py`.
Aturan hari kerja dan perhitungan bisa diatur dari menu **Pengaturan**, jadi
kalau kebijakan berubah lagi tidak perlu ubah kode.

## Perubahan Desember 2026

Mulai gaji Des '26, karyawan produksi masuk **Senin–Jumat**, dan **Sabtu dihitung lembur**.
Karena itu ada 4 file karyawan:

| Profil          | Jenis                     | Grup jadwal |
|-----------------|---------------------------|-------------|
| SABTU OFF-CASH  | Cash (ada gaji, password) | Sabtu Off   |
| SABTU OFF-TF    | Transfer (tanpa gaji)     | Sabtu Off   |
| SABTU ON-CASH   | Cash (ada gaji, password) | Sabtu On    |
| SABTU ON-TF     | Transfer (tanpa gaji)     | Sabtu On    |

Setiap profil menghasilkan satu file output, jadi hasilnya **4 file Excel**:
`<PROFIL> - Perhitungan Gaji <dari> to <sampai>.xlsx`.
Kalau ada nama di absensi yang tidak ada di file mana pun, dibuat juga file `TIDAK TERDAFTAR - …`.

### Gaji harian & uang makan
Program memakai tarif **apa adanya dari file Excel**. Perubahan tarif (mis. GH 90.000 + 90.000/5 = 108.000)
dan pembulatan uang makan dilakukan langsung di file karyawan.

## Cara pakai

Menu ada di kiri; tombol utama tiap halaman ada di bar bawah.

1. **Hitung Gaji**
   - **Langkah 1:** pilih file absensi CSV. Periode dan HK/PH langsung terisi.
   - **Langkah 2:** cek periode, tambahkan tanggal merah (mis. `25/12/2026`). HK/PH dihitung otomatis
     (label *otomatis*); kalau diubah manual muncul label *manual* dan tombol ↺ untuk mengembalikan.
   - **Langkah 3:** isi password file gaji (tidak disimpan), pilih file karyawan. Tiap file langsung
     diperiksa: jumlah karyawan, berapa yang ada di absensi, password salah, dll.
   - Klik **Proses hitung gaji** di bar bawah. Kalau belum bisa, bar bawah menyebutkan apa yang kurang.
     Hasil muncul di jendela ringkasan (tombol *Buka* per file, *Buka folder*, *Lanjut cetak slip*).
   - Tip: file bisa **diseret ke jendela**. CSV dianggap absensi; Excel dikenali dari nama file
     (mis. `SABTU OFF-CASH.xlsx` masuk ke SABTU OFF-CASH).
2. **Cetak Slip**: file CASH dari proses terakhir otomatis masuk daftar. Isi Ijin/Sakit/Alpha di Excel dulu
   jika perlu, lalu klik **Buat slip**. Program memakai template bawaan
   `Setting/Print - Master.xlsx`.
3. **Pengaturan**: grup jadwal (hari kerja, perlakuan hadir di hari libur, lembur libur, pembagi gaji pokok),
   daftar file/profil, dan aturan umum. Bar bawah menandai perubahan yang belum disimpan
   (*Simpan* / *Batalkan*). Disimpan di `program-gaji.toml` di samping `.exe`.

## Logika perhitungan (sama dengan Gaji.py)

Per karyawan per tanggal diambil **tap pertama** dan **tap terakhir**.

- Hari kerja (sesuai grup): jam masuk/pulang dari file (hari Sabtu memakai kolom "Sabtu").
  - Telat = tap pertama > jam masuk; Pulang awal = tap terakhir < jam pulang → +1 hari telat (HT), menit dijumlah.
  - Lembur = pulang ≥ 30 menit setelah jam pulang; total detik dibulatkan ke bawah per 30 menit.
  - Hari kerja tanpa tap → Absen.
- Hari bukan hari kerja (mis. Sabtu untuk Sabtu Off): sesuai pengaturan grup.
  - *Dihitung lembur*: (tap terakhir − tap pertama − istirahat) jadi jam lembur libur (min. 30 menit), tidak menambah HM.
  - *Dihitung hari kerja*: seperti program lama (Sabtu On: hari Minggu).
  - *Diabaikan*.
- **Gaji Pokok** = GP − (HK − HM) × GP / pembagi (default 21 untuk Sabtu Off, 25 untuk Sabtu On)
- **Gaji Harian** = tarif × HM
- **Uang Makan** = tarif × (HM − HT)
- **Premi Hadir** = premi × 100% / 75% / 50% (0/1/2 hari telat), hanya jika HM = PH dan total telat < 90 menit
- **Lembur** = tarif/jam × (jam lembur + jam lembur libur × pengali)
- **Total** = GP + GH + UM + Premi + Tunjangan + Lembur − Angsuran (rumus Excel)
- Nilai `-` di file berarti tidak berlaku (0).

Bedanya dengan Gaji.py: pengelompokan tap per hari di Gaji.py ada bug (perbandingan tanggal selalu beda,
jadi setiap tap dianggap satu hari). Di sini dibuat sesuai maksudnya, yaitu tap pertama dan terakhir per hari.

## Build

```
cargo build --release      # hasil: target/release/program-gaji.exe
cargo test                 # unit test
```
Untuk distribusi, salin `program-gaji.exe` dan folder `Setting/` ke folder yang sama.

### File di RemoteApp

Aktifkan pengalihan drive pada koneksi RemoteApp. Pilih file absensi, file
karyawan, dan folder hasil dari drive komputer pengguna, misalnya `\\tsclient\C`.
Hasil gaji masuk ke folder absensi secara bawaan. Hasil cetak slip masuk ke folder
file perhitungan yang dipilih. Pilihan file dan folder diingat per pengguna
Windows di `file-kerja\<nama pengguna>.toml` dalam folder program, jadi folder
program harus bisa ditulis pengguna. Template slip tetap memakai file bawaan di
folder program pada server.

### Saat program dibuka

File absensi tidak dipilih otomatis karena absensi berganti tiap periode, tetapi
dialog **Pilih file absensi** langsung terbuka di folder absensi terakhir. File
karyawan dan folder hasil tetap terpilih dan dibaca ulang dari disk. Jika file atau
folder itu sudah dipindah atau dihapus, pilihannya dihapus dan program meminta Anda
memilih ulang. Ini berlaku di komputer biasa dan di RemoteApp.

## Pembaruan di Windows

Program mengecek rilis GitHub saat dibuka. Jika ada versi baru, buka **Pengaturan →
Pembaruan program**, lalu klik **Perbarui & mulai ulang**. Folder program harus
bisa ditulis oleh akun yang menjalankan aplikasi. Tutup Program Gaji di sesi lain
jika beberapa pengguna memakai instalasi yang sama. Di RemoteApp, biarkan jendela
**Memperbarui Program Gaji** terbuka sampai jendela versi baru muncul.

Untuk menerbitkan versi baru, samakan versi `Cargo.toml` dengan tag rilis (mis. `v0.1.1`).
Buat `Program-Gaji-KKG-v0.1.1-windows-x64.zip` dengan `program-gaji.exe` di akar ZIP
dan `Setting/Print - Master.xlsx`, lalu unggah ZIP ke rilis GitHub. Saat memperbarui,
program mengganti executable dan template bawaan. Jika masih memakai v0.1.1 atau
lebih lama, salin juga template dari ZIP saat memasang versi ini. Pembaru di v0.1.1
hanya mengganti executable.

Uji end-to-end dengan file asli (tidak disimpan di git):
```
GAJI_SAMPLE_DIR=C:\path\ProgramGaji GAJI_OUT_DIR=C:\temp\out GAJI_PASSWORD=*** cargo test e2e -- --ignored --nocapture
```
