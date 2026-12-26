use super::*;

fn next_rule(text: &str, at: &mut usize) -> Result<Option<(Span, Span, bool)>, Error> {
    let bytes = text.as_bytes();
    loop {
        while *at < bytes.len() && bytes[*at].is_ascii_whitespace() {
            *at += 1;
        }
        if bytes.get(*at..).is_some_and(|s| s.starts_with(b"/*")) {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 4;
        } else {
            break;
        }
    }
    if *at == bytes.len() {
        return Ok(None);
    }
    let start = *at;
    let mut quote = 0;
    let mut parentheses = 0usize;
    let mut open = None;
    while *at < bytes.len() {
        let byte = bytes[*at];
        if quote != 0 {
            if byte == b'\\' {
                *at += 1;
            } else if byte == quote {
                quote = 0;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = byte;
        } else if bytes[*at..].starts_with(b"/*") {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 3;
        } else if byte == b'(' {
            parentheses += 1;
        } else if byte == b')' {
            parentheses = parentheses.checked_sub(1).ok_or(Error::Stylesheet)?;
        } else if parentheses == 0 && byte == b';' && bytes[start] == b'@' {
            *at += 1;
            return Ok(Some((
                Span {
                    start: start as u32,
                    len: (*at - start) as u32,
                },
                Span::default(),
                true,
            )));
        } else if parentheses == 0 && byte == b'{' {
            open = Some(*at);
            *at += 1;
            break;
        } else if byte == b'}' {
            return Err(Error::Stylesheet);
        }
        *at += 1;
    }
    let open = open.ok_or(Error::Stylesheet)?;
    let mut depth = 1usize;
    while *at < bytes.len() {
        let byte = bytes[*at];
        if quote != 0 {
            if byte == b'\\' {
                *at += 1;
            } else if byte == quote {
                quote = 0;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = byte;
        } else if bytes[*at..].starts_with(b"/*") {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 3;
        } else if byte == b'{' {
            depth += 1;
            if depth > 32 {
                return Err(Error::StylesheetDepth);
            }
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                let end = *at;
                *at += 1;
                return Ok(Some((
                    Span {
                        start: start as u32,
                        len: (open - start) as u32,
                    },
                    Span {
                        start: (open + 1) as u32,
                        len: (end - open - 1) as u32,
                    },
                    bytes[start] == b'@',
                )));
            }
        }
        *at += 1;
    }
    Err(Error::Stylesheet)
}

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
        while let Some((selector, declarations, unsupported)) =
            next_rule(self.text(source), &mut at)?
        {
            let selector = Span {
                start: source.start + selector.start,
                ..selector
            };
            let declarations = Span {
                start: source.start + declarations.start,
                ..declarations
            };
            if unsupported || !Self::valid_selector_text(self.text(selector)) {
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
        }
        Ok(())
    }
    /// Copy only admitted flat rules; never retain a second full HTTP body.
    pub fn external_stylesheet(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let text = core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
        let mut at = 0;
        while let Some((selector, declarations, unsupported)) = next_rule(text, &mut at)? {
            let selector = &text[selector.start as usize..(selector.start + selector.len) as usize];
            if unsupported || !Self::valid_selector_text(selector) {
                self.css_ignored += 1;
                continue;
            }
            if self.rule_count == self.rules.len() {
                return Err(Error::Rules);
            }
            let selector = self.store(selector.as_bytes())?;
            let declarations = self.store(
                &bytes
                    [declarations.start as usize..(declarations.start + declarations.len) as usize],
            )?;
            self.rules[self.rule_count] = Rule {
                selector,
                declarations,
            };
            self.rule_count += 1;
        }
        Ok(())
    }
    fn valid_selector_text(s: &str) -> bool {
        s.split(',').all(|part| {
            part.trim() == ":root"
                || part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.#* \t\r\n".contains(&b))
        })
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
        if selector.trim() == ":root" {
            return (node == 0 || self.text(self.nodes[node as usize].tag) == "html").then_some(10);
        }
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
    fn css_value<'a>(&'a self, value: &'a str, node: u16, depth: usize) -> Option<&'a str> {
        if !value.starts_with("var(") {
            return Some(value);
        }
        if depth == 8 {
            return None;
        }
        let inner = value.strip_prefix("var(")?.strip_suffix(')')?;
        let (name, fallback) = inner
            .split_once(',')
            .map_or((inner, None), |(a, b)| (a, Some(b.trim())));
        let name = name.trim();
        if !name.starts_with("--") {
            return None;
        }
        // Scoped custom-property cascade is not implemented. Do not substitute
        // a root value through a known local override.
        let mut ancestor = node;
        loop {
            let current = self.nodes[ancestor as usize];
            if self
                .text(current.inline)
                .split(';')
                .any(|d| d.split_once(':').is_some_and(|(k, _)| k.trim() == name))
            {
                return None;
            }
            for rule in &self.rules[..self.rule_count] {
                if self
                    .text(rule.selector)
                    .split(',')
                    .any(|s| s.trim() == ":root")
                {
                    continue;
                }
                if self
                    .text(rule.selector)
                    .split(',')
                    .any(|s| self.selector(ancestor, s.trim()).is_some())
                    && self
                        .text(rule.declarations)
                        .split(';')
                        .any(|d| d.split_once(':').is_some_and(|(k, _)| k.trim() == name))
                {
                    return None;
                }
            }
            if current.parent == NONE {
                break;
            }
            ancestor = current.parent;
        }
        let mut found = None;
        let mut important = false;
        for rule in &self.rules[..self.rule_count] {
            if !self
                .text(rule.selector)
                .split(',')
                .any(|s| s.trim() == ":root")
            {
                continue;
            }
            for declaration in self.text(rule.declarations).split(';') {
                if let Some((key, raw)) = declaration.split_once(':') {
                    if key.trim() == name {
                        let raw = raw.trim();
                        let priority = raw.ends_with("!important");
                        if priority || !important {
                            found = Some(raw.strip_suffix("!important").unwrap_or(raw).trim());
                            important = priority;
                        }
                    }
                }
            }
        }
        self.css_value(found.or(fallback)?, node, depth + 1)
    }
    fn declarations(
        &mut self,
        style: &mut Style,
        ranks: &mut [u64; 36],
        span: Span,
        specificity: u32,
        order: usize,
        node: u16,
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
                let raw_value = raw.strip_suffix("!important").unwrap_or(raw).trim();
                let Some(value) = self.css_value(raw_value, node, 0) else {
                    self.css_ignored += 1;
                    offset += consumed;
                    continue;
                };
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
                    "color" => set!(
                        0,
                        style.color,
                        if value == "inherit" {
                            let parent = self.nodes[node as usize].parent;
                            Some(if parent == NONE {
                                Node::EMPTY.style.color
                            } else {
                                self.nodes[parent as usize].style.color
                            })
                        } else {
                            color(value)
                        }
                    ),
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
                            "flex" => Some(3),
                            _ => None,
                        }
                    ),
                    "box-sizing" if value == "border-box" => {}
                    "flex-direction" => {
                        let direction = match value {
                            "row" => Some(0),
                            "column" => Some(1),
                            _ => None,
                        };
                        if rank >= ranks[22] {
                            style.flex.unsupported =
                                (style.flex.unsupported & !1) | u8::from(direction.is_none());
                        }
                        set!(22, style.flex.direction, direction);
                        if direction.is_none() && rank >= ranks[22] {
                            ranks[22] = rank;
                        }
                    }
                    "flex-wrap" => {
                        if rank >= ranks[23] {
                            style.flex.unsupported = (style.flex.unsupported & !2)
                                | if value == "nowrap" { 0 } else { 2 };
                            ranks[23] = rank;
                        }
                        recognized = value == "nowrap";
                    }
                    "justify-content" => {
                        let justify = match value {
                            "normal" | "flex-start" | "start" => Some(0),
                            "flex-end" | "end" => Some(1),
                            "center" => Some(2),
                            "space-between" => Some(3),
                            "space-around" => Some(4),
                            "space-evenly" => Some(5),
                            _ => None,
                        };
                        if rank >= ranks[24] {
                            style.flex.unsupported = (style.flex.unsupported & !4)
                                | if justify.is_some() { 0 } else { 4 };
                        }
                        set!(24, style.flex.justify, justify);
                        if justify.is_none() && rank >= ranks[24] {
                            ranks[24] = rank;
                        }
                    }
                    "align-items" => {
                        let align = match value {
                            "normal" | "stretch" => Some(0),
                            "flex-start" | "start" => Some(1),
                            "flex-end" | "end" => Some(2),
                            "center" => Some(3),
                            _ => None,
                        };
                        if rank >= ranks[25] {
                            style.flex.unsupported =
                                (style.flex.unsupported & !8) | if align.is_some() { 0 } else { 8 };
                        }
                        set!(25, style.flex.align, align);
                        if align.is_none() && rank >= ranks[25] {
                            ranks[25] = rank;
                        }
                    }
                    "gap" => {
                        let mut parts = value.split_whitespace();
                        let first = parts.next().and_then(length);
                        let second = parts.next().map_or(first, length);
                        if first.is_some() && second.is_some() && parts.next().is_none() {
                            set!(26, style.flex.gap[0], first);
                            set!(27, style.flex.gap[1], second);
                        } else {
                            recognized = false;
                        }
                    }
                    "row-gap" => set!(26, style.flex.gap[0], length(value)),
                    "column-gap" => set!(27, style.flex.gap[1], length(value)),
                    "flex-grow" => set!(28, style.flex.grow, value.parse::<u16>().ok()),
                    "flex-shrink" => set!(29, style.flex.shrink, value.parse::<u16>().ok()),
                    "flex-basis" => {
                        let basis = if value == "auto" {
                            Some(None)
                        } else if value == "0%" {
                            Some(Some(0))
                        } else {
                            length(value).map(Some)
                        };
                        if basis.is_some() && rank >= ranks[30] {
                            style.flex.basis_percent = value == "0%";
                        }
                        set!(30, style.flex.basis, basis);
                    }
                    "flex" => {
                        let parsed = match value {
                            "none" => Some((0, 0, None)),
                            "auto" => Some((1, 1, None)),
                            "initial" => Some((0, 1, None)),
                            _ => value.parse::<u16>().ok().map(|v| (v, 1, Some(0))),
                        };
                        if let Some((grow, shrink, basis)) = parsed {
                            if rank >= ranks[30] {
                                style.flex.basis_percent = value.parse::<u16>().is_ok();
                            }
                            set!(28, style.flex.grow, Some(grow));
                            set!(29, style.flex.shrink, Some(shrink));
                            set!(30, style.flex.basis, Some(basis));
                        } else {
                            recognized = false;
                        }
                    }
                    "min-width" | "min-height" if value == "0" || value == "0px" => {
                        let bit = if key.trim() == "min-width" { 1 } else { 2 };
                        let index = if bit == 1 { 31 } else { 32 };
                        if rank >= ranks[index] {
                            style.flex.min_zero |= bit;
                            ranks[index] = rank;
                        }
                    }
                    "margin" | "padding" => {
                        if let Some(e) = edges(value) {
                            let base = if key.trim() == "margin" { 6 } else { 10 };
                            for j in 0..4 {
                                if rank >= ranks[base + j] {
                                    if base == 6 {
                                        style.margin[j] = e[j];
                                        style.flex.margin_auto &= !(1 << j);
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
                    "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
                        let side = match key.trim() {
                            "margin-top" => 0,
                            "margin-right" => 1,
                            "margin-bottom" => 2,
                            _ => 3,
                        };
                        let n = if value == "auto" {
                            let parent = self.nodes[node as usize].parent;
                            (parent != NONE && self.nodes[parent as usize].style.display == 3)
                                .then_some(0)
                        } else {
                            length(value)
                        };
                        if rank >= ranks[6 + side] && n.is_some() {
                            style.flex.margin_auto = (style.flex.margin_auto & !(1 << side))
                                | if value == "auto" { 1 << side } else { 0 };
                        }
                        set!(6 + side, style.margin[side], n);
                    }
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
                    key if key.starts_with("--")
                        && (node == 0 || self.text(self.nodes[node as usize].tag) == "html") => {}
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
        let mut ranks = [0u64; 36];
        for i in 0..self.rule_count {
            let rule = self.rules[i];
            let score = self
                .text(rule.selector)
                .split(',')
                .filter_map(|s| self.selector(node, s.trim()))
                .max();
            if let Some(score) = score {
                self.declarations(
                    &mut style,
                    &mut ranks,
                    rule.declarations,
                    score,
                    i + 1,
                    node,
                );
            }
        }
        self.declarations(
            &mut style,
            &mut ranks,
            n.inline,
            1000,
            self.rule_count + 1,
            node,
        );
        if style.display == 3 && style.flex.unsupported != 0 {
            style.display = 2;
            self.css_ignored += 1;
        }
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
