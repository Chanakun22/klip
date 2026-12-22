<div align="center">

<img src="src-tauri/icons/icon.png" alt="Klip Icon" width="88" height="88" />

# Klip

**โปรแกรมจัดการประวัติคลิปบอร์ด Native Rust ที่เร็ว นิ่ง และเน้นความเป็นส่วนตัวสำหรับ Windows 10 & 11**

ไม่ใช้ WebView2 · ไฟล์เดียว ~7.7 MB · ค้นหาไทย-อังกฤษระดับมิลลิวินาที · 0-FPS idle

[![CI](https://github.com/Chanakun22/klip/actions/workflows/ci.yml/badge.svg)](https://github.com/Chanakun22/klip/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Chanakun22/klip?label=Download&color=0A84FF)](https://github.com/Chanakun22/klip/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?logo=windows&logoColor=white)](https://github.com/Chanakun22/klip/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

[**English**](README.md) · [**ภาษาไทย**](README.th.md) · [**Changelog**](CHANGELOG.md)

<br />

<img src="https://raw.githubusercontent.com/Chanakun22/klip/main/docs/assets/social-preview.png?v=2.3.1" alt="ตัวอย่างหน้าตา Klip" width="820" />

</div>

---

## จุดเด่นหลัก

- **เปิดทันทีด้วย `Win+V` โดยไม่แย่งโฟกัส:** หน้าต่าง Win32 Overlay (`WS_EX_NOACTIVATE`) ขอบมนสไตล์ Windows 11 — เลือกตำแหน่งได้ทั้ง **Fixed**, **ชิดเคอร์เซอร์เมาส์ (Cursor)** และ **ลากอิสระ (Free)** โดยไม่หลุดจากแอปที่กำลังพิมพ์
- **ดีไซน์ Quiet Utility (v2.3):** แถบค้นหาด้านบนพร้อมเมนูรวม (`⋯`), แถบกรองกะทัดรัด (`ประวัติ` / `ปักหมุด` + ตัวเลือกประเภท), แถวสูง `52px` แสดงได้ 7–8 รายการทันที, ชิปสถานะ (`เปิดค้าง` / `พักบันทึก`) โผล่เฉพาะตอนเปิดใช้ และหน้าตั้งค่าแบบ **4 แท็บ** (`ทั่วไป`, `การแสดงผล`, `ความเป็นส่วนตัว`, `ข้อมูล`)
- **Microinteraction คมชัดและไม่ดัน Layout:** แถบล่างความสูงคงที่ `30px` สลับสถานะ `เลิกทำ (5s→1s)`, `Toast`, `Paste Session` และคำใบ้ปุ่ม **`Shift` / `Ctrl`** แบบสดโดย **รายการไม่กระตุก (0px layout shift)** พร้อมแฟลชขอบสีเขียว `650ms` ตรงแถวที่เพิ่งกระทำ (`คัดลอก`, `ปักหมุด`, `วาง`) แบบ **0-FPS idle**
- **วางต่อเนื่องหลายรายการได้ลื่น:** เปิดค้างหลังวางเป็นค่าเริ่มต้น (`keep_open_after_paste`) พร้อมป้าย **`วางแล้ว` / `ถัดไป`** ที่รีเซ็ตอัตโนมัติเมื่อคัดลอกใหม่จากภายนอกหรือซ่อนหน้าต่างเกิน 60 วินาที
- **แยกประเภทคลิปบอร์ดอัตโนมัติ:** รองรับ **ข้อความ**, **โค้ด**, **ลิงก์**, **โค้ดสี** (`#HEX` / `rgb()`), **รูปภาพ / ภาพแคปหน้าจอ**, และ **ไฟล์ (`CF_HDROP`)** พร้อมภาพย่อขอบมน
- **ค้นหาไทย-อังกฤษระดับมิลลิวินาที:** SQLite FTS5 trigram + `HotCache` ในหน่วยความจำ + `nucleo-matcher` พร้อมฝังฟอนต์ **IBM Plex Sans Thai** ในตัว และไฮไลต์คำค้นตรงตาม grapheme ภาษาไทย
- **Quick Look & ตัวแปลงข้อความ:** ชี้เมาส์ที่รายการแล้วกด `Space` เพื่อดูเนื้อหาเต็ม, จัดรูปแบบ JSON, ล้างพารามิเตอร์ติดตาม (`?utm_*`) หรือวางแบบข้อความล้วน (`Shift+Enter`)
- **ความเป็นส่วนตัว & อัปเดตตัวเองในแอป:** เก็บข้อมูลในเครื่อง 100% ไม่มี telemetry ยกเว้นแอปจัดการรหัสผ่าน (`1Password`, `Bitwarden`, `KeePass`, `KeePassXC`, `Dashlane`, `LastPass`) อัตโนมัติ และตรวจอัปเดตจาก GitHub Releases ผ่าน WinHTTP พร้อมตรวจ `SHA256SUMS.txt` ด้วย Windows CNG ก่อนสลับไฟล์แบบ atomic

---

## การติดตั้งและเริ่มใช้งาน

1. ดาวน์โหลด **`klip-vX.Y.Z-windows-x64.zip`** (ชุดพกพาที่มี `klip.exe`) หรือไฟล์เดี่ยว **`klip-vX.Y.Z-windows-x64.exe`** จาก [**GitHub Releases**](https://github.com/Chanakun22/klip/releases/latest)
2. ดับเบิลคลิกเพื่อใช้งานได้ทันที ไม่ต้องติดตั้งและไม่ต้องใช้สิทธิ์ Administrator
3. กด **`Win+V`** (หรือ **`Alt+V`**) จากโปรแกรมใดก็ได้เพื่อเปิด Klip

> **ตรวจสอบความถูกต้องของไฟล์:** ทุก Release มี `SHA256SUMS.txt` และ GitHub Build Provenance Attestations:
> ```powershell
> gh attestation verify klip-vX.Y.Z-windows-x64.exe --owner Chanakun22
> ```

> **โหมดพกพา / แยกโปรไฟล์:** กำหนดตัวแปรสภาพแวดล้อม `KLIP_DATA_DIR` เพื่อแยกฐานข้อมูลและการตั้งค่าโดยไม่แตะ Startup Registry ของ Windows

---

## คีย์ลัดและวิธีใช้งาน

| การกระทำ | วิธีใช้งาน |
| :--- | :--- |
| เปิด / ปิด Klip | `Win+V` หรือ `Alt+V` (หรือคลิกไอคอน System Tray) |
| วางรายการทันที | คลิกที่รายการ หรือกด `Enter` |
| วางด่วนลำดับที่ 1–9 | `Ctrl+1` … `Ctrl+9` (กด `Ctrl` ค้างเพื่อไฮไลต์เลขและดูคำใบ้) |
| วางแบบข้อความล้วน (Plain Text) | `Shift+คลิก`, `Shift+Enter` หรือ `Ctrl+Shift+1`…`9` (กด `Shift` ค้างเพื่อดูคำใบ้สด) |
| ดูตัวอย่างเต็ม (Quick Look) | ชี้เมาส์ที่รายการแล้วกด `Space` (หรือเปิดจากเมนูคลิกขวา) |
| เมนูเพิ่มเติม (คัดลอก / JSON / ล้าง UTM) | คลิกขวาที่รายการ หรือกดปุ่ม `⋯` บนแถว |
| ปักหมุด / ถอดหมุด | กดไอคอนหมุดบนแถว หรือ `Ctrl+P` |
| ลบรายการ (นับถอยหลัง 5 วินาที) | กด `Delete` แล้วกด `Ctrl+Z` เพื่อเลิกทำ |
| ค้นหาทันที | `Ctrl+F` หรือพิมพ์ได้ทันที |
| เปิดหน้าตั้งค่า (4 แท็บ) | เมนู `⋯` → ตั้งค่า, `Ctrl+,` หรือ Tray → ตั้งค่า |
| ปิดหน้าต่าง / ปิดชั้นบนสุด | `Esc` หรือคลิกด้านนอก |

---

## สถาปัตยกรรมโดยย่อ

- **UI & Rendering:** `iced 0.13` (`tiny-skia` software renderer, `cosmic-text`, zero shadows กันบั๊ก partial-damage, ผ่านเกณฑ์ contrast WCAG AA & 1.4.11 ทั้ง Light/Dark)
- **Win32 Layer:** Native `windows` 0.58 — overlay แบบ `WS_EX_NOACTIVATE`, hook คีย์บอร์ด Stage-1/Stage-2, ซิงก์ Startup Registry อัตโนมัติ, ตัวอัปเดต WinHTTP + CNG
- **Storage & Search:** SQLite (`rusqlite` + FTS5), เก็บไฟล์ภาพแบบ content-addressed (`blake3`), จัดอันดับด้วย `nucleo-matcher`
- **ภาษา:** ภาษาไทยและอังกฤษครบทุกหน้าจอ (จับตามภาษาหน้าจอ Windows อัตโนมัติ)

---

## การ Build สำหรับนักพัฒนา

**ข้อกำหนด:** Windows 10/11 (x64) และ [Rust stable toolchain](https://rustup.rs/) (MSVC)

```powershell
# Build release binary และเปิด Klip ทันที
.\run-klip.ps1

# หรือ build ด้วย Cargo โดยตรง (LTO + strip, ~7.7 MB)
cargo build --release --manifest-path src-tauri/Cargo.toml
```

### ตรวจสอบก่อน Commit (ตรงกับ CI)

```powershell
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test interaction_and_contract
cargo test --manifest-path src-tauri/Cargo.toml --test font_and_i18n
```

---

## ความปลอดภัยและความเป็นส่วนตัว

Klip เก็บข้อมูลทั้งหมดไว้ในเครื่องและไม่มีการส่ง telemetry ใดๆ การเชื่อมต่อเครือข่ายถูกใช้เฉพาะเมื่อตรวจอัปเดตจาก GitHub Releases (`Chanakun22/klip`) เท่านั้น ดูรายละเอียดเพิ่มเติมได้ที่ [SECURITY.md](SECURITY.md)

## สัญญาอนุญาต

เผยแพร่ภายใต้ [MIT License](LICENSE)
