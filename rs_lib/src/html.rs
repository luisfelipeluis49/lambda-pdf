use std::fmt::Write as _;
use tl::{Node, Parser, ParserOptions};

const MAX_DOM_DEPTH: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomNodeKind {
    Element(ElementData),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassAttr {
    None,
    Single,
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementData {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub class_attr: ClassAttr,
    pub attrs: Vec<(String, String)>,
    pub svg_xml: Option<String>,
}

impl ElementData {
    pub fn attr(&self, name: &str) -> Option<&str> {
        if name.eq_ignore_ascii_case("id") {
            if let Some(ref id) = self.id {
                return Some(id.as_str());
            }
        } else if name.eq_ignore_ascii_case("class") {
            return match &self.class_attr {
                ClassAttr::Single => self.classes.first().map(String::as_str),
                ClassAttr::Raw(s) => Some(s.as_str()),
                ClassAttr::None => None,
            };
        }
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn has_class(&self, cls: &str) -> bool {
        self.classes.iter().any(|c| c == cls)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomNode {
    pub kind: DomNodeKind,
    pub children: Vec<DomNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub title: String,
    pub lang: String,
    pub styles: Vec<String>,
    pub html_element: Option<ElementData>,
    pub body: DomNode,
}

#[derive(Default)]
struct PreprocessedHtml {
    html: String,
    styles: Vec<String>,
    titles: Vec<String>,
    svgs: Vec<String>,
}

struct BuildState {
    styles: Vec<String>,
    lang: String,
    html_dir: Option<String>,
    html_element: Option<ElementData>,
    title: String,
    extracted_styles: Vec<String>,
    extracted_titles: Vec<String>,
    extracted_svgs: Vec<String>,
}

pub fn parse_html(input: &str) -> ParsedDocument {
    let pre = preprocess_html(input);
    let mut state = BuildState {
        styles: Vec::new(),
        lang: String::new(),
        html_dir: None,
        html_element: None,
        title: String::new(),
        extracted_styles: pre.styles,
        extracted_titles: pre.titles,
        extracted_svgs: pre.svgs,
    };

    let top_nodes = match tl::parse(&pre.html, ParserOptions::default()) {
        Ok(vdom) => {
            let parser = vdom.parser();
            let mut out = Vec::new();
            for handle in vdom.children() {
                convert_tl_handle(*handle, parser, &mut state, 0, &mut out);
            }
            out
        }
        Err(_) => {
            // Fallback: treat input as plain text wrapped in a body element.
            let decoded = decode_html_entities(input);
            if decoded.is_empty() {
                Vec::new()
            } else {
                vec![DomNode {
                    kind: DomNodeKind::Text(decoded),
                    children: Vec::new(),
                }]
            }
        }
    };

    let mut normalized = top_nodes;
    normalize_siblings(&mut normalized);

    // If a <body> element exists, take ownership directly without cloning the DOM tree.
    let mut body = match take_first_element(normalized, "body") {
        Ok(mut body_node) => {
            filter_non_rendered_children(&mut body_node.children);
            body_node
        }
        Err(normalized) => {
            // Fragment mode: unwrap <html> if present and filter out head/metadata nodes.
            let mut frag_children = Vec::new();
            for node in normalized {
                collect_fragment_node(node, &mut frag_children);
            }
            DomNode {
                kind: DomNodeKind::Element(ElementData {
                    tag: "body".to_string(),
                    id: None,
                    classes: Vec::new(),
                    class_attr: ClassAttr::None,
                    attrs: Vec::new(),
                    svg_xml: None,
                }),
                children: frag_children,
            }
        }
    };

    // Propagate `<html dir="...">` onto `<body>` if `<body>` doesn't specify its own `dir`.
    if let Some(html_dir) = state.html_dir {
        if let DomNodeKind::Element(ref mut el) = body.kind {
            if !el.attrs.iter().any(|(k, _)| k == "dir") {
                el.attrs.push(("dir".to_string(), html_dir));
            }
        }
    }

    ParsedDocument {
        title: state.title,
        lang: state.lang,
        styles: state.styles,
        html_element: state.html_element,
        body,
    }
}

fn take_first_element(mut nodes: Vec<DomNode>, target_tag: &str) -> Result<DomNode, Vec<DomNode>> {
    for i in 0..nodes.len() {
        if let DomNodeKind::Element(ref el) = nodes[i].kind {
            if el.tag == target_tag {
                return Ok(nodes.swap_remove(i));
            }
        }
        if !nodes[i].children.is_empty() {
            let children = std::mem::take(&mut nodes[i].children);
            match take_first_element(children, target_tag) {
                Ok(found) => return Ok(found),
                Err(restored) => nodes[i].children = restored,
            }
        }
    }
    Err(nodes)
}

fn collect_fragment_node(mut node: DomNode, out: &mut Vec<DomNode>) {
    match node.kind {
        DomNodeKind::Element(ref el) => match el.tag.as_str() {
            "head" | "style" | "title" | "meta" | "link" | "base" | "script" | "noscript"
            | "template" => {}
            "html" => {
                for child in node.children {
                    collect_fragment_node(child, out);
                }
            }
            _ => {
                filter_non_rendered_children(&mut node.children);
                out.push(node);
            }
        },
        DomNodeKind::Text(ref t) => {
            if is_doctype_text(t) {
                return;
            }
            out.push(node);
        }
    }
}

fn filter_non_rendered_children(children: &mut Vec<DomNode>) {
    children.retain_mut(|child| match &mut child.kind {
        DomNodeKind::Element(el)
            if matches!(
                el.tag.as_str(),
                "style" | "script" | "noscript" | "template" | "title" | "meta" | "link"
                    | "base" | "head"
            ) =>
        {
            false
        }
        DomNodeKind::Element(_) => {
            filter_non_rendered_children(&mut child.children);
            true
        }
        DomNodeKind::Text(t) => !is_doctype_text(t),
    });
}

fn is_doctype_text(text: &str) -> bool {
    let trimmed = text.trim_start().as_bytes();
    trimmed
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<!doctype"))
}

#[inline]
fn lower_tag_stack<'a>(s: &str, buf: &'a mut [u8; 24]) -> Option<&'a str> {
    let bytes = s.as_bytes();
    if bytes.len() > 24 {
        return None;
    }
    for (dst, &b) in buf.iter_mut().zip(bytes.iter()) {
        *dst = b.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

/// Pre-pass that handles comments, raw text elements (`<style>`, `<script>`),
/// RCDATA `<title>`, and stripped `<noscript>`/`<template>` subtrees before
/// handing the markup to `tl` (which does not treat `<style>`/`<script>` as
/// raw text and can misparse `>` or `<` inside them).
fn preprocess_html(input: &str) -> PreprocessedHtml {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut styles = Vec::new();
    let mut titles = Vec::new();
    let mut svgs = Vec::new();
    let mut open_stack: Vec<&str> = Vec::with_capacity(32);
    let mut lower_buf = [0u8; 24];
    let mut top_buf = [0u8; 24];
    let mut i = 0;

    while i < len {
        if bytes[i] == b'<' {
            // HTML comment: <!-- ... -->
            if bytes[i..].starts_with(b"<!--") {
                if let Some(rel_end) = find_bytes(&bytes[i + 4..], b"-->") {
                    i = i + 4 + rel_end + 3;
                } else {
                    i = len;
                }
                continue;
            }

            // Closing tag: </tag> — close unclosed descendants up to matching ancestor so `tl` stays balanced.
            if i + 1 < len && bytes[i + 1] == b'/' {
                if let Some((close_name, close_end)) = scan_close_tag(input, i) {
                    if let Some(pos) = open_stack
                        .iter()
                        .rposition(|t| t.eq_ignore_ascii_case(close_name))
                    {
                        while open_stack.len() > pos + 1 {
                            let unclosed = open_stack.pop().unwrap();
                            out.push_str("</");
                            out.push_str(unclosed);
                            out.push('>');
                        }
                        open_stack.pop();
                        out.push_str(&input[i..close_end]);
                    }
                    // Drop unmatched stray closing tags.
                    i = close_end;
                    continue;
                }
            }

            // Opening tag check for raw/special elements & HTML5 implicit-close balancing.
            if let Some((tag_name, tag_end, self_closing)) = scan_open_tag(input, i) {
                let first_b = tag_name.as_bytes().first().copied().unwrap_or(0);
                match first_b {
                    b's' | b'S' => {
                        if tag_name.eq_ignore_ascii_case("style") {
                            if self_closing {
                                i = tag_end;
                                continue;
                            }
                            let (content, next_i) = scan_until_close_tag(input, tag_end, "style");
                            let idx = styles.len();
                            styles.push(content.to_string());
                            let _ = write!(out, "<style data-lp-style=\"{idx}\"></style>");
                            i = next_i;
                            continue;
                        }
                        if tag_name.eq_ignore_ascii_case("script") {
                            if self_closing {
                                i = tag_end;
                                continue;
                            }
                            let (_content, next_i) = scan_until_close_tag(input, tag_end, "script");
                            i = next_i;
                            continue;
                        }
                        if tag_name.eq_ignore_ascii_case("svg") {
                            let svg_end = if self_closing {
                                tag_end
                            } else {
                                skip_nested_element(input, tag_end, "svg")
                            };
                            let idx = svgs.len();
                            svgs.push(input[i..svg_end].to_string());
                            let attrs_start = i + 1 + tag_name.len();
                            let mut attrs_end = tag_end - 1;
                            if self_closing {
                                while attrs_end > attrs_start
                                    && bytes[attrs_end - 1].is_ascii_whitespace()
                                {
                                    attrs_end -= 1;
                                }
                                if attrs_end > attrs_start && bytes[attrs_end - 1] == b'/' {
                                    attrs_end -= 1;
                                }
                            }
                            let _ = write!(
                                out,
                                "<svg data-lp-svg=\"{idx}\"{}></svg>",
                                &input[attrs_start..attrs_end]
                            );
                            i = svg_end;
                            continue;
                        }
                    }
                    b't' | b'T' => {
                        if tag_name.eq_ignore_ascii_case("title") {
                            if self_closing {
                                i = tag_end;
                                continue;
                            }
                            let (content, next_i) = scan_until_close_tag(input, tag_end, "title");
                            let idx = titles.len();
                            titles.push(content.to_string());
                            let _ = write!(out, "<title data-lp-title=\"{idx}\"></title>");
                            i = next_i;
                            continue;
                        }
                        if tag_name.eq_ignore_ascii_case("template") {
                            if self_closing {
                                i = tag_end;
                                continue;
                            }
                            i = skip_nested_element(input, tag_end, "template");
                            continue;
                        }
                    }
                    b'n' | b'N' => {
                        if tag_name.eq_ignore_ascii_case("noscript") {
                            if self_closing {
                                i = tag_end;
                                continue;
                            }
                            i = skip_nested_element(input, tag_end, "noscript");
                            continue;
                        }
                    }
                    b'!' => {
                        // Skip <!DOCTYPE ...> declarations cleanly so they don't appear as text nodes.
                        if tag_name.eq_ignore_ascii_case("!doctype") {
                            i = tag_end;
                            continue;
                        }
                    }
                    _ => {}
                }

                let lower_opt = lower_tag_stack(tag_name, &mut lower_buf);
                if let Some(lower) = lower_opt {
                    while let Some(&top) = open_stack.last() {
                        let closes = lower_tag_stack(top, &mut top_buf)
                            .is_some_and(|top_low| is_implicit_closer(top_low, lower));
                        if closes {
                            let closed = open_stack.pop().unwrap();
                            out.push_str("</");
                            out.push_str(closed);
                            out.push('>');
                        } else {
                            break;
                        }
                    }
                }
                if first_b.is_ascii_alphabetic() {
                    push_open_tag(&mut out, &input[i..tag_end], tag_name.len(), self_closing);
                } else {
                    out.push_str(&input[i..tag_end]);
                }
                let is_void = lower_opt.is_some_and(is_void_tag);
                if !self_closing && !is_void && first_b != b'!' && first_b != b'?' {
                    open_stack.push(tag_name);
                }
                i = tag_end;
                continue;
            }
        }

        // Copy until the next '<' (or end of string) as a single UTF-8 slice.
        let next_lt = input[i..].find('<').map_or(len, |off| {
            if off == 0 {
                // Single literal '<' that didn't match a comment or open tag.
                let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
                i + ch_len
            } else {
                i + off
            }
        });
        out.push_str(&input[i..next_lt]);
        i = next_lt;
    }

    while let Some(unclosed) = open_stack.pop() {
        out.push_str("</");
        out.push_str(unclosed);
        out.push('>');
    }

    PreprocessedHtml {
        html: out,
        styles,
        titles,
        svgs,
    }
}

/// Copies an opening tag with every attribute written as `name="value"`. `tl` drops the first
/// letter of an attribute that follows one without a value (`<td nowrap class="x">`), and ends an
/// unquoted value at `/` (`<img src=img/logo.png>`). In a tag that `scan_open_tag` found
/// self-closing, the final `/` closes the tag and is not part of a value (`<img width=40/>`).
fn push_open_tag(out: &mut String, tag: &str, name_len: usize, self_closing: bool) {
    let bytes = tag.as_bytes();
    let plain = |b: u8| !b.is_ascii_whitespace() && !matches!(b, b'=' | b'>' | b'/' | b'"' | b'\'');
    let mut k = 1 + name_len;
    out.push_str(&tag[..k]);
    loop {
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= bytes.len() || bytes[k] == b'>' {
            break;
        }
        if bytes[k] == b'/' {
            let mut end = k + 1;
            while end < bytes.len() && bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            if end >= bytes.len() || bytes[end] == b'>' {
                break;
            }
            k += 1;
            continue;
        }
        let name_start = k;
        k += 1;
        while k < bytes.len() && plain(bytes[k]) {
            k += 1;
        }
        let name = &tag[name_start..k];
        let mut v = k;
        while v < bytes.len() && bytes[v].is_ascii_whitespace() {
            v += 1;
        }
        out.push(' ');
        out.push_str(name);
        if v >= bytes.len() || bytes[v] != b'=' {
            out.push_str("=\"\"");
            continue;
        }
        v += 1;
        while v < bytes.len() && bytes[v].is_ascii_whitespace() {
            v += 1;
        }
        out.push('=');
        if v < bytes.len() && matches!(bytes[v], b'"' | b'\'') {
            let quote = bytes[v];
            let end = tag[v + 1..].find(quote as char).map_or(bytes.len(), |e| v + 1 + e + 1);
            out.push_str(&tag[v..end.min(bytes.len())]);
            k = end;
        } else {
            let mut end = v;
            while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b'>' {
                end += 1;
            }
            if self_closing && end > v && bytes[end - 1] == b'/' && tag[end..].trim() == ">" {
                end -= 1;
            }
            out.push('"');
            out.push_str(&tag[v..end].replace('"', "&quot;"));
            out.push('"');
            k = end;
        }
    }
    out.push_str(&tag[k.min(bytes.len())..]);
}

fn scan_close_tag(input: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    if start + 2 >= bytes.len() || bytes[start] != b'<' || bytes[start + 1] != b'/' {
        return None;
    }
    let name_start = start + 2;
    let mut j = name_start;
    while j < bytes.len()
        && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b':' || bytes[j] == b'_')
    {
        j += 1;
    }
    if j == name_start {
        return None;
    }
    let name = &input[name_start..j];
    while j < bytes.len() && bytes[j] != b'>' {
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'>' {
        Some((name, j + 1))
    } else {
        None
    }
}

/// Scans an opening tag starting at `start` (which must point to `<`).
/// Returns `(tag_name, index_after_gt, self_closing)`.
fn scan_open_tag(input: &str, start: usize) -> Option<(&str, usize, bool)> {
    let bytes = input.as_bytes();
    if start >= bytes.len() || bytes[start] != b'<' {
        return None;
    }
    let name_start = start + 1;
    if name_start >= bytes.len() {
        return None;
    }
    let first = bytes[name_start];
    if first == b'/' || first == b'?' {
        return None;
    }
    if !(first.is_ascii_alphabetic() || first == b'!') {
        return None;
    }

    let mut j = name_start + 1;
    while j < bytes.len() {
        let b = bytes[j];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':' {
            j += 1;
        } else {
            break;
        }
    }
    let name = &input[name_start..j];

    // Scan attributes respecting single/double quotes.
    let mut quote: Option<u8> = None;
    let mut k = j;
    while k < bytes.len() {
        let b = bytes[k];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            k += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                k += 1;
            }
            b'>' => {
                let mut prev = k;
                while prev > j && bytes[prev - 1].is_ascii_whitespace() {
                    prev -= 1;
                }
                let self_closing = prev > j && bytes[prev - 1] == b'/';
                return Some((name, k + 1, self_closing));
            }
            _ => k += 1,
        }
    }

    None
}

/// Scans forward from `start` until a matching closing tag `</tag_name...>` is found.
/// Returns `(raw_inner_content, index_after_closing_tag)`.
fn scan_until_close_tag<'a>(input: &'a str, start: usize, tag_name: &str) -> (&'a str, usize) {
    let bytes = input.as_bytes();
    let target = tag_name.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'<' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let name_start = i + 2;
            let name_end = name_start + target.len();
            if name_end <= bytes.len() && bytes[name_start..name_end].eq_ignore_ascii_case(target) {
                let mut j = name_end;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'>' {
                    return (&input[start..i], j + 1);
                }
            }
        }
        i += 1;
    }
    (&input[start..], bytes.len())
}

/// Skips the body of an element that may contain nested tags of the same name
/// (such as `<noscript>` or `<template>`).
fn skip_nested_element(input: &str, start: usize, tag_name: &str) -> usize {
    let bytes = input.as_bytes();
    let target = tag_name.as_bytes();
    let mut depth: usize = 1;
    let mut i = start;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if bytes[i..].starts_with(b"<!--") {
                if let Some(rel_end) = find_bytes(&bytes[i + 4..], b"-->") {
                    i = i + 4 + rel_end + 3;
                    continue;
                } else {
                    return bytes.len();
                }
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                let name_start = i + 2;
                let name_end = name_start + target.len();
                if name_end <= bytes.len()
                    && bytes[name_start..name_end].eq_ignore_ascii_case(target)
                {
                    let mut j = name_end;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && bytes[j] == b'>' {
                        depth -= 1;
                        i = j + 1;
                        if depth == 0 {
                            return i;
                        }
                        continue;
                    }
                }
            } else if let Some((open_name, tag_end, self_closing)) = scan_open_tag(input, i) {
                if open_name.eq_ignore_ascii_case(tag_name) && !self_closing {
                    depth += 1;
                }
                i = tag_end;
                continue;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "command"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn convert_tl_handle(
    handle: tl::NodeHandle,
    parser: &Parser<'_>,
    state: &mut BuildState,
    depth: usize,
    out: &mut Vec<DomNode>,
) {
    if depth >= MAX_DOM_DEPTH {
        return;
    }
    let Some(node) = handle.get(parser) else {
        return;
    };

    match node {
        Node::Comment(_) => {}
        Node::Raw(bytes) => {
            let raw = bytes.as_utf8_str();
            if raw.is_empty() {
                return;
            }
            if is_doctype_text(&raw) {
                return;
            }
            let decoded = decode_html_entities(&raw);
            if !decoded.is_empty() {
                out.push(DomNode {
                    kind: DomNodeKind::Text(decoded),
                    children: Vec::new(),
                });
            }
        }
        Node::Tag(tag) => {
            let tag_name = tag.name().as_utf8_str().to_ascii_lowercase();

            // Skip declarations like <!doctype>.
            if tag_name.starts_with('!') || tag_name.starts_with('?') {
                return;
            }

            // Collect raw <style> contents in exact document order.
            if tag_name == "style" {
                let mut found_placeholder = false;
                for (k, v) in tag.attributes().iter() {
                    if k.eq_ignore_ascii_case("data-lp-style") {
                        if let Some(idx_str) = v {
                            if let Ok(idx) = idx_str.parse::<usize>() {
                                if let Some(css) = state.extracted_styles.get(idx) {
                                    state.styles.push(css.clone());
                                    found_placeholder = true;
                                }
                            }
                        }
                    }
                }
                if !found_placeholder {
                    let inner = tag.inner_html(parser);
                    if !inner.is_empty() {
                        state.styles.push(inner);
                    }
                }
                return;
            }

            // Collect decoded <title>.
            if tag_name == "title" {
                if state.title.is_empty() {
                    let mut raw_title = None;
                    for (k, v) in tag.attributes().iter() {
                        if k.eq_ignore_ascii_case("data-lp-title") {
                            if let Some(idx_str) = v {
                                if let Ok(idx) = idx_str.parse::<usize>() {
                                    raw_title = state.extracted_titles.get(idx).cloned();
                                }
                            }
                        }
                    }
                    let text = raw_title.unwrap_or_else(|| tag.inner_text(parser).into_owned());
                    let decoded = decode_html_entities(&text);
                    state.title = collapse_ascii_whitespace(&decoded);
                }
                return;
            }

            // Ignore <script>, <noscript>, <template>.
            if matches!(tag_name.as_str(), "script" | "noscript" | "template") {
                return;
            }

            // Build attributes, id, classes.
            let mut id: Option<String> = None;
            let mut classes: Vec<String> = Vec::new();
            let mut class_attr = ClassAttr::None;
            let mut attrs: Vec<(String, String)> = Vec::new();
            let mut svg_xml: Option<String> = None;

            let tag_attrs = tag.attributes();
            if let Some(raw_id) = tag_attrs.id() {
                let val = decode_html_entities(&raw_id.as_utf8_str());
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    id = Some(trimmed.to_string());
                } else {
                    attrs.push(("id".to_string(), val));
                }
            }
            if let Some(raw_cls) = tag_attrs.class() {
                let val = decode_html_entities(&raw_cls.as_utf8_str());
                for cls in val.split_ascii_whitespace() {
                    if !cls.is_empty() {
                        classes.push(cls.to_string());
                    }
                }
                class_attr = if classes.len() == 1 && val == classes[0] {
                    ClassAttr::Single
                } else {
                    ClassAttr::Raw(val)
                };
            }
            let raw_map = tag_attrs.unstable_raw();
            if raw_map.len() > 0 {
                for (k, v) in raw_map.iter() {
                    let k_str = k.as_utf8_str();
                    let val = match v {
                        Some(raw_v) => decode_html_entities(&raw_v.as_utf8_str()),
                        None => String::new(),
                    };
                    if k_str.eq_ignore_ascii_case("id") {
                        let trimmed = val.trim();
                        if !trimmed.is_empty() {
                            id = Some(trimmed.to_string());
                        } else if !attrs.iter().any(|(ek, _)| ek == "id") {
                            attrs.push(("id".to_string(), val));
                        }
                        continue;
                    }
                    if k_str.eq_ignore_ascii_case("class") {
                        for cls in val.split_ascii_whitespace() {
                            if !cls.is_empty() {
                                classes.push(cls.to_string());
                            }
                        }
                        if matches!(class_attr, ClassAttr::None) {
                            class_attr = if classes.len() == 1 && val == classes[0] {
                                ClassAttr::Single
                            } else {
                                ClassAttr::Raw(val)
                            };
                        }
                        continue;
                    }
                    if tag_name == "svg" && k_str.eq_ignore_ascii_case("data-lp-svg") {
                        if let Ok(idx) = val.trim().parse::<usize>() {
                            svg_xml = state.extracted_svgs.get(idx).cloned();
                        }
                        continue;
                    }
                    let key = k_str.to_ascii_lowercase();
                    // Avoid duplicate keys if malformed HTML repeats an attribute.
                    if !attrs.iter().any(|(ek, _)| ek == &key) {
                        attrs.push((key, val));
                    }
                }
            }

            // Capture <html lang="..."> and <html dir="...">
            if tag_name == "html" {
                if state.lang.is_empty() {
                    if let Some((_, lang_val)) = attrs.iter().find(|(k, _)| k == "lang") {
                        let trimmed = lang_val.trim();
                        if !trimmed.is_empty() {
                            state.lang = trimmed.to_string();
                        }
                    }
                }
                if state.html_dir.is_none() {
                    if let Some((_, dir_val)) = attrs.iter().find(|(k, _)| k == "dir") {
                        let trimmed = dir_val.trim();
                        if !trimmed.is_empty() {
                            state.html_dir = Some(trimmed.to_string());
                        }
                    }
                }
            }

            let void = is_void_tag(&tag_name);
            let element = ElementData {
                tag: tag_name,
                id,
                classes,
                class_attr,
                attrs,
                svg_xml,
            };
            if element.tag == "html" && state.html_element.is_none() {
                state.html_element = Some(element.clone());
            }

            let tag_children = tag.children();
            let raw_children = tag_children.top();
            let mut children = Vec::with_capacity(raw_children.len());
            for child_handle in raw_children.iter() {
                convert_tl_handle(*child_handle, parser, state, depth + 1, &mut children);
            }

            if void {
                // Hoist any children that `tl` nested inside a void element out as siblings.
                out.push(DomNode {
                    kind: DomNodeKind::Element(element),
                    children: Vec::new(),
                });
                out.extend(children);
            } else {
                out.push(DomNode {
                    kind: DomNodeKind::Element(element),
                    children,
                });
            }
        }
    }
}

/// Normalizes implicitly-closed HTML5 elements (`<p>`, `<li>`, `<tr>`, `<td>`,
/// `<th>`, `<thead>`, `<tbody>`, `<tfoot>`, `<dt>`, `<dd>`, `<option>`, etc.)
/// that `tl` may nest inside one another in a single O(N) pass.
fn normalize_siblings(nodes: &mut Vec<DomNode>) {
    let mut any_hoist = false;
    for node in nodes.iter_mut() {
        match &mut node.kind {
            DomNodeKind::Element(_) => {
                normalize_siblings(&mut node.children);
                if !any_hoist {
                    if let DomNodeKind::Element(ref el) = node.kind {
                        let tag = el.tag.as_str();
                        if node.children.iter().any(|child| {
                            matches!(
                                &child.kind,
                                DomNodeKind::Element(c_el) if is_implicit_closer(tag, &c_el.tag)
                            )
                        }) {
                            any_hoist = true;
                        }
                    }
                }
            }
            DomNodeKind::Text(_) => {
                node.children.clear();
            }
        }
    }
    if !any_hoist {
        return;
    }

    let old = std::mem::take(nodes);
    let mut out = Vec::with_capacity(old.len());
    for mut node in old {
        if let DomNodeKind::Element(ref el) = node.kind {
            let tag = el.tag.as_str();
            if let Some(split_idx) = node.children.iter().position(|child| {
                matches!(
                    &child.kind,
                    DomNodeKind::Element(c_el) if is_implicit_closer(tag, &c_el.tag)
                )
            }) {
                let hoisted = node.children.split_off(split_idx);
                out.push(node);
                out.extend(hoisted);
                continue;
            }
        }
        out.push(node);
    }
    *nodes = out;
}

fn is_implicit_closer(open_tag: &str, next_tag: &str) -> bool {
    match open_tag {
        "p" => matches!(
            next_tag,
            "p" | "address"
                | "article"
                | "aside"
                | "blockquote"
                | "details"
                | "dialog"
                | "div"
                | "dl"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hgroup"
                | "hr"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "pre"
                | "section"
                | "table"
                | "ul"
        ),
        "li" => next_tag == "li",
        "dt" | "dd" => matches!(next_tag, "dt" | "dd"),
        "option" => matches!(next_tag, "option" | "optgroup"),
        "optgroup" => next_tag == "optgroup",
        "td" | "th" => matches!(next_tag, "td" | "th" | "tr" | "thead" | "tbody" | "tfoot"),
        "tr" => matches!(next_tag, "tr" | "thead" | "tbody" | "tfoot"),
        "thead" | "tbody" | "tfoot" => matches!(next_tag, "thead" | "tbody" | "tfoot"),
        "colgroup" => matches!(next_tag, "colgroup" | "thead" | "tbody" | "tfoot" | "tr"),
        _ => false,
    }
}

fn collapse_ascii_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'&' {
            if let Some(consumed) = decode_entity_into(&input[i..], &mut out) {
                i += consumed;
                continue;
            }
            out.push('&');
            i += 1;
            continue;
        }

        let next_amp = input[i..].find('&').map_or(len, |off| i + off);
        out.push_str(&input[i..next_amp]);
        i = next_amp;
    }

    out
}

fn decode_entity_into(s: &str, out: &mut String) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'&') {
        return None;
    }
    // Look ahead up to 16 bytes for ';' to keep scanning O(1).
    let max_look = bytes.len().min(16);
    let semi_pos = bytes[1..max_look].iter().position(|&b| b == b';')? + 1;
    let body = &s[1..semi_pos];
    if body.is_empty() {
        return None;
    }

    let consumed = semi_pos + 1;

    if let Some(num) = body.strip_prefix('#') {
        let code_opt = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()
        } else {
            if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            num.parse::<u32>().ok()
        };
        let ch = code_opt
            .and_then(|c| if c == 0 { None } else { char::from_u32(c) })
            .unwrap_or('\u{FFFD}');
        let mut utf8_buf = [0u8; 4];
        out.push_str(ch.encode_utf8(&mut utf8_buf));
        return Some(consumed);
    }

    let replacement = lookup_named_entity(body)?;
    out.push_str(replacement);
    Some(consumed)
}

// Sorted by entity name (ASCII byte order) for compact binary search.
const NAMED_ENTITIES: &[(&str, &str)] = &[
    ("AElig", "\u{00C6}"),
    ("Aacute", "\u{00C1}"),
    ("Acirc", "\u{00C2}"),
    ("Agrave", "\u{00C0}"),
    ("Alpha", "\u{0391}"),
    ("Aring", "\u{00C5}"),
    ("Atilde", "\u{00C3}"),
    ("Auml", "\u{00C4}"),
    ("Beta", "\u{0392}"),
    ("Ccedil", "\u{00C7}"),
    ("Dagger", "\u{2021}"),
    ("Delta", "\u{0394}"),
    ("ETH", "\u{00D0}"),
    ("Eacute", "\u{00C9}"),
    ("Ecirc", "\u{00CA}"),
    ("Egrave", "\u{00C8}"),
    ("Euml", "\u{00CB}"),
    ("Gamma", "\u{0393}"),
    ("Iacute", "\u{00CD}"),
    ("Icirc", "\u{00CE}"),
    ("Igrave", "\u{00CC}"),
    ("Iuml", "\u{00CF}"),
    ("Lambda", "\u{039B}"),
    ("Ntilde", "\u{00D1}"),
    ("OElig", "\u{0152}"),
    ("Oacute", "\u{00D3}"),
    ("Ocirc", "\u{00D4}"),
    ("Ograve", "\u{00D2}"),
    ("Omega", "\u{03A9}"),
    ("Oslash", "\u{00D8}"),
    ("Otilde", "\u{00D5}"),
    ("Ouml", "\u{00D6}"),
    ("Phi", "\u{03A6}"),
    ("Pi", "\u{03A0}"),
    ("Prime", "\u{2033}"),
    ("Sigma", "\u{03A3}"),
    ("THORN", "\u{00DE}"),
    ("Theta", "\u{0398}"),
    ("Uacute", "\u{00DA}"),
    ("Ucirc", "\u{00DB}"),
    ("Ugrave", "\u{00D9}"),
    ("Uuml", "\u{00DC}"),
    ("Yacute", "\u{00DD}"),
    ("Yuml", "\u{0178}"),
    ("aacute", "\u{00E1}"),
    ("acirc", "\u{00E2}"),
    ("acute", "\u{00B4}"),
    ("aelig", "\u{00E6}"),
    ("agrave", "\u{00E0}"),
    ("alpha", "\u{03B1}"),
    ("amp", "&"),
    ("and", "\u{2227}"),
    ("apos", "'"),
    ("aring", "\u{00E5}"),
    ("asymp", "\u{2248}"),
    ("atilde", "\u{00E3}"),
    ("auml", "\u{00E4}"),
    ("bdquo", "\u{201E}"),
    ("beta", "\u{03B2}"),
    ("brvbar", "\u{00A6}"),
    ("bull", "\u{2022}"),
    ("cap", "\u{2229}"),
    ("ccedil", "\u{00E7}"),
    ("cedil", "\u{00B8}"),
    ("cent", "\u{00A2}"),
    ("check", "\u{2713}"),
    ("copy", "\u{00A9}"),
    ("cross", "\u{2717}"),
    ("cup", "\u{222A}"),
    ("curren", "\u{00A4}"),
    ("dagger", "\u{2020}"),
    ("darr", "\u{2193}"),
    ("deg", "\u{00B0}"),
    ("delta", "\u{03B4}"),
    ("divide", "\u{00F7}"),
    ("eacute", "\u{00E9}"),
    ("ecirc", "\u{00EA}"),
    ("egrave", "\u{00E8}"),
    ("empty", "\u{2205}"),
    ("emsp", "\u{2003}"),
    ("ensp", "\u{2002}"),
    ("epsilon", "\u{03B5}"),
    ("equiv", "\u{2261}"),
    ("eth", "\u{00F0}"),
    ("euml", "\u{00EB}"),
    ("euro", "\u{20AC}"),
    ("exist", "\u{2203}"),
    ("forall", "\u{2200}"),
    ("frac12", "\u{00BD}"),
    ("frac14", "\u{00BC}"),
    ("frac34", "\u{00BE}"),
    ("frasl", "\u{2044}"),
    ("gamma", "\u{03B3}"),
    ("ge", "\u{2265}"),
    ("gt", ">"),
    ("hArr", "\u{21D4}"),
    ("harr", "\u{2194}"),
    ("hellip", "\u{2026}"),
    ("iacute", "\u{00ED}"),
    ("icirc", "\u{00EE}"),
    ("iexcl", "\u{00A1}"),
    ("igrave", "\u{00EC}"),
    ("infin", "\u{221E}"),
    ("int", "\u{222B}"),
    ("iquest", "\u{00BF}"),
    ("isin", "\u{2208}"),
    ("iuml", "\u{00EF}"),
    ("lArr", "\u{21D0}"),
    ("lambda", "\u{03BB}"),
    ("laquo", "\u{00AB}"),
    ("larr", "\u{2190}"),
    ("ldquo", "\u{201C}"),
    ("le", "\u{2264}"),
    ("lrm", "\u{200E}"),
    ("lsaquo", "\u{2039}"),
    ("lsquo", "\u{2018}"),
    ("lt", "<"),
    ("macr", "\u{00AF}"),
    ("mdash", "\u{2014}"),
    ("micro", "\u{00B5}"),
    ("middot", "\u{00B7}"),
    ("minus", "\u{2212}"),
    ("mu", "\u{03BC}"),
    ("nabla", "\u{2207}"),
    ("nbsp", "\u{00A0}"),
    ("ndash", "\u{2013}"),
    ("ne", "\u{2260}"),
    ("not", "\u{00AC}"),
    ("notin", "\u{2209}"),
    ("ntilde", "\u{00F1}"),
    ("oacute", "\u{00F3}"),
    ("ocirc", "\u{00F4}"),
    ("oelig", "\u{0153}"),
    ("ograve", "\u{00F2}"),
    ("oline", "\u{203E}"),
    ("omega", "\u{03C9}"),
    ("or", "\u{2228}"),
    ("ordf", "\u{00AA}"),
    ("ordm", "\u{00BA}"),
    ("oslash", "\u{00F8}"),
    ("otilde", "\u{00F5}"),
    ("ouml", "\u{00F6}"),
    ("para", "\u{00B6}"),
    ("part", "\u{2202}"),
    ("permil", "\u{2030}"),
    ("phi", "\u{03C6}"),
    ("pi", "\u{03C0}"),
    ("plusmn", "\u{00B1}"),
    ("pound", "\u{00A3}"),
    ("prime", "\u{2032}"),
    ("prod", "\u{220F}"),
    ("quot", "\""),
    ("rArr", "\u{21D2}"),
    ("radic", "\u{221A}"),
    ("raquo", "\u{00BB}"),
    ("rarr", "\u{2192}"),
    ("rdquo", "\u{201D}"),
    ("reg", "\u{00AE}"),
    ("rlm", "\u{200F}"),
    ("rsaquo", "\u{203A}"),
    ("rsquo", "\u{2019}"),
    ("sbquo", "\u{201A}"),
    ("sect", "\u{00A7}"),
    ("shy", "\u{00AD}"),
    ("sigma", "\u{03C3}"),
    ("sub", "\u{2282}"),
    ("sum", "\u{2211}"),
    ("sup", "\u{2283}"),
    ("sup1", "\u{00B9}"),
    ("sup2", "\u{00B2}"),
    ("sup3", "\u{00B3}"),
    ("szlig", "\u{00DF}"),
    ("tau", "\u{03C4}"),
    ("theta", "\u{03B8}"),
    ("thinsp", "\u{2009}"),
    ("thorn", "\u{00FE}"),
    ("times", "\u{00D7}"),
    ("trade", "\u{2122}"),
    ("uacute", "\u{00FA}"),
    ("uarr", "\u{2191}"),
    ("ucirc", "\u{00FB}"),
    ("ugrave", "\u{00F9}"),
    ("uml", "\u{00A8}"),
    ("uuml", "\u{00FC}"),
    ("yacute", "\u{00FD}"),
    ("yen", "\u{00A5}"),
    ("yuml", "\u{00FF}"),
    ("zwj", "\u{200D}"),
    ("zwnj", "\u{200C}"),
    ("zwsp", "\u{200B}"),
];

fn lookup_named_entity(name: &str) -> Option<&'static str> {
    NAMED_ENTITIES
        .binary_search_by_key(&name, |&(k, _)| k)
        .ok()
        .map(|i| NAMED_ENTITIES[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elem(node: &DomNode) -> &ElementData {
        match &node.kind {
            DomNodeKind::Element(e) => e,
            DomNodeKind::Text(t) => panic!("Expected element, got text: {t:?}"),
        }
    }

    fn text_of(node: &DomNode) -> String {
        match &node.kind {
            DomNodeKind::Text(t) => t.clone(),
            DomNodeKind::Element(_) => node.children.iter().map(text_of).collect(),
        }
    }

    #[test]
    fn decodes_named_and_numeric_entities() {
        assert_eq!(
            decode_html_entities("&lt;div&gt; &amp; &quot;hi&quot; &apos;ok&apos;"),
            "<div> & \"hi\" 'ok'"
        );
        assert_eq!(
            decode_html_entities("A&nbsp;B &mdash; C &ndash; D &hellip;"),
            "A\u{00A0}B \u{2014} C \u{2013} D \u{2026}"
        );
        assert_eq!(
            decode_html_entities(
                "&copy;&reg;&trade;&euro;&pound;&yen;&cent;&bull;&middot;&times;&divide;&plusmn;&deg;"
            ),
            "\u{00A9}\u{00AE}\u{2122}\u{20AC}\u{00A3}\u{00A5}\u{00A2}\u{2022}\u{00B7}\u{00D7}\u{00F7}\u{00B1}\u{00B0}"
        );
        assert_eq!(
            decode_html_entities(
                "&laquo;&raquo;&lsquo;&rsquo;&ldquo;&rdquo;&larr;&rarr;&uarr;&darr;&check;&cross;&sect;&para;&frac12;&frac14;&frac34;"
            ),
            "\u{00AB}\u{00BB}\u{2018}\u{2019}\u{201C}\u{201D}\u{2190}\u{2192}\u{2191}\u{2193}\u{2713}\u{2717}\u{00A7}\u{00B6}\u{00BD}\u{00BC}\u{00BE}"
        );
        assert_eq!(decode_html_entities("&#65;&#x42;&#X63;"), "ABc");
        assert_eq!(decode_html_entities("A & B &unknown; &amp;lt;"), "A & B &unknown; &lt;");
        assert_eq!(decode_html_entities("&#0;"), "\u{FFFD}");
    }

    #[test]
    fn parses_full_document_with_styles_title_and_lang() {
        let html = r#"<!DOCTYPE html>
<html lang="en-US">
<head>
  <meta charset="utf-8">
  <title>Invoice &amp; Receipt</title>
  <style>div > p { color: red; } /* <b>comment</b> */</style>
  <script>if (a < b) { console.log("<style>nope</style>"); }</script>
  <noscript><style>.nope { color: blue; }</style></noscript>
</head>
<body id="main" class="pdf doc" style="margin: 0">
  <style>.inside { font-weight: bold; }</style>
  <h1>Hello</h1>
  <!-- ignore me -->
  <template><p>hidden</p><style>.tmpl { color: green; }</style></template>
</body>
</html>"#;

        let doc = parse_html(html);
        assert_eq!(doc.lang, "en-US");
        assert_eq!(doc.title, "Invoice & Receipt");
        assert_eq!(doc.styles.len(), 2);
        assert!(doc.styles[0].contains("div > p { color: red; }"));
        assert!(doc.styles[1].contains(".inside"));

        let body_el = elem(&doc.body);
        assert_eq!(body_el.tag, "body");
        assert_eq!(body_el.id.as_deref(), Some("main"));
        assert!(body_el.has_class("pdf"));
        assert!(body_el.has_class("doc"));
        assert_eq!(body_el.attr("style"), Some("margin: 0"));

        let tags: Vec<&str> = doc
            .body
            .children
            .iter()
            .filter_map(|n| match &n.kind {
                DomNodeKind::Element(e) => Some(e.tag.as_str()),
                DomNodeKind::Text(_) => None,
            })
            .collect();
        assert_eq!(tags, vec!["h1"]);
    }

    #[test]
    fn parses_fragment_without_body() {
        let html = r#"<style>p { color: blue; }</style><div class="box"><p>Hello</p></div>"#;
        let doc = parse_html(html);
        assert_eq!(doc.styles, vec!["p { color: blue; }"]);
        let body = elem(&doc.body);
        assert_eq!(body.tag, "body");
        assert_eq!(doc.body.children.len(), 1);
        assert_eq!(elem(&doc.body.children[0]).tag, "div");
        assert_eq!(text_of(&doc.body.children[0]), "Hello");
    }

    #[test]
    fn hoists_children_out_of_void_elements() {
        let html = r#"<div><img src="a.png" alt="A"><br><hr><span>after</span></div>"#;
        let doc = parse_html(html);
        let div = &doc.body.children[0];
        let child_tags: Vec<&str> = div
            .children
            .iter()
            .filter_map(|n| match &n.kind {
                DomNodeKind::Element(e) => Some(e.tag.as_str()),
                DomNodeKind::Text(_) => None,
            })
            .collect();
        assert_eq!(child_tags, vec!["img", "br", "hr", "span"]);
        for c in &div.children[..3] {
            assert!(c.children.is_empty());
        }
        assert_eq!(elem(&div.children[0]).attr("src"), Some("a.png"));
        assert_eq!(elem(&div.children[0]).attr("alt"), Some("A"));
    }

    #[test]
    fn handles_unclosed_paragraphs_lists_and_tables() {
        let html = r##"
<p>First<p>Second<div>Third</div>
<ul><li>One<li>Two<ul><li>Nested</ul><li>Three</ul>
<table border="1" cellpadding="4" cellspacing="0">
  <tr><th align="left">A<th>B
  <tr><td colspan="2" bgcolor="#eee">Cell
  <tr><td>C<td>D
</table>
"##;
        let doc = parse_html(html);
        let top_tags: Vec<&str> = doc
            .body
            .children
            .iter()
            .filter_map(|n| match &n.kind {
                DomNodeKind::Element(e) => Some(e.tag.as_str()),
                DomNodeKind::Text(_) => None,
            })
            .collect();
        assert_eq!(top_tags, vec!["p", "p", "div", "ul", "table"]);

        let ul = doc
            .body
            .children
            .iter()
            .find(|n| matches!(&n.kind, DomNodeKind::Element(e) if e.tag == "ul"))
            .unwrap();
        let li_nodes: Vec<&DomNode> = ul
            .children
            .iter()
            .filter(|n| matches!(&n.kind, DomNodeKind::Element(e) if e.tag == "li"))
            .collect();
        assert_eq!(li_nodes.len(), 3);
        assert!(li_nodes[1]
            .children
            .iter()
            .any(|n| matches!(&n.kind, DomNodeKind::Element(e) if e.tag == "ul")));

        let table = doc
            .body
            .children
            .iter()
            .find(|n| matches!(&n.kind, DomNodeKind::Element(e) if e.tag == "table"))
            .unwrap();
        assert_eq!(elem(table).attr("border"), Some("1"));
        assert_eq!(elem(table).attr("cellpadding"), Some("4"));
        assert_eq!(elem(table).attr("cellspacing"), Some("0"));
        let trs: Vec<&DomNode> = table
            .children
            .iter()
            .filter(|n| matches!(&n.kind, DomNodeKind::Element(e) if e.tag == "tr"))
            .collect();
        assert_eq!(trs.len(), 3);
        let first_row_cells: Vec<&str> = trs[0]
            .children
            .iter()
            .filter_map(|n| match &n.kind {
                DomNodeKind::Element(e) => Some(e.tag.as_str()),
                DomNodeKind::Text(_) => None,
            })
            .collect();
        assert_eq!(first_row_cells, vec!["th", "th"]);
        assert_eq!(elem(&trs[1].children[0]).attr("colspan"), Some("2"));
        assert_eq!(elem(&trs[1].children[0]).attr("bgcolor"), Some("#eee"));
    }

    #[test]
    fn preserves_nested_tables_and_inline_whitespace() {
        let html = r#"<table><tr><td><table><tr><td>Inner</td></tr></table></td></tr></table><p><b>Hi</b> <i>there</i></p>"#;
        let doc = parse_html(html);
        let outer_table = &doc.body.children[0];
        let outer_tr = &outer_table.children[0];
        let outer_td = &outer_tr.children[0];
        assert_eq!(elem(&outer_td.children[0]).tag, "table");
        assert_eq!(text_of(&doc.body.children[1]), "Hi there");
    }

    #[test]
    fn handles_uppercase_tags_and_boolean_attrs() {
        let html = r#"<HTML LANG="pt-BR"><BODY><DIV ID="x" CLASS="a b" DISABLED>Hi</DIV></BODY></HTML>"#;
        let doc = parse_html(html);
        assert_eq!(doc.lang, "pt-BR");
        let div = &doc.body.children[0];
        let el = elem(div);
        assert_eq!(el.tag, "div");
        assert_eq!(el.id.as_deref(), Some("x"));
        assert_eq!(el.classes, vec!["a", "b"]);
        assert_eq!(el.attr("disabled"), Some(""));
    }

    #[test]
    fn preserves_inline_svg_raw_xml_and_outer_attributes() {
        let html = r##"<div class="wrap"><svg id="logo" class="icon main" width="48" height="24" viewBox="0 0 48 24" style="color: #2563eb;"><defs><linearGradient id="g"><stop offset="0%" stop-color="#fff"/></linearGradient></defs><path d="M0 0L48 24" /><svg x="2" y="2"><rect width="4" height="4"/></svg></svg><p>After</p></div>"##;
        let doc = parse_html(html);
        let div = &doc.body.children[0];
        let svg_node = &div.children[0];
        let el = elem(svg_node);
        assert_eq!(el.tag, "svg");
        assert_eq!(el.id.as_deref(), Some("logo"));
        assert_eq!(el.classes, vec!["icon", "main"]);
        assert_eq!(el.attr("width"), Some("48"));
        assert_eq!(el.attr("height"), Some("24"));
        assert_eq!(el.attr("style"), Some("color: #2563eb;"));
        let raw = el.svg_xml.as_deref().expect("svg_xml preserved");
        assert!(raw.contains("viewBox=\"0 0 48 24\""));
        assert!(raw.contains("<linearGradient id=\"g\">"));
        assert!(raw.contains("<path d=\"M0 0L48 24\" />"));
        assert!(raw.contains("<svg x=\"2\" y=\"2\"><rect width=\"4\" height=\"4\"/></svg>"));
        assert_eq!(elem(&div.children[1]).tag, "p");
        assert_eq!(text_of(&div.children[1]), "After");
    }

    #[test]
    fn named_entities_table_is_sorted_and_decodes_extended_html5_entities() {
        for w in NAMED_ENTITIES.windows(2) {
            assert!(
                w[0].0 < w[1].0,
                "NAMED_ENTITIES must be strictly sorted: {:?} >= {:?}",
                w[0].0,
                w[1].0
            );
        }
        assert_eq!(
            decode_html_entities("Caf&eacute; Espa&ntilde;a &uuml;ber fa&ccedil;ade stra&szlig;e"),
            "Caf\u{00E9} Espa\u{00F1}a \u{00FC}ber fa\u{00E7}ade stra\u{00DF}e"
        );
        assert_eq!(
            decode_html_entities("a &le; b &ge; c &ne; d, x&sup2; &micro;m &lrm;&rlm;"),
            "a \u{2264} b \u{2265} c \u{2260} d, x\u{00B2} \u{00B5}m \u{200E}\u{200F}"
        );
    }

    #[test]
    fn attributes_after_one_without_a_value_keep_their_name() {
        let html = r#"<table><tr><td nowrap class="num" align=right>1</td></tr></table>
            <input disabled value="x" type=checkbox checked><img src=img/logo.png width=40/>
            <a href=/terms/>x</a>
            <ol reversed start="10"><li value=3>a</li></ol><br/><p a='x"y' b = "1">q</p>"#;
        let doc = parse_html(html);
        let mut found: Vec<(String, Vec<(String, String)>, Vec<String>)> = Vec::new();
        fn walk(n: &DomNode, out: &mut Vec<(String, Vec<(String, String)>, Vec<String>)>) {
            if let DomNodeKind::Element(e) = &n.kind {
                out.push((e.tag.clone(), e.attrs.clone(), e.classes.clone()));
            }
            for c in &n.children {
                walk(c, out);
            }
        }
        walk(&doc.body, &mut found);
        let get = |tag: &str| found.iter().find(|f| f.0 == tag).unwrap();
        let attrs = |tag: &str| -> Vec<(&str, &str)> {
            let mut a: Vec<_> = get(tag).1.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            a.sort();
            a
        };
        assert_eq!(attrs("td"), [("align", "right"), ("nowrap", "")]);
        assert_eq!(get("td").2, ["num"]);
        let input = [("checked", ""), ("disabled", ""), ("type", "checkbox"), ("value", "x")];
        assert_eq!(attrs("input"), input);
        assert_eq!(attrs("img"), [("src", "img/logo.png"), ("width", "40")]);
        assert_eq!(attrs("a"), [("href", "/terms")]);
        assert_eq!(attrs("ol"), [("reversed", ""), ("start", "10")]);
        assert_eq!(attrs("li"), [("value", "3")]);
        assert_eq!(attrs("p"), [("a", "x\"y"), ("b", "1")]);
    }
}
