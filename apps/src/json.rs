use core::fmt::{self, Write};
use minik_json::{Kind, Value};

pub fn lookup<'a, 't>(mut value: Value<'a, 't>, path: &str) -> Result<Value<'a, 't>, &'static str> {
    if path == "." {
        return Ok(value);
    }
    let path = path.strip_prefix('.').ok_or("path must start with .")?;
    for part in path.split('.') {
        if part.is_empty() {
            return Err("empty path component");
        }
        value = match value.kind() {
            Kind::Object => value
                .member(part)
                .map_err(|_| "invalid object")?
                .ok_or("key not found")?,
            Kind::Array => {
                if !part.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("array index must be decimal");
                }
                let index = part.parse::<usize>().map_err(|_| "index too large")?;
                value
                    .children()
                    .map_err(|_| "invalid array")?
                    .nth(index)
                    .ok_or("index out of range")?
            }
            _ => return Err("path crosses scalar value"),
        };
    }
    Ok(value)
}

pub fn pretty(out: &mut impl Write, value: Value<'_, '_>, depth: usize) -> fmt::Result {
    if !matches!(value.kind(), Kind::Array | Kind::Object) {
        // JSON permits literal C1 control codepoints inside strings; escape
        // these for terminal output without changing their JSON string value.
        for ch in value.raw().chars() {
            if ('\u{7f}'..='\u{9f}').contains(&ch) {
                write!(out, "\\u{:04x}", u32::from(ch))?;
            } else {
                out.write_char(ch)?;
            }
        }
        return Ok(());
    }
    let object = value.kind() == Kind::Object;
    out.write_char(if object { '{' } else { '[' })?;
    let mut children = value.children().map_err(|_| fmt::Error)?.peekable();
    if children.peek().is_some() {
        out.write_char('\n')?;
        while let Some(child) = children.next() {
            for _ in 0..depth + 1 {
                out.write_str("  ")?;
            }
            if object {
                pretty(out, child, depth + 1)?;
                out.write_str(": ")?;
                pretty(out, children.next().ok_or(fmt::Error)?, depth + 1)?;
            } else {
                pretty(out, child, depth + 1)?;
            }
            if children.peek().is_some() {
                out.write_char(',')?;
            }
            out.write_char('\n')?;
        }
        for _ in 0..depth {
            out.write_str("  ")?;
        }
    }
    out.write_char(if object { '}' } else { ']' })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use minik_json::{Document, Limits, Token};
    #[test]
    fn exact_lexemes_and_paths() {
        let mut tokens = [Token::EMPTY; 64];
        let d = Document::parse(
            r#"{"x":[1e+300,"\uD83D\uDE00",9007199254740993]}"#,
            &mut tokens,
            Limits::default(),
        )
        .unwrap();
        let mut out = std::string::String::new();
        pretty(&mut out, d.root(), 0).unwrap();
        assert!(out.contains("1e+300"));
        assert!(out.contains("9007199254740993"));
        assert!(out.contains(r#""\uD83D\uDE00""#));
        assert_eq!(lookup(d.root(), ".x.2").unwrap().raw(), "9007199254740993");
        assert!(lookup(d.root(), ".x.3").is_err());
        assert!(lookup(d.root(), ".x..1").is_err());
    }
    #[test]
    fn terminal_c1_controls_are_json_escaped() {
        let mut tokens = [Token::EMPTY; 8];
        let d = Document::parse(
            "{\"\u{9b}\":\"\u{7f}\u{85}\"}",
            &mut tokens,
            Limits::default(),
        )
        .unwrap();
        let mut out = std::string::String::new();
        pretty(&mut out, d.root(), 0).unwrap();
        assert_eq!(out, "{\n  \"\\u009b\": \"\\u007f\\u0085\"\n}");
    }
}
