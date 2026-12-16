import React, { useEffect, useRef, useState } from "react";
import { RefreshCw, X } from "lucide-react";
import { api } from "../api";
import type { AppSettings, PerfMetrics, ProcessTreeMemory } from "../types";
import { formatBytes } from "../utils";

interface ToggleSwitchProps {
  checked: boolean;
  label: string;
  onChange: (checked: boolean) => void;
}

const ToggleSwitch: React.FC<ToggleSwitchProps> = ({ checked, label, onChange }) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={label}
    className={`toggle-switch ${checked ? "checked" : ""}`}
    onClick={() => onChange(!checked)}
  >
    <span className="toggle-thumb" />
  </button>
);

interface SettingsModalProps {
  settings: AppSettings;
  metrics: PerfMetrics | null;
  onSave: (next: AppSettings) => void;
  onResetWindowPosition: () => void;
  onClearUnpinned: () => void;
  onClose: () => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  metrics,
  onSave,
  onResetWindowPosition,
  onClearUnpinned,
  onClose,
}) => {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [excludedText, setExcludedText] = useState(settings.excludedApps.join(", "));
  const [procMem, setProcMem] = useState<ProcessTreeMemory | null>(null);
  const [loadingMem, setLoadingMem] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const closeBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    closeBtnRef.current?.focus();
  }, []);

  useEffect(() => {
    if (!confirmClear) return;
    const t = window.setTimeout(() => setConfirmClear(false), 4000);
    return () => window.clearTimeout(t);
  }, [confirmClear]);

  // Keep live window position & pause state synced if updated externally while modal is open
  useEffect(() => {
    setDraft((prev) => ({
      ...prev,
      savedWindowPos: settings.savedWindowPos,
      paused: settings.paused,
    }));
  }, [settings.savedWindowPos, settings.paused]);

  const refreshMemory = async () => {
    setLoadingMem(true);
    try {
      const res = await api.getProcessMemory();
      setProcMem(res);
    } catch (err) {
      console.error("Failed to fetch process memory:", err);
    } finally {
      setLoadingMem(false);
    }
  };

  useEffect(() => {
    void refreshMemory();
  }, []);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const excludedApps = excludedText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    onSave({ ...draft, excludedApps });
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <form
        className="modal-card"
        role="dialog"
        aria-modal="true"
        aria-label="ตั้งค่า Klip"
        onClick={(e) => e.stopPropagation()}
        onSubmit={handleSubmit}
      >
        <div className="modal-header">
          <span>ตั้งค่า Klip</span>
          <button
            ref={closeBtnRef}
            type="button"
            className="icon-btn"
            onClick={onClose}
            aria-label="ปิด"
          >
            <X size={15} />
          </button>
        </div>

        <div className="modal-body">
          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">เปิดอัตโนมัติเมื่อเข้า Windows</span>
              <span className="setting-hint">
                เริ่มทำงานแบบเงียบในถาดระบบ (System Tray) พร้อมใช้ทันทีหลังเปิดเครื่อง
              </span>
            </div>
            <ToggleSwitch
              checked={draft.launchAtStartup}
              label="เปิดอัตโนมัติเมื่อเข้า Windows"
              onChange={(checked) => setDraft({ ...draft, launchAtStartup: checked })}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">แทนที่คีย์ลัด Win+V ของ Windows</span>
              <span className="setting-hint">
                ใช้ Klip แทนหน้าต่างประวัติคลิปบอร์ดของ Windows (มี Alt+V เป็นคีย์สำรอง)
              </span>
            </div>
            <ToggleSwitch
              checked={draft.interceptWinV}
              label="แทนที่คีย์ลัด Win+V ของ Windows"
              onChange={(checked) => setDraft({ ...draft, interceptWinV: checked })}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">วางแบบข้อความล้วนเป็นค่าเริ่มต้น</span>
              <span className="setting-hint">ตัดฟอร์แมตและสีพื้นหลังออกอัตโนมัติเมื่อกดวาง</span>
            </div>
            <ToggleSwitch
              checked={draft.pasteAsPlainDefault}
              label="วางแบบข้อความล้วนเป็นค่าเริ่มต้น"
              onChange={(checked) => setDraft({ ...draft, pasteAsPlainDefault: checked })}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">แสดงไอคอนบน Taskbar & Task Manager</span>
              <span className="setting-hint">
                ย้าย Klip ขึ้นหมวด Apps ใน Task Manager เพื่อดูยอดรวม RAM ได้สะดวก
              </span>
            </div>
            <ToggleSwitch
              checked={draft.showInTaskbar}
              label="แสดงไอคอนบน Taskbar และ Task Manager"
              onChange={(checked) => setDraft({ ...draft, showInTaskbar: checked })}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">ธีมหน้าตา</span>
              <span className="setting-hint">ปรับตามระบบ Windows หรือกำหนดเอง</span>
            </div>
            <select
              className="select-input"
              value={draft.theme}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  theme: e.target.value as AppSettings["theme"],
                })
              }
            >
              <option value="system">ตามระบบ Windows</option>
              <option value="light">สว่าง (Daylight)</option>
              <option value="dark">มืด (Carbon)</option>
            </select>
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">ตำแหน่งหน้าต่าง</span>
              <span className="setting-hint">
                {draft.windowPositionMode === "free"
                  ? "ลากย้ายหน้าต่างได้อย่างอิสระ และจำตำแหน่งล่าสุดไว้"
                  : "ล็อกหน้าต่างไว้กับมุมจอของเมาส์โดยไม่ให้เผลอลาก"}
              </span>
            </div>
            <select
              className="select-input"
              value={draft.windowPositionMode}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  windowPositionMode: e.target.value as AppSettings["windowPositionMode"],
                })
              }
            >
              <option value="fixed">ล็อกตำแหน่ง (Fixed)</option>
              <option value="free">เคลื่อนย้ายอิสระ (Free)</option>
            </select>
          </div>

          {draft.windowPositionMode === "fixed" ? (
            <div className="setting-row">
              <div className="setting-label">
                <span className="setting-title">มุมที่ล็อกหน้าต่าง</span>
                <span className="setting-hint">ตำแหน่งที่ Klip จะเปิดขึ้นบนจอที่เคอร์เซอร์อยู่</span>
              </div>
              <select
                className="select-input"
                value={draft.fixedAnchor}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    fixedAnchor: e.target.value as AppSettings["fixedAnchor"],
                  })
                }
              >
                <option value="bottom_right">มุมขวาล่าง</option>
                <option value="top_right">มุมขวาบน</option>
                <option value="bottom_left">มุมซ้ายล่าง</option>
                <option value="top_left">มุมซ้ายบน</option>
                <option value="center">กลางจอ</option>
              </select>
            </div>
          ) : (
            <div className="setting-row">
              <div className="setting-label">
                <span className="setting-title">รีเซ็ตตำแหน่งหน้าต่าง</span>
                <span className="setting-hint">
                  ดึงหน้าต่างกลับมาตำแหน่งมาตรฐานหากลากไปไกลหรือถอดจอนอก
                </span>
              </div>
              <button
                type="button"
                className="action-btn"
                onClick={() => {
                  setDraft({ ...draft, savedWindowPos: null });
                  onResetWindowPosition();
                }}
              >
                รีเซ็ตตำแหน่ง
              </button>
            </div>
          )}

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">ระยะเวลาเก็บประวัติอัตโนมัติ</span>
              <span className="setting-hint">
                ลบรายการที่ไม่ได้ปักหมุดออกอัตโนมัติเมื่อครบกำหนด (รายการปักหมุดจะไม่ถูกลบ)
              </span>
            </div>
            <select
              className="select-input"
              aria-label="ระยะเวลาเก็บประวัติอัตโนมัติ"
              value={draft.retentionHours}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  retentionHours: Number(e.target.value),
                })
              }
            >
              <option value={24}>24 ชั่วโมง</option>
              <option value={168}>7 วัน</option>
              <option value={720}>30 วัน</option>
              <option value={0}>ไม่หมดอายุ</option>
            </select>
          </div>

          <div className="setting-row">
            <div className="setting-label">
              <span className="setting-title">จำนวนประวัติสูงสุด (ไม่รวมรายการปักหมุด)</span>
              <span className="setting-hint">ระบบจะลบรายการเก่าสุดและล้างไฟล์รูปอัตโนมัติ</span>
            </div>
            <input
              type="number"
              className="text-input"
              aria-label="จำนวนประวัติสูงสุด"
              style={{ width: 96 }}
              min={100}
              max={50000}
              value={draft.maxHistoryItems}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  maxHistoryItems: Math.max(100, Number(e.target.value) || 5000),
                })
              }
            />
          </div>

          <div className="setting-label">
            <span className="setting-title">แอปที่ยกเว้นการบันทึก (คั่นด้วยจุลภาค)</span>
            <span className="setting-hint">
              ข้ามรหัสผ่านและข้อมูลลับจากแอปจัดการรหัสผ่านให้อัตโนมัติอยู่แล้ว
            </span>
            <input
              type="text"
              className="text-input"
              aria-label="แอปที่ยกเว้นการบันทึก"
              value={excludedText}
              onChange={(e) => setExcludedText(e.target.value)}
            />
          </div>

          {metrics && (
            <div className="setting-row setting-divider">
              <div className="setting-label">
                <span className="setting-title">สถิติการทำงานจริง</span>
                <span className="setting-hint">
                  ทั้งหมด {metrics.totalItems} รายการ (ปักหมุด {metrics.pinnedItems}) · พื้นที่รูป{" "}
                  {formatBytes(metrics.blobBytes)} · เปิดหน้าต่าง{" "}
                  {metrics.lastHotkeyToVisibleMs.toFixed(1)}ms
                </span>
              </div>
              <button
                type="button"
                className={`action-btn ${confirmClear ? "danger" : ""}`}
                onClick={() => {
                  if (!confirmClear) {
                    setConfirmClear(true);
                    return;
                  }
                  setConfirmClear(false);
                  onClearUnpinned();
                }}
              >
                {confirmClear ? "ยืนยันล้างทั้งหมด?" : "ล้างรายการไม่ปักหมุด"}
              </button>
            </div>
          )}

          <div className="setting-section-block">
            <div className="setting-row">
              <div className="setting-label">
                <span className="setting-title">การใช้ทรัพยากร (Process Tree)</span>
                <span className="setting-hint">
                  {procMem
                    ? `RAM (TaskMgr): ${(procMem.totalPrivateWsBytes / 1048576).toFixed(1)} MB · Commit: ${(procMem.totalCommitBytes / 1048576).toFixed(1)} MB · ${procMem.processCount} procs`
                    : "กำลังอ่านข้อมูลโปรเซส..."}
                </span>
              </div>
              <button
                type="button"
                className="action-btn"
                onClick={() => void refreshMemory()}
                disabled={loadingMem}
                title="รีเฟรชยอดการใช้ RAM"
                style={{ display: "inline-flex", alignItems: "center", gap: 4 }}
              >
                <RefreshCw size={12} />
                รีเฟรช
              </button>
            </div>

            {procMem && procMem.processes.length > 0 && (
              <div className="proc-mem-table">
                <span style={{ fontWeight: 600 }}>Process (PID)</span>
                <span style={{ fontWeight: 600, textAlign: "right" }}>RAM</span>
                <span style={{ fontWeight: 600, textAlign: "right" }}>Commit</span>
                {procMem.processes.map((p) => (
                  <React.Fragment key={p.pid}>
                    <span
                      style={{
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                      title={`${p.name} (${p.role}, PID ${p.pid})`}
                    >
                      {p.role === "host" ? "Klip Host" : `${p.name} (${p.role})`} #{p.pid}
                    </span>
                    <span style={{ textAlign: "right" }}>
                      {(p.privateWsBytes / 1048576).toFixed(1)} MB
                    </span>
                    <span style={{ textAlign: "right" }}>
                      {(p.commitBytes / 1048576).toFixed(1)} MB
                    </span>
                  </React.Fragment>
                ))}
              </div>
            )}
          </div>
        </div>

        <div className="modal-footer">
          <button type="button" className="action-btn" onClick={onClose}>
            ยกเลิก
          </button>
          <button type="submit" className="action-btn primary">
            บันทึกการตั้งค่า
          </button>
        </div>
      </form>
    </div>
  );
};
