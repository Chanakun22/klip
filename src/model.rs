use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Code,
    Link,
    Color,
    Image,
    File,
}

impl ClipKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClipKind::Text => "text",
            ClipKind::Code => "code",
            ClipKind::Link => "link",
            ClipKind::Color => "color",
            ClipKind::Image => "image",
            ClipKind::File => "file",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value {
            "code" => ClipKind::Code,
            "link" => ClipKind::Link,
            "color" => ClipKind::Color,
            "image" => ClipKind::Image,
            "file" => ClipKind::File,
            _ => ClipKind::Text,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    pub id: i64,
    pub content_hash: String,
    pub kind: ClipKind,
    pub text_content: Option<String>,
    pub html_content: Option<String>,
    pub preview_text: String,
    pub blob_path: Option<String>,
    pub thumb_path: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub byte_size: usize,
    pub source_app: Option<String>,
    pub source_title: Option<String>,
    pub pinned: bool,
    pub collection: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub use_count: i64,
    #[serde(default)]
    pub paste_count: i64,
    #[serde(default)]
    pub last_pasted_at: Option<i64>,
    pub match_indices: Vec<u32>,
    pub score: u32,
}

#[derive(Debug, Clone)]
pub struct NewClip {
    pub content_hash: String,
    pub kind: ClipKind,
    pub text_content: Option<String>,
    pub html_content: Option<String>,
    pub preview_text: String,
    pub blob_path: Option<String>,
    pub thumb_path: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub byte_size: usize,
    pub source_app: Option<String>,
    pub source_title: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    pub query: String,
    pub kind: Option<ClipKind>,
    pub pinned_only: bool,
    pub collection: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<ClipItem>,
    pub total_count: usize,
    pub search_ms: f64,
}

fn default_window_position_mode() -> String {
    "fixed".to_string()
}

fn default_fixed_anchor() -> String {
    "bottom_right".to_string()
}

fn default_launch_at_startup() -> bool {
    true
}

fn default_keep_open_after_paste() -> bool {
    true
}

fn default_retention_hours() -> u32 {
    24
}

fn default_font_size() -> String {
    "medium".to_string()
}

fn default_language() -> String {
    "system".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub intercept_win_v: bool,
    pub fallback_hotkey: String,
    pub max_history_items: usize,
    pub paused: bool,
    pub excluded_apps: Vec<String>,
    pub theme: String,
    pub paste_as_plain_default: bool,
    #[serde(default = "default_keep_open_after_paste")]
    pub keep_open_after_paste: bool,
    #[serde(default = "default_window_position_mode")]
    pub window_position_mode: String,
    #[serde(default = "default_fixed_anchor")]
    pub fixed_anchor: String,
    #[serde(default)]
    pub saved_window_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub show_in_taskbar: bool,
    #[serde(default = "default_launch_at_startup")]
    pub launch_at_startup: bool,
    #[serde(default = "default_retention_hours")]
    pub retention_hours: u32,
    #[serde(default = "default_font_size")]
    pub font_size: String,
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            intercept_win_v: true,
            fallback_hotkey: "Alt+V".to_string(),
            max_history_items: 5000,
            paused: false,
            excluded_apps: vec![
                "1Password.exe".to_string(),
                "Bitwarden.exe".to_string(),
                "KeePass.exe".to_string(),
                "KeePassXC.exe".to_string(),
                "Dashlane.exe".to_string(),
                "LastPass.exe".to_string(),
            ],
            theme: "system".to_string(),
            paste_as_plain_default: false,
            keep_open_after_paste: default_keep_open_after_paste(),
            window_position_mode: default_window_position_mode(),
            fixed_anchor: default_fixed_anchor(),
            saved_window_pos: None,
            show_in_taskbar: false,
            launch_at_startup: true,
            retention_hours: default_retention_hours(),
            font_size: default_font_size(),
            language: default_language(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfMetrics {
    pub last_hotkey_to_visible_ms: f64,
    pub last_search_ms: f64,
    pub total_items: usize,
    pub pinned_items: usize,
    pub blob_bytes: u64,
    pub win_v_hook_active: bool,
    pub fallback_hotkey_active: bool,
    pub capture_paused: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMemoryEntry {
    pub pid: u32,
    pub name: String,
    pub role: String,
    pub private_ws_bytes: u64,
    pub commit_bytes: u64,
    pub working_set_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessTreeMemory {
    pub total_private_ws_bytes: u64,
    pub total_commit_bytes: u64,
    pub total_working_set_bytes: u64,
    pub process_count: usize,
    pub processes: Vec<ProcessMemoryEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteResult {
    pub pasted: bool,
    pub uipi_blocked: bool,
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::AppSettings;

    #[test]
    fn default_keep_open_after_paste_is_true() {
        assert!(AppSettings::default().keep_open_after_paste);
    }

    #[test]
    fn legacy_settings_json_defaults_keep_open_after_paste_to_true() {
        let json = r#"{
            "interceptWinV": true,
            "fallbackHotkey": "Alt+V",
            "maxHistoryItems": 5000,
            "paused": false,
            "excludedApps": [],
            "theme": "system",
            "pasteAsPlainDefault": false
        }"#;
        let parsed: AppSettings = serde_json::from_str(json).expect("legacy json should parse");
        assert!(parsed.keep_open_after_paste);
    }

    #[test]
    fn explicit_keep_open_after_paste_false_is_preserved() {
        let json = r#"{
            "interceptWinV": true,
            "fallbackHotkey": "Alt+V",
            "maxHistoryItems": 5000,
            "paused": false,
            "excludedApps": [],
            "theme": "system",
            "pasteAsPlainDefault": false,
            "keepOpenAfterPaste": false
        }"#;
        let parsed: AppSettings = serde_json::from_str(json).expect("explicit json should parse");
        assert!(!parsed.keep_open_after_paste);
    }
}
