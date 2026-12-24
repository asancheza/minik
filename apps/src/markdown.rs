use core::fmt::{self, Write};

pub fn safe(out: &mut impl Write, input: &[u8]) -> fmt::Result {
    for &byte in input {
        match byte {
            b'\t' => out.write_str("    ")?,
            b'\n' | 0x20..=0x7e => out.write_char(char::from(byte))?,
            _ => write!(out, "\\x{byte:02x}")?,
        }
    }
    Ok(())
}

pub fn render(out: &mut impl Write, text: &str) -> fmt::Result {
    let mut code = false;
    for line in text.lines() {
        if line.starts_with("```") {
            code = !code;
            out.write_str("---- code ----\n")?;
            continue;
        }
        let line = if code {
            line
        } else {
            let mut stripped = line;
            if line.starts_with('#') {
                stripped = line.trim_start_matches('#').trim_start();
            } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                out.write_str("  * ")?;
                stripped = item;
            } else if let Some(quote) = line.strip_prefix("> ") {
                out.write_str("| ")?;
                stripped = quote;
            }
            stripped
        };
        let mut bytes = line.as_bytes();
        while !bytes.is_empty() {
            if !code && bytes[0] == b'[' {
                if let Some(end) = bytes.iter().position(|b| *b == b']') {
                    if bytes.get(end + 1) == Some(&b'(') {
                        if let Some(close) = bytes[end + 2..].iter().position(|b| *b == b')') {
                            safe(out, &bytes[1..end])?;
                            out.write_str(" <")?;
                            safe(out, &bytes[end + 2..end + 2 + close])?;
                            out.write_char('>')?;
                            bytes = &bytes[end + 3 + close..];
                            continue;
                        }
                    }
                }
            }
            safe(out, &bytes[..1])?;
            bytes = &bytes[1..];
        }
        out.write_char('\n')?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn subset_and_terminal_escape() {
        let mut out = std::string::String::new();
        render(
            &mut out,
            "# Title\n- [link](https://x)\n```\n# literal\n```\n\x1b[2J",
        )
        .unwrap();
        assert_eq!(
            out,
            "Title\n  * link <https://x>\n---- code ----\n# literal\n---- code ----\n\\x1b[2J\n"
        );
    }
}
