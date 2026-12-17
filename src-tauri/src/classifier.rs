use crate::model::ClipKind;
use url::Url;

pub fn classify_text(text: &str) -> ClipKind {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ClipKind::Text;
    }

    if is_color_string(trimmed) {
        return ClipKind::Color;
    }

    if is_single_url(trimmed) {
        return ClipKind::Link;
    }

    if is_likely_code(trimmed) {
        return ClipKind::Code;
    }

    ClipKind::Text
}

pub fn make_preview(text: &str, max_chars: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = String::with_capacity(max_chars.min(text.len()));
    let mut prev_ws = false;
    let mut count = 0;

    for g in text.trim().graphemes(true) {
        if count >= max_chars {
            out.push('…');
            break;
        }
        if g.chars().all(|c| c.is_whitespace()) {
            if !prev_ws {
                out.push(' ');
                count += 1;
                prev_ws = true;
            }
        } else {
            out.push_str(g);
            count += 1;
            prev_ws = false;
        }
    }
    out
}

pub fn is_color_string(s: &str) -> bool {
    if s.len() > 48 || s.contains('\n') {
        return false;
    }
    if let Some(hex) = s.strip_prefix('#') {
        let len = hex.len();
        return matches!(len, 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("rgb(")
        || lower.starts_with("rgba(")
        || lower.starts_with("hsl(")
        || lower.starts_with("hsla("))
        && lower.ends_with(')')
}

fn is_single_url(s: &str) -> bool {
    if s.contains(char::is_whitespace) || s.len() > 2048 {
        return false;
    }
    if !(s.starts_with("http://") || s.starts_with("https://")) {
        return false;
    }
    Url::parse(s).is_ok()
}

fn is_likely_code(s: &str) -> bool {
    // Valid JSON object or array
    if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
        if serde_json::from_str::<serde_json::Value>(s).is_ok() {
            return true;
        }
    }

    let line_count = s.lines().count();
    let mut score = 0i32;

    let prefixes = [
        "fn ",
        "pub fn ",
        "async fn ",
        "const ",
        "let ",
        "var ",
        "function ",
        "import ",
        "export ",
        "from ",
        "def ",
        "class ",
        "interface ",
        "type ",
        "struct ",
        "enum ",
        "SELECT ",
        "INSERT ",
        "UPDATE ",
        "DELETE ",
        "CREATE TABLE",
        "#!/",
        "<?php",
        "<!doctype",
        "<div",
        "<svg",
        "package ",
    ];

    for line in s.lines().take(12) {
        let t = line.trim_start();
        if prefixes.iter().any(|p| t.starts_with(p)) {
            score += 2;
        }
        if t.ends_with(';') || t.ends_with('{') || t.ends_with("};") {
            score += 1;
        }
    }

    if s.contains("=>") || s.contains("::") || s.contains("->") || s.contains("===") {
        score += 2;
    }
    if line_count >= 2 && s.contains('{') && s.contains('}') {
        score += 2;
    }

    score >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_colors_links_code_and_thai_text() {
        assert_eq!(classify_text("#2563EB"), ClipKind::Color);
        assert_eq!(classify_text("rgba(24, 24, 27, 0.85)"), ClipKind::Color);
        assert_eq!(
            classify_text("https://learn.microsoft.com/en-us/windows/win32/"),
            ClipKind::Link
        );
        assert_eq!(classify_text(r#"{"name":"klip","fast":true}"#), ClipKind::Code);
        assert_eq!(
            classify_text("pub fn main() {\n    println!(\"hi\");\n}"),
            ClipKind::Code
        );
        assert_eq!(
            classify_text("สรุปการประชุมวันศุกร์เวลา 14:00 น."),
            ClipKind::Text
        );
    }

    #[test]
    fn preview_handles_unicode_safely() {
        let preview = make_preview("สวัสดี\n\n   ชาวโลก   Klip", 12);
        assert_eq!(preview, "สวัสดี ชาวโลก …");
        // Must not split Thai base consonant from combining tone mark (ถ + ้ = 1 grapheme)
        let thai_cluster = make_preview("ถ้ามีเวลา", 1);
        assert_eq!(thai_cluster, "ถ้…");
    }
}
