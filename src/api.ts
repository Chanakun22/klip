import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  ClipItem,
  PasteResult,
  PerfMetrics,
  ProcessTreeMemory,
  SearchQuery,
  SearchResponse,
} from "./types";

export const api = {
  searchClips: (query: SearchQuery) =>
    invoke<SearchResponse>("search_clips", { query }),

  getClip: (id: number) => invoke<ClipItem | null>("get_clip", { id }),

  pasteClip: (id: number, plainOnly: boolean) =>
    invoke<PasteResult>("paste_clip", { id, plainOnly }),

  transformAndPaste: (id: number, transform: string) =>
    invoke<PasteResult>("transform_and_paste", { id, transform }),

  copyClipOnly: (id: number, plainOnly: boolean) =>
    invoke<void>("copy_clip_only", { id, plainOnly }),

  togglePin: (id: number) => invoke<ClipItem>("toggle_pin", { id }),

  updateCollection: (id: number, collection: string | null) =>
    invoke<ClipItem>("update_collection", { id, collection }),

  deleteClip: (id: number) => invoke<void>("delete_clip", { id }),

  clearUnpinned: () => invoke<number>("clear_unpinned"),

  getSettings: () => invoke<AppSettings>("get_settings"),

  updateSettings: (settings: AppSettings) =>
    invoke<AppSettings>("update_settings", { settings }),

  resetWindowPosition: () => invoke<AppSettings>("reset_window_position"),

  getMetrics: () => invoke<PerfMetrics>("get_metrics"),

  getProcessMemory: () => invoke<ProcessTreeMemory>("get_process_memory"),

  hideWindow: () => invoke<void>("hide_window"),

  activateWindow: () => invoke<void>("activate_window"),

  getBlobDataUrl: (path: string) =>
    invoke<string>("get_blob_data_url", { path }),

  blobUrl: (path: string) => convertFileSrc(path, "klip-blob"),
};
