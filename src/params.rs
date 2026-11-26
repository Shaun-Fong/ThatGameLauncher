//! Launch parameters are a small ordered map of environment variables.
//!
//! The settings window edits one `KEY=VALUE` pair per line. On disk (and for
//! import/export) the same map is represented as a flat JSON object. Keeping
//! the representation here makes the config file, the dialogs and the launch
//! path agree on validation and escaping.

use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub key: String,
    pub value: String,
}

impl Param {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }
}

/// The only parameter a fresh installation sends. victory has its own defaults
/// for everything else; users can add the Play.cmd tuning variables explicitly.
pub fn default_params() -> Vec<Param> {
    vec![Param::new("VICTORY_LOG", "info")]
}

pub fn validate(params: &[Param]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (index, param) in params.iter().enumerate() {
        validate_key(&param.key).map_err(|err| format!("第 {} 个参数：{err}", index + 1))?;
        validate_value(&param.value).map_err(|err| format!("第 {} 个参数：{err}", index + 1))?;
        let normalized = param.key.to_ascii_uppercase();
        if !seen.insert(normalized) {
            return Err(format!("参数键重复：{}", param.key));
        }
    }
    Ok(())
}

fn validate_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("参数键不能为空。".to_string());
    }
    if key.chars().any(char::is_whitespace)
        || key.contains('=')
        || key.contains('\0')
        || key.contains('\r')
        || key.contains('\n')
    {
        return Err(format!("参数键不能包含空白、等号或控制字符：{key}"));
    }
    Ok(())
}

fn validate_value(value: &str) -> Result<(), String> {
    if value.contains('\0') || value.contains('\r') || value.contains('\n') {
        return Err("参数值不能包含 NUL 或换行。".to_string());
    }
    Ok(())
}

/// Compare only the key sets, case-insensitively as Windows does for env vars.
pub fn same_keys(a: &[Param], b: &[Param]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let keys: HashSet<String> = a.iter().map(|p| p.key.to_ascii_uppercase()).collect();
    b.iter().all(|p| keys.contains(&p.key.to_ascii_uppercase()))
}

pub fn to_lines(params: &[Param]) -> String {
    params
        .iter()
        .map(|param| format!("{}={}", param.key, param.value))
        .collect::<Vec<_>>()
        .join("\r\n")
}

pub fn parse_lines(text: &str) -> Result<Vec<Param>, String> {
    let mut params = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("第 {} 行缺少 '='：{line}", index + 1));
        };
        params.push(Param::new(key.trim(), value.trim()));
    }
    validate(&params)?;
    Ok(params)
}

pub fn to_json(params: &[Param]) -> String {
    if params.is_empty() {
        return "{}".to_string();
    }
    let mut out = String::from("{\n");
    for (index, param) in params.iter().enumerate() {
        out.push_str("  ");
        out.push_str(&quote(&param.key));
        out.push_str(": ");
        out.push_str(&quote(&param.value));
        if index + 1 < params.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push('}');
    out
}

pub fn to_json_compact(params: &[Param]) -> String {
    let body = params
        .iter()
        .map(|param| format!("{}:{}", quote(&param.key), quote(&param.value)))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{{body}}}")
}

pub fn parse_json(text: &str) -> Result<Vec<Param>, String> {
    let mut parser = Parser {
        chars: text.trim_start_matches('\u{feff}').chars().peekable(),
    };
    parser.skip_ws();
    parser.expect('{')?;
    let mut params = Vec::new();
    parser.skip_ws();
    if parser.peek() == Some('}') {
        parser.next();
    } else {
        loop {
            parser.skip_ws();
            let key = parser.parse_string()?;
            parser.skip_ws();
            parser.expect(':')?;
            parser.skip_ws();
            let value = if parser.peek() == Some('"') {
                parser.parse_string()?
            } else {
                parser.parse_scalar()?
            };
            params.push(Param { key, value });
            parser.skip_ws();
            match parser.next() {
                Some(',') => continue,
                Some('}') => break,
                Some(other) => {
                    return Err(format!("JSON 对象中应为 ',' 或 '}}'，实际为 {other:?}"));
                }
                None => return Err("JSON 对象未结束。".to_string()),
            }
        }
    }
    parser.skip_ws();
    if parser.peek().is_some() {
        return Err("JSON 对象结束后还有多余内容。".to_string());
    }
    validate(&params)?;
    Ok(params)
}

fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

struct Parser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }

    fn next(&mut self) -> Option<char> {
        self.chars.next()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.next();
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        match self.next() {
            Some(ch) if ch == expected => Ok(()),
            Some(ch) => Err(format!("JSON 中应为 {expected:?}，实际为 {ch:?}")),
            None => Err(format!("JSON 缺少 {expected:?}")),
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.next() {
                None => return Err("JSON 字符串未结束。".to_string()),
                Some('"') => return Ok(out),
                Some('\\') => match self.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('b') => out.push('\u{08}'),
                    Some('f') => out.push('\u{0c}'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.next() != Some('\\') || self.next() != Some('u') {
                                return Err("JSON 代理对不完整。".to_string());
                            }
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("JSON 代理对无效。".to_string());
                            }
                            let scalar = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            out.push(
                                char::from_u32(scalar)
                                    .ok_or_else(|| "JSON Unicode 转义无效。".to_string())?,
                            );
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("JSON 代理对无效。".to_string());
                        } else {
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| "JSON Unicode 转义无效。".to_string())?,
                            );
                        }
                    }
                    Some(other) => return Err(format!("JSON 转义无效：\\{other}")),
                    None => return Err("JSON 转义未结束。".to_string()),
                },
                Some(ch) if (ch as u32) < 0x20 => {
                    return Err("JSON 字符串包含未转义的控制字符。".to_string());
                }
                Some(ch) => out.push(ch),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let ch = self
                .next()
                .ok_or_else(|| "JSON Unicode 转义不完整。".to_string())?;
            let digit = ch
                .to_digit(16)
                .ok_or_else(|| format!("JSON Unicode 转义包含非十六进制字符：{ch}"))?;
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn parse_scalar(&mut self) -> Result<String, String> {
        let mut token = String::new();
        while let Some(ch) = self.peek() {
            if ch == ',' || ch == '}' || ch.is_whitespace() {
                break;
            }
            token.push(ch);
            self.next();
        }
        if token.is_empty() {
            return Err("JSON 值不能为空。".to_string());
        }
        match token.to_ascii_lowercase().as_str() {
            "true" | "false" => Ok(token),
            "null" => Ok(String::new()),
            _ if token.parse::<f64>().is_ok() => Ok(token),
            _ => Err(format!(
                "不支持的 JSON 值：{token}（只支持字符串、数字、布尔或 null）"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_preserves_text_and_escapes() {
        let params = vec![
            Param::new("VICTORY_LOG", "info"),
            Param::new("CUSTOM_PATH", "C:\\Games\\\"Quoted\"\\中文"),
            Param::new("TAB", "a\tb"),
        ];
        let pretty = to_json(&params);
        assert_eq!(parse_json(&pretty).unwrap(), params);
        let compact = to_json_compact(&params);
        assert_eq!(parse_json(&compact).unwrap(), params);
    }

    #[test]
    fn json_accepts_numbers_booleans_and_null() {
        let params = parse_json(r#"{"A":1,"B":true,"C":false,"D":null}"#).unwrap();
        assert_eq!(
            params,
            vec![
                Param::new("A", "1"),
                Param::new("B", "true"),
                Param::new("C", "false"),
                Param::new("D", ""),
            ]
        );
    }

    #[test]
    fn json_rejects_duplicate_keys_case_insensitively() {
        let err = parse_json(r#"{"VICTORY_LOG":"info","victory_log":"debug"}"#).unwrap_err();
        assert!(err.contains("参数键重复"), "{err}");
    }

    #[test]
    fn json_rejects_nested_and_trailing_content() {
        assert!(parse_json(r#"{"A":{"B":"C"}}"#).is_err());
        assert!(parse_json(r#"{"A":"B"} extra"#).is_err());
    }

    #[test]
    fn lines_roundtrip_and_validate() {
        let params = vec![Param::new("A", "1"), Param::new("B", "two words")];
        assert_eq!(parse_lines(&to_lines(&params)).unwrap(), params);
        assert!(parse_lines("A=1\nBAD LINE").is_err());
        assert!(parse_lines("A=1\nA=2").is_err());
        assert!(parse_lines("=1").is_err());
    }

    #[test]
    fn key_comparison_is_case_insensitive() {
        let a = vec![Param::new("VICTORY_LOG", "info")];
        let b = vec![Param::new("victory_log", "debug")];
        assert!(same_keys(&a, &b));
        assert!(!same_keys(&a, &[]));
    }

    #[test]
    fn default_is_only_victory_log() {
        assert_eq!(default_params(), vec![Param::new("VICTORY_LOG", "info")]);
    }
}
