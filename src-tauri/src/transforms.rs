use base64::Engine;
use url::Url;

const TRACKING_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "si",
    "igshid",
    "ref",
    "ref_src",
    "spm",
    "_hsenc",
    "_hsmi",
];

pub fn apply_transform(text: &str, transform: &str) -> Result<String, String> {
    match transform {
        "plain_text" => Ok(text.to_string()),
        "format_json" => {
            let val: serde_json::Value =
                serde_json::from_str(text.trim()).map_err(|e| format!("Invalid JSON: {e}"))?;
            serde_json::to_string_pretty(&val).map_err(|e| format!("JSON format error: {e}"))
        }
        "minify_json" => {
            let val: serde_json::Value =
                serde_json::from_str(text.trim()).map_err(|e| format!("Invalid JSON: {e}"))?;
            serde_json::to_string(&val).map_err(|e| format!("JSON minify error: {e}"))
        }
        "strip_tracking_url" => {
            let mut parsed =
                Url::parse(text.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
            let kept: Vec<(String, String)> = parsed
                .query_pairs()
                .filter(|(k, _)| {
                    let lower = k.to_ascii_lowercase();
                    !lower.starts_with("utm_") && !TRACKING_PARAMS.contains(&lower.as_str())
                })
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            if kept.is_empty() {
                parsed.set_query(None);
            } else {
                let mut pairs = parsed.query_pairs_mut();
                pairs.clear();
                for (k, v) in kept {
                    pairs.append_pair(&k, &v);
                }
            }
            Ok(parsed.to_string())
        }
        "uppercase" => Ok(text.to_uppercase()),
        "lowercase" => Ok(text.to_lowercase()),
        "trim_lines" => Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n")),
        "single_line" => Ok(text.split_whitespace().collect::<Vec<_>>().join(" ")),
        "encode_base64" => Ok(base64::engine::general_purpose::STANDARD.encode(text.as_bytes())),
        "decode_base64" => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(text.trim())
                .map_err(|e| format!("Invalid Base64: {e}"))?;
            String::from_utf8(bytes).map_err(|e| format!("Decoded bytes are not UTF-8: {e}"))
        }
        _ => Err(format!("Unknown transform: {transform}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tracking_params_from_url() {
        let cleaned = apply_transform(
            "https://example.com/post?id=42&utm_source=twitter&fbclid=abc123&lang=th",
            "strip_tracking_url",
        )
        .unwrap();
        assert_eq!(cleaned, "https://example.com/post?id=42&lang=th");
    }

    #[test]
    fn formats_and_minifies_json() {
        let pretty = apply_transform(r#"{"a":1,"b":[2,3]}"#, "format_json").unwrap();
        assert!(pretty.contains('\n'));
        let mini = apply_transform(&pretty, "minify_json").unwrap();
        assert_eq!(mini, r#"{"a":1,"b":[2,3]}"#);
    }
}
