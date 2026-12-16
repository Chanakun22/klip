import React, { useEffect, useRef, useState } from "react";
import {
  Braces,
  ClipboardCopy,
  CornerDownLeft,
  Link2,
  Pin,
  PinOff,
  Trash2,
  Type,
  X,
} from "lucide-react";
import { api } from "../api";
import type { ClipItem } from "../types";
import { cleanAppName, formatBytes, formatRelativeTime, looksLikeJson } from "../utils";

interface PreviewPaneProps {
  item: ClipItem;
  onPaste: (id: number, plainOnly: boolean) => void;
  onTransformPaste: (id: number, transform: string) => void;
  onCopyOnly: (id: number, plainOnly: boolean) => void;
  onTogglePin: (id: number) => void;
  onDelete: (id: number) => void;
  onClose: () => void;
}

export const PreviewPane: React.FC<PreviewPaneProps> = ({
  item,
  onPaste,
  onTransformPaste,
  onCopyOnly,
  onTogglePin,
  onDelete,
  onClose,
}) => {
  const [fullItem, setFullItem] = useState<ClipItem>(item);
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [imageLoading, setImageLoading] = useState(false);
  const [imageError, setImageError] = useState<string | null>(null);
  const pasteBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    pasteBtnRef.current?.focus();
  }, [item.id]);

  useEffect(() => {
    setFullItem(item);
    if (item.kind === "image" || item.textContent !== null) {
      return;
    }
    let active = true;
    api
      .getClip(item.id)
      .then((fetched) => {
        if (active && fetched) {
          setFullItem(fetched);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [item]);

  const isImageFilePreview = fullItem.kind === "file" && Boolean(fullItem.thumbPath);
  const previewImageSource =
    fullItem.kind === "image"
      ? fullItem.blobPath
      : isImageFilePreview
        ? (fullItem.textContent?.split("\n")[0]?.trim() || fullItem.thumbPath)
        : null;

  useEffect(() => {
    setImageError(null);
    if (!previewImageSource) {
      setImageUrl(null);
      setImageLoading(false);
      return;
    }
    setImageLoading(false);
    setImageUrl(api.blobUrl(previewImageSource));
  }, [item.id, previewImageSource]);

  const isJson = looksLikeJson(fullItem.textContent);
  const isLink = fullItem.kind === "link";
  const isTextLike = fullItem.kind !== "image";

  return (
    <div className="quicklook-backdrop" onClick={onClose}>
      <section
        className="quicklook-sheet"
        role="dialog"
        aria-modal="true"
        aria-label="ตัวอย่างเนื้อหา"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="preview-header">
          <div className="preview-meta-group">
            <span className="preview-app">{cleanAppName(item.sourceApp)}</span>
            <span>·</span>
            <span>{formatRelativeTime(item.updatedAt)}</span>
            <span>·</span>
            <span>{formatBytes(item.byteSize)}</span>
            {item.imageWidth && item.imageHeight && (
              <span>
                · {item.imageWidth}×{item.imageHeight}
              </span>
            )}
          </div>
          <div className="klip-header-actions">
            <button
              type="button"
              className={`icon-btn pin-toggle-btn ${item.pinned ? "pinned" : ""}`}
              onClick={() => onTogglePin(item.id)}
              title={item.pinned ? "คลิกเพื่อถอดหมุด (Ctrl+P)" : "ปักหมุดรายการนี้ (Ctrl+P)"}
              aria-label={item.pinned ? "ถอดหมุด" : "ปักหมุดรายการนี้"}
              aria-pressed={item.pinned}
            >
              <span className="pin-icon-stack" aria-hidden="true">
                <Pin
                  size={13}
                  className="pin-icon-main"
                  fill={item.pinned ? "currentColor" : "none"}
                />
                {item.pinned && <PinOff size={13} className="pin-icon-unpin" />}
              </span>
            </button>
            <button
              type="button"
              className="icon-btn danger"
              onClick={() => onDelete(item.id)}
              title="ลบรายการ"
              aria-label="ลบรายการนี้"
            >
              <Trash2 size={13} />
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={onClose}
              title="ปิด (Esc / Space)"
              aria-label="ปิดตัวอย่าง"
            >
              <X size={13} />
            </button>
          </div>
        </div>

        <div className="preview-scroll">
          {fullItem.kind === "color" && fullItem.textContent ? (
            <div className="preview-color-card">
              <div
                className="preview-color-swatch"
                style={{ backgroundColor: fullItem.textContent.trim() }}
              />
              <div className="preview-color-value">{fullItem.textContent.trim()}</div>
            </div>
          ) : fullItem.kind === "image" || isImageFilePreview ? (
            <div className="preview-image-frame">
              {imageLoading && <div className="state-desc">กำลังโหลดรูปภาพ...</div>}
              {imageError && <div className="state-desc">โหลดรูปไม่สำเร็จ: {imageError}</div>}
              {imageUrl && (
                <img
                  src={imageUrl}
                  alt={fullItem.previewText}
                  decoding="async"
                  onError={() => {
                    if (isImageFilePreview && item.thumbPath) {
                      const fallback = api.blobUrl(item.thumbPath);
                      if (imageUrl !== fallback) {
                        setImageUrl(fallback);
                        return;
                      }
                    }
                    setImageUrl(null);
                    setImageError("ไม่พบไฟล์รูปภาพ");
                  }}
                />
              )}
            </div>
          ) : fullItem.kind === "code" ? (
            <pre className="preview-code-body">{fullItem.textContent ?? fullItem.previewText}</pre>
          ) : (
            <div className="preview-text-body">{fullItem.textContent ?? fullItem.previewText}</div>
          )}
        </div>

        <div className="preview-actions">
          <button
            ref={pasteBtnRef}
            type="button"
            className="action-btn primary"
            onClick={() => onPaste(item.id, false)}
          >
            <CornerDownLeft size={13} />
            วางทันที
          </button>

          {isTextLike && (
            <button
              type="button"
              className="action-btn"
              onClick={() => onPaste(item.id, true)}
              title="วางแบบข้อความล้วน (Shift+Enter)"
            >
              <Type size={13} />
              Plain
            </button>
          )}

          <button
            type="button"
            className="action-btn"
            onClick={() => onCopyOnly(item.id, false)}
            title="คัดลอกลงคลิปบอร์ดโดยไม่วาง"
          >
            <ClipboardCopy size={13} />
            คัดลอก
          </button>

          {isJson && (
            <button
              type="button"
              className="action-btn"
              onClick={() => onTransformPaste(item.id, "format_json")}
            >
              <Braces size={13} />
              JSON
            </button>
          )}

          {isLink && (
            <button
              type="button"
              className="action-btn"
              onClick={() => onTransformPaste(item.id, "strip_tracking_url")}
            >
              <Link2 size={13} />
              ล้าง UTM
            </button>
          )}
        </div>
      </section>
    </div>
  );
};
