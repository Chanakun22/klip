# Klip — High-Speed Windows Clipboard Manager

[![CI](https://github.com/Chanakun22/klip/actions/workflows/ci.yml/badge.svg)](https://github.com/Chanakun22/klip/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Chanakun22/klip?label=Download)](https://github.com/Chanakun22/klip/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

โปรแกรมจัดการประวัติคลิปบอร์ดสำหรับ Windows 10/11 ที่ออกแบบให้เบา เร็ว ประหยัด RAM/CPU และใช้งานง่ายทั้งเมาส์และคีย์บอร์ด

## จุดเด่นหลัก

- **เปิดใช้งานทันทีด้วย `Win+V` (หรือ `Alt+V`)**: แทนที่หน้าต่างประวัติคลิปบอร์ดของ Windows โดยไม่แย่งโฟกัสจากโปรแกรมที่กำลังพิมพ์อยู่
- **รองรับข้อมูลครบทุกประเภท**: ข้อความ, โค้ด, ลิงก์, โค้ดสี (แสดงจุดสี), รูปภาพ/ภาพแคปหน้าจอ และไฟล์ (CF_HDROP)
- **ค้นหาภาษาไทยและอังกฤษแบบ Instant Fuzzy Search**: ใช้ SQLite FTS5 Trigram + `nucleo-matcher` ค้นหาในระดับมิลลิวินาที
- **ความเป็นส่วนตัวสูง**: ข้ามรหัสผ่านและแอปจัดการรหัสผ่าน (1Password, Bitwarden, KeePass, Dashlane, LastPass) ให้อัตโนมัติ และตั้งค่าแอปยกเว้นเพิ่มได้
- **ปักหมุดและตั้งระยะเวลาเก็บประวัติ**: ปักหมุดรายการที่ใช้บ่อยไม่ให้ถูกลบ และเลือกอายุประวัติอัตโนมัติ (24 ชม. / 7 วัน / 30 วัน / ไม่หมดอายุ)
- **ประหยัดทรัพยากรสำหรับเครื่องสเปคต่ำ**: ปิด GPU process ที่ไม่จำเป็น, ลดระดับการใช้ RAM ของ WebView2 เมื่อซ่อนหน้าต่าง, ไม่ปลุก UI เมื่อคัดลอกขณะซ่อน และถอด Global Mouse Hook เมื่อไม่แสดงหน้าต่าง

## การติดตั้งสำหรับผู้ใช้ทั่วไป

1. ดาวน์โหลดไฟล์ติดตั้ง **`Klip_1.0.0_x64-setup.exe`** จากหน้า [GitHub Releases](https://github.com/Chanakun22/klip/releases/latest)
2. ดับเบิลคลิกติดตั้งได้ทันทีโดย **ไม่ต้องใช้สิทธิ์ Administrator** (Per-user install) และรองรับการติดตั้ง Microsoft Edge WebView2 อัตโนมัติหากเครื่องยังไม่มี
3. หลังติดตั้งเสร็จ เปิด Klip จาก Start Menu — หน้าต่างจะปรากฏขึ้นครั้งแรก และเปิดใช้งานอัตโนมัติทุกครั้งที่เข้า Windows (ปรับปิดได้ใน **ตั้งค่า**)

## คีย์ลัดและการใช้งานพื้นฐาน

| การกระทำ | วิธีใช้งาน |
| :--- | :--- |
| เปิด / ปิด Klip | `Win+V` หรือ `Alt+V` (หรือคลิกไอคอนใน System Tray) |
| วางรายการทันที | คลิกที่รายการ หรือกด `Enter` |
| วางแบบข้อความล้วน (Plain Text) | `Shift+คลิก` หรือ `Shift+Enter` |
| ดูตัวอย่างเต็ม / แปลง JSON / ล้าง UTM | คลิกขวาที่รายการ หรือกด `Space` |
| ปักหมุด / ถอดหมุด | กดไอคอนหมุด หรือ `Ctrl+P` |
| ลบรายการ | กดไอคอนถังขยะ หรือ `Delete` |
| เปิดหน้าตั้งค่า | กดไอคอนเฟือง, `Ctrl+,` หรือคลิกขวาที่ไอคอน System Tray → ตั้งค่า |
| ปิดหน้าต่าง | `Esc` หรือคลิกพื้นที่ด้านนอก |

## การ Build ตัวติดตั้งสำหรับนักพัฒนา

ข้อกำหนด: Node.js 20+, Rust (stable MSVC toolchain), Windows 10/11

```powershell
npm install
npm run build:installer
```

ไฟล์ติดตั้ง NSIS (`Klip_1.0.0_x64-setup.exe`) จะถูกสร้างไว้ที่:
`src-tauri/target/release/bundle/nsis/` (หรือ `$env:CARGO_TARGET_DIR\release\bundle\nsis\` หากตั้งค่า `CARGO_TARGET_DIR`)

## การทดสอบ

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```
