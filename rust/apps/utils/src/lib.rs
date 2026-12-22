#![no_std]
extern crate alloc;

pub mod keystone;
pub mod macros;
pub use paste;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub fn normalize_path(path: &String) -> String {
    let mut p = path.to_lowercase();
    if !p.starts_with("m/") {
        p = format!("{}{}", "m/", p);
    }
    if !p.starts_with('m') {
        p = format!("{}{}", "m", p);
    }
    p
}

pub fn is_cjk(utf8_string: &str) -> bool {
    for c in utf8_string.chars() {
        if unicode_blocks::is_cjk(c) {
            return true;
        }
    }
    false
}

pub fn compact_byte_arrays(json: &str) -> String {
    let bytes = json.as_bytes();
    let mut output = String::with_capacity(json.len());
    let (mut cursor, mut copied, mut quoted, mut escaped) = (0, 0, false, false);
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else if byte == b'"' {
            quoted = true;
        } else if byte == b'[' {
            let mut end = cursor + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_whitespace()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b',')
            {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b']' {
                if let Ok(values) = serde_json::from_str::<Vec<u8>>(&json[cursor..=end]) {
                    output.push_str(&json[copied..cursor]);
                    output.push('[');
                    for (index, value) in values.iter().enumerate() {
                        if index > 0 {
                            output.push_str(", ");
                        }
                        output.push_str(&value.to_string());
                    }
                    output.push(']');
                    cursor = end + 1;
                    copied = cursor;
                    continue;
                }
            }
        }
        cursor += 1;
    }
    output.push_str(&json[copied..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn compact_byte_arrays_preserves_json_and_strings() {
        let original = serde_json::json!({
            "transaction_message": [1, 0, 255, 42],
            "nested": [{"bytes": [2, 3]}],
            "memo": "Keep [1, 2] and escaped \"quotes\" / 中文 unchanged",
            "not_bytes": [256, -1, 1.5],
            "out_of_range": [256],
            "empty": []
        });
        let pretty = serde_json::to_string_pretty(&original).unwrap();
        let compact = compact_byte_arrays(&pretty);
        assert!(compact.contains("[1, 0, 255, 42]"));
        assert!(compact.contains("[2, 3]"));
        assert!(compact.contains("\"nested\": [\n"));
        assert!(compact.contains("\"not_bytes\": [\n"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&compact).unwrap(),
            original
        );
        assert_eq!(compact_byte_arrays(&compact), compact);
        assert!(compact.len() < pretty.len());
    }

    #[test]
    fn test_normalize_path() {
        let path = "m/48'/0'/0'/2'".to_string();
        let result = normalize_path(&path);
        assert_eq!(result, path);

        let path = "48'/0'/0'/2'".to_string();
        let result = normalize_path(&path);
        assert_eq!(result, "m/48'/0'/0'/2'");
    }

    #[test]
    fn test_is_cjk() {
        let utf8_string = "你好";
        let result = is_cjk(utf8_string);
        assert!(result);

        let utf8_string = "hello";
        let result = is_cjk(utf8_string);
        assert!(!result);

        let utf8_string = "こんにちは";
        let result = is_cjk(utf8_string);
        assert!(result);

        let utf8_string = "안녕하세요";
        let result = is_cjk(utf8_string);
        assert!(result);
    }
}
