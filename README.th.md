<div align="center">

<img src="src-tauri/icons/icon.png" alt="Klip Icon" width="88" height="88" />

# Klip

**โปรแกรมจัดการประวัติคลิปบอร์ด Native Rust ที่เร็ว เบา และเน้นความเป็นส่วนตัวสำหรับ Windows 10 & 11**

ไม่ใช้ WebView2 · ไฟล์เดียว ~7 MB · ค้นหาไทย-อังกฤษระดับมิลลิวินาที

[![CI](https://github.com/Chanakun22/klip/actions/workflows/ci.yml/badge.svg)](https://github.com/Chanakun22/klip/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Chanakun22/klip?label=Download&color=0A84FF)](https://github.com/Chanakun22/klip/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?logo=windows&logoColor=white)](https://github.com/Chanakun22/klip/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

[**English**](README.md) · [**ภาษาไทย**](README.th.md) · [**Changelog**](CHANGELOG.md)

<br />

<img src="docs/assets/social-preview.png" alt="ตัวอย่างหน้าตา Klip" width="820" />

</div>

---

## จุดเด่นหลัก

- **เปิดทันทีด้วย `Win+V` โดยไม่แย่งโฟกัส:** ใช้หน้าต่าง Win32 Overlay (`WS_EX_NOACTIVATE`) สไตล์ Windows 11 ขอบมน — เปิดปุ๊บวางได้ปั๊บโดยไม่หลุดจากช่องที่กำลังพิมพ์
- **100% Native Rust (ไร้ WebView2):** พัฒนาด้วย `iced 0.13` + `tiny-skia` + `cosmic-text` กิน RAM และ CPU ต่ำมาก เหมาะทั้งเครื่องแรงและเครื่องสเปคต่ำ
- **แยกประเภทคลิปบอร์ดอัตโนมัติ:** รองรับ **ข้อความ**, **โค้ด**, **ลิงก์**, **โค้ดสี** (แสดงจุดสีจริง), **รูปภาพ / ภาพแคปหน้าจอ**, และ **ไฟล์ (`CF_HDROP`)** พร้อมภาพย่อ
- **ค้นหาภาษาไทยและอังกฤษแบบ Instant Fuzzy Search:** ใช้ SQLite FTS5 Trigram + `HotCache` + `nucleo-matcher` ค้นหาทันทีขณะพิมพ์
- **Quick Look & เครื่องมือแปลงข้อความ:** กด `Space` ดูเนื้อหาเต็ม, จัดรูปแบบ JSON, ลบพารามิเตอร์ติดตาม (`?utm_*`), หรือวางแบบข้อความล้วน (`Shift+Enter`)
- **ความเป็นส่วนตัวสูง:** เคารพสถานะคลิปบอร์ดลับของ Windows และยกเว้นแอปจัดการรหัสผ่าน (`1Password`, `Bitwarden`, `KeePass`, `KeePassXC`, `Dashlane`, `LastPass`) อัตโนมัติ เก็บข้อมูลในเครื่อง 100% ไม่ส่งออกเน็ต
- **ปรับแต่งหน้าตาได้ครบ:** รองรับธีม **สว่าง / มืดตามระบบ Windows**, ปรับ **ขนาดตัวอักษร (เล็ก / ปกติ / ใหญ่)** และสลับ **ภาษาไทย / อังกฤษ** (ค่าเริ่มต้นจับตามภาษาหน้าจอ Windows อัตโนมัติ)

---

## การติดตั้งและเริ่มใช้งาน

1. ดาวน์โหลด **`klip-vX.Y.Z-windows-x64.zip`** (ชุดพกพาที่มี `klip.exe` ด้านใน) หรือไฟล์เดี่ยว **`klip-vX.Y.Z-windows-x64.exe`** จากหน้า [**GitHub Releases**](https://github.com/Chanakun22/klip/releases/latest)
2. ดับเบิลคลิกไฟล์เพื่อใช้งานได้ทันที ไม่ต้องติดตั้งและไม่ต้องใช้สิทธิ์ Administrator
3. กด **`Win+V`** (หรือ **`Alt+V`**) จากโปรแกรมใดก็ได้เพื่อเปิด Klip

> **ตรวจสอบความถูกต้องของไฟล์:** ทุก Release มีไฟล์ `SHA256SUMS.txt` และ GitHub Build Provenance Attestations แนบไว้ให้ตรวจสอบได้ (`gh attestation verify klip-vX.Y.Z-windows-x64.exe --owner Chanakun22`)

---

## คีย์ลัดที่ใช้งานบ่อย

| การกระทำ | วิธีใช้งาน |
| :--- | :--- |
| เปิด / ปิด Klip | `Win+V` หรือ `Alt+V` (หรือคลิกไอคอนใน System Tray) |
| วางรายการทันที | คลิกที่รายการ หรือกด `Enter` |
| วางแบบข้อความล้วน (Plain Text) | `Shift+คลิก` หรือ `Shift+Enter` |
| ดูตัวอย่างเต็ม (Quick Look) | กด `Space` |
| เมนูเพิ่มเติม (คัดลอก / JSON / ล้าง UTM) | คลิกขวาที่รายการ |
| ปักหมุด / ถอดหมุด | กดไอคอนหมุด หรือ `Ctrl+P` |
| ลบรายการ (เลิกทำได้ใน 5 วินาที) | กด `Delete` แล้วกด `Ctrl+Z` หากต้องการคืนค่า |
| ค้นหาทันที | `Ctrl+F` หรือพิมพ์ได้ทันที |
| เปิดหน้าตั้งค่า | กดไอคอนเฟือง, `Ctrl+,` หรือคลิกขวาที่ System Tray → ตั้งค่า |
| ปิดหน้าต่าง | กด `Esc` หรือคลิกด้านนอก |

---

## การ Build สำหรับนักพัฒนา

**ข้อกำหนด:** Windows 10/11 (x64) และ [Rust stable toolchain](https://rustup.rs/) (MSVC)

```powershell
# Build release binary และเปิด Klip ทันที
.\run-klip.ps1

# หรือ build ด้วย Cargo โดยตรง
cargo build --release --manifest-path src-tauri/Cargo.toml
```

### การรัน Tests และ Lints

```powershell
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## สัญญาอนุญาต

เผยแพร่ภายใต้ [MIT License](LICENSE)
