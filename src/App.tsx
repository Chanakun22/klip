import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Code2,
  Eye,
  FileText,
  FolderOpen,
  GripVertical,
  Image as ImageIcon,
  Link2,
  Pause,
  Pin,
  PinOff,
  Play,
  Search,
  Settings,
  Trash2,
  X,
} from "lucide-react";
import { api } from "./api";
import { ClipThumbnail } from "./components/ClipThumbnail";
import { HighlightText } from "./components/HighlightText";
import { PreviewPane } from "./components/PreviewPane";
import { SettingsModal } from "./components/SettingsModal";
import type { AppSettings, ClipItem, ClipKind, PerfMetrics } from "./types";
import { cleanAppName, formatRelativeTime } from "./utils";

type FilterOption =
  | { id: "all"; label: string }
  | { id: "pinned"; label: string }
  | { id: ClipKind; label: string };

const FILTERS: FilterOption[] = [
  { id: "all", label: "ทั้งหมด" },
  { id: "pinned", label: "ปักหมุด" },
  { id: "text", label: "ข้อความ" },
  { id: "code", label: "โค้ด" },
  { id: "link", label: "ลิงก์" },
  { id: "image", label: "รูปภาพ" },
  { id: "color", label: "สี" },
  { id: "file", label: "ไฟล์" },
];

function KindIcon({ item }: { item: ClipItem }) {
  if (item.kind === "color" && item.textContent) {
    return (
      <span
        className="clip-color-dot"
        style={{ backgroundColor: item.textContent.trim() }}
      />
    );
  }
  switch (item.kind) {
    case "code":
      return <Code2 size={14} />;
    case "link":
      return <Link2 size={14} />;
    case "image":
      return <ImageIcon size={14} />;
    case "file":
      return <FolderOpen size={14} />;
    default:
      return <FileText size={14} />;
  }
}

export const App: React.FC = () => {
  const [query, setQuery] = useState("");
  const [activeFilter, setActiveFilter] = useState<FilterOption["id"]>("all");
  const [items, setItems] = useState<ClipItem[]>([]);
  const [totalCount, setTotalCount] = useState(0);
  const [searchMs, setSearchMs] = useState(0);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [metrics, setMetrics] = useState<PerfMetrics | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [quickLookOpen, setQuickLookOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [pinPulse, setPinPulse] = useState<{
    id: number;
    action: "pin" | "unpin";
    seq: number;
  } | null>(null);

  const shellRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const listParentRef = useRef<HTMLDivElement>(null);
  const toastTimerRef = useRef<number | null>(null);
  const pinPulseTimerRef = useRef<number | null>(null);
  const pinPulseSeqRef = useRef(0);
  const ignoreHoverUntilRef = useRef(0);
  const searchSeqRef = useRef(0);
  const queryRef = useRef(query);
  const activeFilterRef = useRef(activeFilter);
  queryRef.current = query;
  activeFilterRef.current = activeFilter;

  const showToast = useCallback((message: string) => {
    setToast(message);
    if (toastTimerRef.current) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => setToast(null), 2000);
  }, []);

  // Apply theme (system / light / dark)
  useEffect(() => {
    const mode = settings?.theme ?? "system";
    const apply = () => {
      const dark =
        mode === "dark" ||
        (mode === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
      document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
    };
    apply();
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [settings?.theme]);

  const fetchList = useCallback(
    async (q: string, filter: FilterOption["id"], anchorClipId?: number | null) => {
      const seq = ++searchSeqRef.current;
      try {
        setError(null);
        const resp = await api.searchClips({
          query: q,
          kind: filter === "all" || filter === "pinned" ? null : filter,
          pinnedOnly: filter === "pinned",
          collection: null,
          limit: 300,
        });
        if (seq !== searchSeqRef.current) {
          return;
        }
        setItems(resp.items);
        setTotalCount(resp.totalCount);
        setSearchMs(resp.searchMs);
        setSelectedIndex((prev) => {
          if (resp.items.length === 0) return 0;
          if (anchorClipId != null) {
            const anchored = resp.items.findIndex((c) => c.id === anchorClipId);
            if (anchored >= 0) return anchored;
          }
          return Math.min(prev, resp.items.length - 1);
        });
      } catch (err) {
        if (seq === searchSeqRef.current) {
          setError(String(err));
        }
      } finally {
        if (seq === searchSeqRef.current) {
          setLoading(false);
        }
      }
    },
    []
  );

  const refreshMetrics = useCallback(async () => {
    try {
      const m = await api.getMetrics();
      setMetrics(m);
    } catch {
      // Non-fatal telemetry failure
    }
  }, []);

  useEffect(() => {
    api.getSettings().then(setSettings).catch(() => {});
    refreshMetrics();
  }, [refreshMetrics]);

  useEffect(() => {
    fetchList(query, activeFilter);
  }, [query, activeFilter, fetchList]);

  // Listen to real-time Rust backend events (registered once on mount; reads latest query/filter via refs)
  useEffect(() => {
    const unlistenClip = listen("clipboard-updated", () => {
      fetchList(queryRef.current, activeFilterRef.current);
      refreshMetrics();
    });
    const unlistenShown = listen("klip-shown", () => {
      queryRef.current = "";
      activeFilterRef.current = "all";
      setQuery("");
      setActiveFilter("all");
      setSelectedIndex(0);
      setQuickLookOpen(false);
      setSettingsOpen(false);
      fetchList("", "all");
      const el = shellRef.current;
      if (el) {
        el.classList.remove("klip-enter");
        requestAnimationFrame(() => {
          el.classList.add("klip-enter");
        });
      }
    });
    const unlistenSettings = listen<AppSettings>("klip-settings-changed", (ev) => {
      setSettings(ev.payload);
      refreshMetrics();
    });
    const unlistenOpenSettings = listen("klip-open-settings", () => {
      setQuickLookOpen(false);
      setSettingsOpen(true);
    });
    const unlistenWheel = listen<{ deltaX: number; deltaY: number }>("klip-wheel", (ev) => {
      const { deltaX, deltaY } = ev.payload;
      const target =
        document.querySelector<HTMLElement>(".modal-body") ??
        document.querySelector<HTMLElement>(".preview-scroll, .preview-body") ??
        listParentRef.current;
      if (target) {
        if (deltaY !== 0) target.scrollTop += deltaY;
        if (deltaX !== 0) target.scrollLeft += deltaX;
      }
    });

    return () => {
      unlistenClip.then((f) => f());
      unlistenShown.then((f) => f());
      unlistenSettings.then((f) => f());
      unlistenOpenSettings.then((f) => f());
      unlistenWheel.then((f) => f());
    };
  }, [fetchList, refreshMetrics]);

  const selectedItem = useMemo(
    () => (items.length > 0 ? items[selectedIndex] ?? items[0] : null),
    [items, selectedIndex]
  );

  const rowVirtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 56,
    overscan: 8,
  });

  useEffect(() => {
    if (items.length > 0 && selectedIndex >= 0 && selectedIndex < items.length) {
      rowVirtualizer.scrollToIndex(selectedIndex, { align: "auto" });
    }
  }, [selectedIndex, items.length, rowVirtualizer]);

  const handlePaste = useCallback(
    async (id: number, plainOnly: boolean) => {
      try {
        const usePlain = plainOnly || Boolean(settings?.pasteAsPlainDefault);
        const res = await api.pasteClip(id, usePlain);
        setQuickLookOpen(false);
        if (res.message) {
          showToast(res.message);
        }
      } catch (err) {
        showToast(`วางไม่สำเร็จ: ${String(err)}`);
      }
    },
    [settings?.pasteAsPlainDefault, showToast]
  );

  const handleTransformPaste = useCallback(
    async (id: number, transform: string) => {
      try {
        const res = await api.transformAndPaste(id, transform);
        setQuickLookOpen(false);
        if (res.message) {
          showToast(res.message);
        }
      } catch (err) {
        showToast(`แปลงข้อความไม่สำเร็จ: ${String(err)}`);
      }
    },
    [showToast]
  );

  const handleCopyOnly = useCallback(
    async (id: number, plainOnly: boolean) => {
      try {
        await api.copyClipOnly(id, plainOnly);
        showToast("คัดลอกลงคลิปบอร์ดแล้ว");
      } catch (err) {
        showToast(`คัดลอกไม่สำเร็จ: ${String(err)}`);
      }
    },
    [showToast]
  );

  const handleTogglePin = useCallback(
    async (id: number) => {
      const target = items.find((c) => c.id === id);
      const nextPinned = target ? !target.pinned : true;
      const action: "pin" | "unpin" = nextPinned ? "pin" : "unpin";

      // Optimistic UI update (0ms feedback before IPC round-trip)
      const seq = ++pinPulseSeqRef.current;
      setPinPulse({ id, action, seq });
      if (pinPulseTimerRef.current) {
        window.clearTimeout(pinPulseTimerRef.current);
      }
      pinPulseTimerRef.current = window.setTimeout(() => {
        setPinPulse((curr) => (curr?.seq === seq ? null : curr));
      }, 420);

      // Suppress mouseenter hijacking selection when rows shift under a stationary pointer
      ignoreHoverUntilRef.current = performance.now() + 240;

      const isUnpinInPinnedTab = activeFilter === "pinned" && !nextPinned;
      const nextItems = isUnpinInPinnedTab
        ? items.filter((c) => c.id !== id)
        : items.map((c) => (c.id === id ? { ...c, pinned: nextPinned } : c));
      if (!isUnpinInPinnedTab && query.trim().length === 0) {
        nextItems.sort((a, b) => {
          if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
          return b.updatedAt - a.updatedAt;
        });
      }

      setItems(nextItems);
      if (isUnpinInPinnedTab) {
        setSelectedIndex((curr) =>
          nextItems.length === 0 ? 0 : Math.min(curr, nextItems.length - 1)
        );
        setQuickLookOpen(false);
      } else {
        const newIdx = nextItems.findIndex((c) => c.id === id);
        if (newIdx >= 0) {
          setSelectedIndex(newIdx);
        }
      }
      showToast(nextPinned ? "ปักหมุดแล้ว" : "ถอดหมุดแล้ว");

      try {
        await api.togglePin(id);
        fetchList(query, activeFilter, isUnpinInPinnedTab ? null : id);
        refreshMetrics();
      } catch (err) {
        fetchList(query, activeFilter);
        showToast(`ปักหมุดไม่สำเร็จ: ${String(err)}`);
      }
    },
    [items, query, activeFilter, fetchList, refreshMetrics, showToast]
  );

  const handleDelete = useCallback(
    async (id: number) => {
      try {
        await api.deleteClip(id);
        setQuickLookOpen(false);
        fetchList(query, activeFilter);
        refreshMetrics();
        showToast("ลบรายการแล้ว");
      } catch (err) {
        showToast(`ลบไม่สำเร็จ: ${String(err)}`);
      }
    },
    [query, activeFilter, fetchList, refreshMetrics, showToast]
  );

  const handleTogglePause = useCallback(async () => {
    if (!settings) return;
    try {
      const updated = await api.updateSettings({
        ...settings,
        paused: !settings.paused,
      });
      setSettings(updated);
      refreshMetrics();
      showToast(updated.paused ? "พักการจับคลิปบอร์ดแล้ว" : "เปิดการจับคลิปบอร์ดแล้ว");
    } catch (err) {
      showToast(`บันทึกสถานะไม่สำเร็จ: ${String(err)}`);
    }
  }, [settings, refreshMetrics, showToast]);

  const handleSaveSettings = useCallback(
    async (next: AppSettings) => {
      try {
        const saved = await api.updateSettings(next);
        setSettings(saved);
        setSettingsOpen(false);
        fetchList(query, activeFilter);
        refreshMetrics();
        showToast("บันทึกการตั้งค่าแล้ว");
      } catch (err) {
        showToast(`บันทึกการตั้งค่าไม่สำเร็จ: ${String(err)}`);
      }
    },
    [query, activeFilter, fetchList, refreshMetrics, showToast]
  );

  const handleResetWindowPosition = useCallback(async () => {
    try {
      const updated = await api.resetWindowPosition();
      setSettings(updated);
      showToast("รีเซ็ตตำแหน่งหน้าต่างแล้ว");
    } catch (err) {
      showToast(`รีเซ็ตตำแหน่งไม่สำเร็จ: ${String(err)}`);
    }
  }, [showToast]);

  const handleClearUnpinned = useCallback(async () => {
    try {
      const count = await api.clearUnpinned();
      fetchList(query, activeFilter);
      refreshMetrics();
      showToast(`ล้างประวัติแล้ว ${count} รายการ`);
    } catch (err) {
      showToast(`ล้างประวัติไม่สำเร็จ: ${String(err)}`);
    }
  }, [query, activeFilter, fetchList, refreshMetrics, showToast]);

  // Global keyboard-first navigation inside Compact Popover
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (settingsOpen) {
        if (e.key === "Escape") {
          e.preventDefault();
          setSettingsOpen(false);
        }
        return;
      }

      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.min(prev + 1, Math.max(0, items.length - 1)));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.max(prev - 1, 0));
      } else if (e.key === "Home" && document.activeElement !== searchInputRef.current) {
        e.preventDefault();
        setSelectedIndex(0);
      } else if (e.key === "End" && document.activeElement !== searchInputRef.current) {
        e.preventDefault();
        setSelectedIndex(Math.max(0, items.length - 1));
      } else if (e.key === "Enter" && selectedItem) {
        e.preventDefault();
        handlePaste(selectedItem.id, e.shiftKey);
      } else if (
        e.key === " " &&
        selectedItem &&
        (e.ctrlKey || query.length === 0 || quickLookOpen)
      ) {
        e.preventDefault();
        setQuickLookOpen((open) => !open);
      } else if (e.key === "Escape") {
        e.preventDefault();
        if (quickLookOpen) {
          setQuickLookOpen(false);
        } else if (query.length > 0) {
          setQuery("");
        } else {
          api.hideWindow();
        }
      } else if (e.ctrlKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      } else if (e.ctrlKey && e.key.toLowerCase() === "p" && selectedItem) {
        e.preventDefault();
        handleTogglePin(selectedItem.id);
      } else if (
        e.key === "Delete" &&
        selectedItem &&
        (e.shiftKey || document.activeElement !== searchInputRef.current || query.length === 0)
      ) {
        e.preventDefault();
        handleDelete(selectedItem.id);
      } else if (e.ctrlKey && e.key >= "1" && e.key <= "9") {
        const idx = Number(e.key) - 1;
        if (items[idx]) {
          e.preventDefault();
          handlePaste(items[idx].id, e.shiftKey);
        }
      } else if (e.ctrlKey && e.key === ",") {
        e.preventDefault();
        setSettingsOpen(true);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    settingsOpen,
    quickLookOpen,
    items,
    selectedItem,
    query,
    handlePaste,
    handleTogglePin,
    handleDelete,
  ]);

  const isFreeWindow = settings?.windowPositionMode === "free";

  return (
    <div ref={shellRef} className="klip-shell klip-enter">
      {/* Spotlight Search Header */}
      <header
        className="klip-header"
        {...(isFreeWindow ? { "data-tauri-drag-region": true } : {})}
      >
        {isFreeWindow && (
          <div
            className="klip-drag-handle"
            title="ลากเพื่อย้ายหน้าต่าง"
            aria-label="ลากเพื่อย้ายหน้าต่าง"
            onMouseDown={(e) => {
              if (e.button === 0) {
                e.preventDefault();
                getCurrentWindow().startDragging().catch(() => {});
              }
            }}
          >
            <GripVertical size={14} />
          </div>
        )}
        <div className="klip-search-wrap">
          <Search size={14} className="klip-search-icon" />
          <input
            ref={searchInputRef}
            type="text"
            className="klip-search-input"
            placeholder="คลิกเพื่อค้นหาคลิปบอร์ด..."
            value={query}
            onMouseDown={() => {
              api.activateWindow().then(() => {
                searchInputRef.current?.focus();
              }).catch(() => {});
            }}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            aria-label="ค้นหาประวัติคลิปบอร์ด"
          />
          {query && (
            <button
              type="button"
              className="icon-btn compact"
              onClick={() => {
                setQuery("");
                searchInputRef.current?.focus();
              }}
              aria-label="ล้างคำค้นหา"
            >
              <X size={13} />
            </button>
          )}
        </div>

        <div className="klip-header-actions">
          <button
            type="button"
            className={`icon-btn ${quickLookOpen ? "active" : ""}`}
            onClick={() => selectedItem && setQuickLookOpen((v) => !v)}
            disabled={!selectedItem}
            title="ดูตัวอย่างเต็ม (Space)"
            aria-label="ดูตัวอย่างเต็ม"
          >
            <Eye size={14} />
          </button>
          <button
            type="button"
            className={`icon-btn ${settings?.paused ? "active" : ""}`}
            onClick={handleTogglePause}
            title={settings?.paused ? "กำลังพักการจับคลิปบอร์ด" : "พักการจับคลิปบอร์ดชั่วคราว"}
            aria-label="พักการจับคลิปบอร์ด"
          >
            {settings?.paused ? <Play size={14} /> : <Pause size={14} />}
          </button>
          <button
            type="button"
            className="icon-btn"
            onClick={() => {
              api.activateWindow().catch(() => {});
              setSettingsOpen(true);
            }}
            title="ตั้งค่า (Ctrl+,)"
            aria-label="ตั้งค่า"
          >
            <Settings size={14} />
          </button>
        </div>
      </header>

      {/* macOS Segmented Filter Pills */}
      <nav className="klip-filters" aria-label="ตัวกรองประเภท">
        <div className="filter-group" role="tablist" aria-label="ประเภทคลิปบอร์ด">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              type="button"
              role="tab"
              aria-selected={activeFilter === f.id}
              className={`filter-tab ${activeFilter === f.id ? "selected" : ""}`}
              onClick={() => {
                setActiveFilter(f.id);
                setSelectedIndex(0);
              }}
            >
              {f.label}
            </button>
          ))}
        </div>
      </nav>

      {settings?.paused && (
        <div className="paused-banner" role="status">
          <span>พักการบันทึกคลิปบอร์ดชั่วคราว</span>
          <button type="button" className="paused-resume-btn" onClick={handleTogglePause}>
            เปิดจับต่อ
          </button>
        </div>
      )}

      {/* Single-Column Compact Popover List */}
      <main className="klip-main">
        <div
          ref={listParentRef}
          className="klip-list-pane"
          role="listbox"
          aria-label="รายการคลิปบอร์ด"
          aria-activedescendant={selectedItem ? `clip-opt-${selectedItem.id}` : undefined}
        >
          {loading ? (
            <div className="state-panel">
              <div className="state-title">กำลังโหลดประวัติ...</div>
            </div>
          ) : error ? (
            <div className="state-panel">
              <div className="state-title">โหลดข้อมูลไม่สำเร็จ</div>
              <div className="state-desc">{error}</div>
              <button
                type="button"
                className="action-btn"
                onClick={() => fetchList(query, activeFilter)}
              >
                ลองใหม่
              </button>
            </div>
          ) : items.length === 0 ? (
            <div className="state-panel">
              {activeFilter === "pinned" && !query ? (
                <>
                  <div className="state-icon">
                    <Pin size={22} />
                  </div>
                  <div className="state-title">ยังไม่มีรายการที่ปักหมุด</div>
                  <div className="state-desc">
                    เลื่อนเมาส์ไปที่รายการคลิปบอร์ด แล้วกดไอคอนหมุดด้านขวาเพื่อปักหมุดเก็บไว้ใช้งานบ่อย
                  </div>
                </>
              ) : (
                <>
                  <div className="state-title">
                    {query ? "ไม่พบรายการที่ตรงกัน" : "ยังไม่มีประวัติคลิปบอร์ด"}
                  </div>
                  <div className="state-desc">
                    {query
                      ? "ลองเปลี่ยนคำค้นหาหรือสลับตัวกรอง"
                      : "กด Ctrl+C จากแอปใดก็ได้ รายการจะปรากฏที่นี่ทันที"}
                  </div>
                </>
              )}
            </div>
          ) : (
            <div
              style={{
                height: `${rowVirtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              {rowVirtualizer.getVirtualItems().map((vRow) => {
                const item = items[vRow.index];
                const isSelected = vRow.index === selectedIndex;
                return (
                  <div
                    key={item.id}
                    className="clip-row-slot"
                    style={{ transform: `translateY(${vRow.start}px)` }}
                  >
                    <div
                      id={`clip-opt-${item.id}`}
                      role="option"
                      tabIndex={-1}
                      aria-selected={isSelected}
                      className={`clip-row ${isSelected ? "selected" : ""}`}
                      onMouseEnter={() => {
                        if (performance.now() >= ignoreHoverUntilRef.current) {
                          setSelectedIndex(vRow.index);
                        }
                      }}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={(e) => {
                        setSelectedIndex(vRow.index);
                        handlePaste(item.id, e.shiftKey);
                      }}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        setSelectedIndex(vRow.index);
                        setQuickLookOpen(true);
                      }}
                    >
                      {item.kind === "image" || (item.kind === "file" && item.thumbPath) ? (
                        <ClipThumbnail
                          path={item.thumbPath ?? item.blobPath}
                          alt={item.previewText}
                        />
                      ) : (
                        <div className="clip-kind-badge">
                          <KindIcon item={item} />
                        </div>
                      )}
                      <div className="clip-row-body">
                        <div
                          className={`clip-row-title ${
                            item.kind === "code" || item.kind === "color" ? "mono" : ""
                          }`}
                        >
                          <HighlightText
                            text={item.previewText}
                            indices={item.matchIndices}
                          />
                        </div>
                        <div className="clip-row-meta">
                          {(item.kind === "image" || item.kind === "file") &&
                            item.imageWidth &&
                            item.imageHeight && (
                              <>
                                <span className="tabular-nums">
                                  {item.imageWidth}×{item.imageHeight}
                                </span>
                                <span>·</span>
                              </>
                            )}
                          <span className="truncate">{cleanAppName(item.sourceApp)}</span>
                          <span>·</span>
                          <span>{formatRelativeTime(item.updatedAt)}</span>
                        </div>
                      </div>
                      <div className="clip-row-right">
                        <button
                          type="button"
                          className="clip-row-action"
                          onMouseDown={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                          }}
                          onClick={(e) => {
                            e.stopPropagation();
                            setSelectedIndex(vRow.index);
                            setQuickLookOpen(true);
                          }}
                          title="ดูตัวอย่างเต็ม (คลิกขวา / Space)"
                          aria-label="ดูตัวอย่างเต็ม"
                        >
                          <Eye size={12} />
                        </button>
                        <button
                          type="button"
                          className={`clip-pin-btn ${item.pinned ? "pinned" : ""} ${
                            pinPulse?.id === item.id
                              ? pinPulse.action === "pin"
                                ? "anim-pin-in"
                                : "anim-pin-out"
                              : ""
                          }`}
                          onMouseDown={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                          }}
                          onClick={(e) => {
                            e.stopPropagation();
                            handleTogglePin(item.id);
                          }}
                          title={item.pinned ? "คลิกเพื่อถอดหมุด (Ctrl+P)" : "ปักหมุดรายการนี้ (Ctrl+P)"}
                          aria-label={item.pinned ? "ถอดหมุด" : "ปักหมุดรายการนี้"}
                          aria-pressed={item.pinned}
                        >
                          <span className="pin-icon-stack" aria-hidden="true">
                            <Pin
                              size={12}
                              className="pin-icon-main"
                              fill={item.pinned ? "currentColor" : "none"}
                            />
                            {item.pinned && (
                              <PinOff size={12} className="pin-icon-unpin" />
                            )}
                          </span>
                        </button>
                        <button
                          type="button"
                          className="clip-row-action danger"
                          onMouseDown={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                          }}
                          onClick={(e) => {
                            e.stopPropagation();
                            handleDelete(item.id);
                          }}
                          title="ลบรายการนี้ (Del)"
                          aria-label="ลบรายการนี้"
                        >
                          <Trash2 size={12} />
                        </button>
                        {vRow.index < 9 && (
                          <span className="quick-index">^{vRow.index + 1}</span>
                        )}
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Apple Quick Look Sheet Overlay */}
        {quickLookOpen && selectedItem && (
          <PreviewPane
            item={selectedItem}
            onPaste={handlePaste}
            onTransformPaste={handleTransformPaste}
            onCopyOnly={handleCopyOnly}
            onTogglePin={handleTogglePin}
            onDelete={handleDelete}
            onClose={() => setQuickLookOpen(false)}
          />
        )}
      </main>

      {/* Compact Footer */}
      <footer className="klip-footer">
        <div className="kbd-hints">
          <span className="kbd-pair">
            <kbd>คลิก</kbd> วาง
          </span>
          <span className="kbd-pair hide-narrow">
            <kbd>⇧คลิก</kbd> ล้วน
          </span>
          <span className="kbd-pair">
            <kbd>คลิกขวา</kbd> ดูเต็ม
          </span>
          <span className="kbd-pair">
            <kbd>Esc</kbd> ปิด
          </span>
        </div>

        <div className="status-pill" title={metrics?.winVHookActive ? "Win+V / Alt+V พร้อม" : "Alt+V พร้อม"}>
          <span className={`status-dot ${settings?.paused ? "paused" : ""}`} />
          <span className="tabular-nums">
            {settings?.paused ? "พัก" : `${items.length}/${totalCount} · ${searchMs.toFixed(0)}ms`}
          </span>
        </div>
      </footer>

      {toast && (
        <div className="klip-toast" role="status" aria-live="polite">
          {toast}
        </div>
      )}

      {settingsOpen && settings && (
        <SettingsModal
          settings={settings}
          metrics={metrics}
          onSave={handleSaveSettings}
          onResetWindowPosition={handleResetWindowPosition}
          onClearUnpinned={handleClearUnpinned}
          onClose={() => setSettingsOpen(false)}
        />
      )}
    </div>
  );
};
