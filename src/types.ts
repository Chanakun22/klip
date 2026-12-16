export type ClipKind = "text" | "code" | "link" | "color" | "image" | "file";

export interface ClipItem {
  id: number;
  contentHash: string;
  kind: ClipKind;
  textContent: string | null;
  htmlContent: string | null;
  previewText: string;
  blobPath: string | null;
  thumbPath: string | null;
  imageWidth: number | null;
  imageHeight: number | null;
  byteSize: number;
  sourceApp: string | null;
  sourceTitle: string | null;
  pinned: boolean;
  collection: string | null;
  createdAt: number;
  updatedAt: number;
  useCount: number;
  matchIndices: number[];
  score: number;
}

export interface SearchQuery {
  query: string;
  kind: ClipKind | null;
  pinnedOnly: boolean;
  collection: string | null;
  limit: number;
}

export interface SearchResponse {
  items: ClipItem[];
  totalCount: number;
  searchMs: number;
}

export type WindowPositionMode = "fixed" | "free";
export type FixedAnchor =
  | "bottom_right"
  | "top_right"
  | "bottom_left"
  | "top_left"
  | "center";

export interface AppSettings {
  interceptWinV: boolean;
  fallbackHotkey: string;
  maxHistoryItems: number;
  paused: boolean;
  excludedApps: string[];
  theme: "system" | "light" | "dark";
  pasteAsPlainDefault: boolean;
  windowPositionMode: WindowPositionMode;
  fixedAnchor: FixedAnchor;
  savedWindowPos: [number, number] | null;
  showInTaskbar: boolean;
  launchAtStartup: boolean;
  retentionHours: number;
}

export interface PerfMetrics {
  lastHotkeyToVisibleMs: number;
  lastSearchMs: number;
  totalItems: number;
  pinnedItems: number;
  blobBytes: number;
  winVHookActive: boolean;
  fallbackHotkeyActive: boolean;
  capturePaused: boolean;
}

export interface ProcessMemoryEntry {
  pid: number;
  name: string;
  role: string;
  privateWsBytes: number;
  commitBytes: number;
  workingSetBytes: number;
}

export interface ProcessTreeMemory {
  totalPrivateWsBytes: number;
  totalCommitBytes: number;
  totalWorkingSetBytes: number;
  processCount: number;
  processes: ProcessMemoryEntry[];
}

export interface PasteResult {
  pasted: boolean;
  uipiBlocked: boolean;
  message: string | null;
}
