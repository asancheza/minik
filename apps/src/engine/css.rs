use super::*;

fn length(value: &str) -> Option<i32> {
    let value = value.trim().strip_suffix("px").unwrap_or(value.trim());
    value.parse::<i32>().ok().filter(|v| (0..=4096).contains(v))
}
fn color(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(n),
            3 => Some(((n >> 8) * 17 << 16) | ((n >> 4 & 15) * 17 << 8) | ((n & 15) * 17)),
            _ => None,
        };
    }
    match value {
        "black" => Some(0),
        "white" => Some(0xffffff),
        "red" => Some(0xff0000),
        "green" => Some(0x008000),
        "blue" => Some(0x0000ff),
        "yellow" => Some(0xffff00),
        "gray" | "grey" => Some(0x808080),
        "navy" => Some(0x000080),
        "teal" => Some(0x008080),
        "orange" => Some(0xffa500),
        _ => None,
    }
}
fn edges(value: &str) -> Option<[i32; 4]> {
    let mut vals = [0; 4];
    let mut count = 0;
    for v in value.split_whitespace() {
        if count == 4 {
            return None;
        }
        vals[count] = length(v)?;
        count += 1;
    }
    match count {
        1 => Some([vals[0]; 4]),
        2 => Some([vals[0], vals[1], vals[0], vals[1]]),
        3 => Some([vals[0], vals[1], vals[2], vals[1]]),
        4 => Some(vals),
        _ => None,
    }
}

impl Engine<'_> {
    pub fn stylesheet(&mut self, source: Span) -> Result<(), Error> {
        let mut at = 0;
        while at < source.len as usize {
            let text = self.text(source);
            let rest = &text[at..];
            if rest.trim().is_empty() {
                break;
            }
            if rest.trim_start().starts_with("/*") {
                let start = rest.find("/*").unwrap();
                if let Some(end) = rest[start + 2..].find("*/") {
                    at += start + end + 4;
                    continue;
                }
                self.css_ignored += 1;
                break;
            }
            let Some(open) = rest.find('{') else {
                self.css_ignored += 1;
                break;
            };
            let Some(close) = rest[open + 1..].find('}') else {
                self.css_ignored += 1;
                break;
            };
            let begin = at + open + 1;
            let end = begin + close;
            let selector = Span {
                start: source.start + at as u32,
                len: open as u32,
            };
            let declarations = Span {
                start: source.start + begin as u32,
                len: close as u32,
            };
            if self.text(selector).trim().starts_with('@') || !self.valid_selector(selector) {
                self.css_ignored += 1;
            } else {
                if self.rule_count == self.rules.len() {
                    return Err(Error::Rules);
                }
                self.rules[self.rule_count] = Rule {
                    selector,
                    declarations,
                };
                self.rule_count += 1;
            }
            at = end + 1;
        }
        Ok(())
    }
    fn valid_selector(&self, s: Span) -> bool {
        self.text(s)
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.#*, \t\r\n".contains(&b))
    }
    fn compound(&self, node: u16, selector: &str) -> Option<u32> {
        let n = self.nodes[node as usize];
        let bytes = selector.as_bytes();
        let mut at = 0;
        let mut score = 0;
        while at < bytes.len() {
            let prefix = bytes[at];
            if prefix == b'*' {
                at += 1;
                continue;
            }
            let start = if prefix == b'#' || prefix == b'.' {
                at + 1
            } else {
                at
            };
            let end = bytes[start..]
                .iter()
                .position(|&b| b == b'#' || b == b'.')
                .unwrap_or(bytes.len() - start)
                + start;
            let value = &selector[start..end];
            if value.is_empty() {
                return None;
            }
            match prefix {
                b'#' => {
                    if self.text(n.id) != value {
                        return None;
                    }
                    score += 100;
                }
                b'.' => {
                    if !self.text(n.class).split_whitespace().any(|v| v == value) {
                        return None;
                    }
                    score += 10;
                }
                _ => {
                    if !self.text(n.tag).eq_ignore_ascii_case(value) {
                        return None;
                    }
                    score += 1;
                }
            }
            at = end;
        }
        Some(score)
    }
    pub fn selector(&self, node: u16, selector: &str) -> Option<u32> {
        let mut parts = selector.split_whitespace().rev();
        let mut score = self.compound(node, parts.next()?)?;
        let mut parent = self.nodes[node as usize].parent;
        for part in parts {
            loop {
                if parent == NONE {
                    return None;
                }
                if let Some(s) = self.compound(parent, part) {
                    score += s;
                    parent = self.nodes[parent as usize].parent;
                    break;
                }
                parent = self.nodes[parent as usize].parent;
            }
        }
        Some(score)
    }
    fn declarations(
        &mut self,
        style: &mut Style,
        ranks: &mut [u64; 22],
        span: Span,
        specificity: u32,
        order: usize,
    ) {
        // Ranks are per property; a high-specificity color must not suppress another rule's padding.
        let mut offset = 0;
        while offset < span.len as usize {
            let rest = &self.text(span)[offset..];
            let end = rest.find(';').unwrap_or(rest.len());
            let consumed = end + usize::from(end < rest.len());
            let decl = rest[..end].trim();
            if let Some((key, raw)) = decl.split_once(':') {
                let raw = raw.trim();
                let important = raw.ends_with("!important");
                let value = raw.strip_suffix("!important").unwrap_or(raw).trim();
                let rank =
                    (u64::from(important) << 63) | ((specificity as u64) << 32) | order as u64;
                let mut recognized = true;
                macro_rules! set {
                    ($i:expr, $field:expr, $v:expr) => {
                        if let Some(v) = $v {
                            if rank >= ranks[$i] {
                                $field = v;
                                ranks[$i] = rank;
                            }
                        } else {
                            recognized = false;
                        }
                    };
                }
                match key.trim() {
                    "color" => set!(0, style.color, color(value)),
                    "background" | "background-color" => {
                        let c = if value == "transparent" {
                            Some(None)
                        } else {
                            color(value).map(Some)
                        };
                        set!(1, style.background, c);
                    }
                    "font-size" => set!(
                        2,
                        style.font,
                        length(value).filter(|v| (7..=32).contains(v))
                    ),
                    "width" => set!(
                        3,
                        style.width,
                        if value == "auto" {
                            Some(None)
                        } else {
                            length(value).map(Some)
                        }
                    ),
                    "height" => set!(
                        4,
                        style.height,
                        if value == "auto" {
                            Some(None)
                        } else {
                            length(value).map(Some)
                        }
                    ),
                    "display" => set!(
                        5,
                        style.display,
                        match value {
                            "none" => Some(0),
                            "inline" => Some(1),
                            "block" => Some(2),
                            _ => None,
                        }
                    ),
                    "margin" | "padding" => {
                        if let Some(e) = edges(value) {
                            let base = if key.trim() == "margin" { 6 } else { 10 };
                            for j in 0..4 {
                                if rank >= ranks[base + j] {
                                    if base == 6 {
                                        style.margin[j] = e[j];
                                    } else {
                                        style.padding[j] = e[j];
                                    }
                                    ranks[base + j] = rank;
                                }
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "margin-top" => set!(6, style.margin[0], length(value)),
                    "margin-right" => set!(7, style.margin[1], length(value)),
                    "margin-bottom" => set!(8, style.margin[2], length(value)),
                    "margin-left" => set!(9, style.margin[3], length(value)),
                    "padding-top" => set!(10, style.padding[0], length(value)),
                    "padding-right" => set!(11, style.padding[1], length(value)),
                    "padding-bottom" => set!(12, style.padding[2], length(value)),
                    "padding-left" => set!(13, style.padding[3], length(value)),
                    "border-width" => set!(14, style.border, length(value)),
                    "border-color" => set!(15, style.border_color, color(value)),
                    "border" => {
                        let mut p = value.split_whitespace();
                        let w = p.next().and_then(length);
                        let solid = p.next() == Some("solid");
                        let c = p.next().and_then(color);
                        if solid && w.is_some() && c.is_some() && p.next().is_none() {
                            set!(14, style.border, w);
                            set!(15, style.border_color, c);
                        } else {
                            recognized = false;
                        }
                    }
                    _ => recognized = false,
                }
                if !recognized {
                    self.css_ignored += 1;
                }
            } else if !decl.is_empty() {
                self.css_ignored += 1;
            }
            offset += consumed;
        }
    }
    pub fn compute(&mut self) {
        // DOM is arena-ordered on parse; mutations can reparent later nodes, so traverse the tree.
        self.compute_node(0, Node::EMPTY.style, 0);
    }
    fn compute_node(&mut self, node: u16, inherited: Style, depth: usize) {
        if depth >= 32 {
            return;
        }
        let n = self.nodes[node as usize];
        let tag = self.text(n.tag);
        let block = [
            "body",
            "html",
            "div",
            "section",
            "article",
            "header",
            "footer",
            "main",
            "p",
            "pre",
            "ul",
            "ol",
            "li",
            "h1",
            "h2",
            "h3",
            "h4",
            "blockquote",
            "hr",
        ]
        .contains(&tag);
        let mut style = Style {
            color: inherited.color,
            font: inherited.font,
            display: if block { 2 } else { 1 },
            ..Style::default()
        };
        if [
            "head", "style", "script", "meta", "link", "title", "base", "source",
        ]
        .contains(&tag)
        {
            style.display = 0;
        }
        if tag == "body" {
            style.font = 14;
        }
        if tag == "p" {
            style.margin = [7, 0, 7, 0];
        }
        if tag == "h1" {
            style.font = 28;
            style.margin = [7, 0, 7, 0];
        }
        if tag == "h2" {
            style.font = 21;
            style.margin = [7, 0, 7, 0];
        }
        if tag == "a" {
            style.color = 0x0066bb;
        }
        if tag == "button" {
            style.background = Some(0xddeeff);
            style.padding = [4, 8, 4, 8];
            style.border = 1;
            style.border_color = 0x507080;
        }
        if tag == "video" {
            style.display = 2;
            style.width = Some(320);
            style.height = Some(240);
            style.background = Some(0);
        }
        let mut ranks = [0u64; 22];
        for i in 0..self.rule_count {
            let rule = self.rules[i];
            let score = self
                .text(rule.selector)
                .split(',')
                .filter_map(|s| self.selector(node, s.trim()))
                .max();
            if let Some(score) = score {
                self.declarations(&mut style, &mut ranks, rule.declarations, score, i + 1);
            }
        }
        self.declarations(&mut style, &mut ranks, n.inline, 1000, self.rule_count + 1);
        self.nodes[node as usize].style = style;
        let mut child = n.first;
        while child != NONE {
            self.compute_node(child, style, depth + 1);
            child = self.nodes[child as usize].next;
        }
    }
    pub fn set_style(&mut self, node: u16, property: &str, value: &str) -> Result<(), Error> {
        let old = self.nodes[node as usize].inline;
        let start = self.used;
        // Copy through a fixed small buffer to avoid borrowing the pool across writes.
        if old.len > 4096 {
            return Err(Error::Strings);
        }
        let mut copy = [0; 4096];
        copy[..old.len as usize].copy_from_slice(self.text(old).as_bytes());
        self.store(&copy[..old.len as usize])?;
        self.store(b";")?;
        self.store(property.as_bytes())?;
        self.store(b":")?;
        self.store(value.as_bytes())?;
        self.nodes[node as usize].inline = Span {
            start: start as u32,
            len: (self.used - start) as u32,
        };
        Ok(())
    }
}
