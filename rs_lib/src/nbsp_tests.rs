//! Issue #18: only CSS document white space collapses; U+00A0 and other Unicode spaces are content.

use std::collections::HashMap;

use crate::css::{compute_styles, StyleContext};
use crate::fonts::FontRegistry;
use crate::html::parse_html;
use crate::layout::{compute_layout, BoxContent, FormControl, LaidOutBox};

const PAGE_W: f32 = 600.0;

fn layout(html: &str) -> LaidOutBox {
    let ctx = StyleContext {
        media_type: "print".to_string(),
        media_features: Vec::new(),
        viewport_width_px: PAGE_W,
        viewport_height_px: 800.0,
    };
    let doc = parse_html(html);
    let styled = compute_styles(&doc.body, &[], &ctx);
    compute_layout(&styled.root, PAGE_W, &FontRegistry::new(), &HashMap::new(), "en").root
}

fn find_all<'a>(b: &'a LaidOutBox, tag: &str, out: &mut Vec<&'a LaidOutBox>) {
    if b.tag == tag {
        out.push(b);
    }
    for ch in &b.children {
        find_all(ch, tag, out);
    }
}

fn boxes<'a>(root: &'a LaidOutBox, tag: &str) -> Vec<&'a LaidOutBox> {
    let mut out = Vec::new();
    find_all(root, tag, &mut out);
    out
}

fn height_of(html: &str, tag: &str) -> f32 {
    let root = layout(html);
    let found = boxes(&root, tag);
    assert!(!found.is_empty(), "no <{tag}> box for {html:?}");
    found[0].height
}

/// Visible text of every wrapped line of the first box with `tag`.
fn lines_of(html: &str, tag: &str) -> Vec<String> {
    let root = layout(html);
    let found = boxes(&root, tag);
    let BoxContent::InlineText(inline) = &found[0].content else {
        panic!("<{tag}> is not an inline leaf for {html:?}");
    };
    inline
        .lines
        .iter()
        .map(|l| l.runs.iter().map(|r| r.text.as_str()).collect())
        .collect()
}

fn assert_close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.5, "{what}: {a} vs {b}");
}

#[test]
fn unicode_space_paragraph_is_one_line_tall() {
    let one_line = height_of("<p style='margin:0'>X</p>", "p");
    assert!(one_line > 10.0);
    for html in [
        "<p style='margin:0'>&nbsp;</p>",
        "<p style='margin:0'> &nbsp; </p>",
        "<p style='margin:0'><span>&nbsp;</span></p>",
        "<p style='margin:0'>&emsp;</p>",
        "<p style='margin:0'>&#12288;</p>",
    ] {
        assert_close(height_of(html, "p"), one_line, html);
    }
}

#[test]
fn collapsible_whitespace_paragraph_stays_empty() {
    for html in [
        "<p style='margin:0'></p>",
        "<p style='margin:0'> </p>",
        "<p style='margin:0'>\n\t \r\n</p>",
        "<p style='margin:0'>&#12;</p>",
        "<p style='margin:0'><span> </span></p>",
    ] {
        assert_eq!(height_of(html, "p"), 0.0, "{html:?}");
    }
}

#[test]
fn nbsp_beside_a_block_makes_an_anonymous_line() {
    let line = height_of("<p style='margin:0'>X</p>", "p");
    let alone = height_of("<div><p style='margin:0'>X</p></div>", "div");
    let with_nbsp = height_of("<div>&nbsp;<p style='margin:0'>X</p></div>", "div");
    let with_space = height_of("<div> \n <p style='margin:0'>X</p>\t</div>", "div");
    assert_close(with_nbsp, alone + line, "nbsp before a block");
    assert_close(with_space, alone, "collapsible space around a block");
}

#[test]
fn flex_and_grid_children_keep_nbsp_and_drop_collapsible_space() {
    for display in ["flex", "grid"] {
        let wrap = |gap: &str| {
            format!(
                "<section style='display:{display};flex-direction:column'>\
                 <p style='margin:0'>A</p>{gap}<p style='margin:0'>B</p></section>"
            )
        };
        let line = height_of("<p style='margin:0'>X</p>", "p");
        let tight = height_of(&wrap(""), "section");
        assert_close(tight, 2.0 * line, display);
        assert_close(height_of(&wrap(" \n\t "), "section"), tight, display);
        assert_close(height_of(&wrap("&nbsp;"), "section"), tight + line, display);
    }
}

#[test]
fn nbsp_table_cell_keeps_its_row_open() {
    let table = |cell: &str| {
        format!("<table style='border-collapse:collapse'><tr><td style='padding:0'>{cell}</td></tr></table>")
    };
    let full = height_of(&table("X"), "td");
    assert!(full > 10.0);
    assert_close(height_of(&table("&nbsp;"), "td"), full, "nbsp cell");
    assert_eq!(height_of(&table(" \n "), "td"), 0.0);
}

#[test]
fn nbsp_padded_cell_is_measured_at_full_width() {
    // Same glyph count on both sides: nbsp and a plain interior space have the same advance.
    let col0 = |cell: &str| {
        let root = layout(&format!(
            "<table style='border-collapse:collapse'><tr>\
             <td style='padding:0'>{cell}</td><td style='padding:0'>Z</td></tr></table>"
        ));
        let (w, h) = {
            let td = boxes(&root, "td")[0];
            (td.width, td.height)
        };
        (w, h)
    };
    let (plain_w, plain_h) = col0("Total");
    let pad = "&nbsp;".repeat(20);
    for cell in [format!("{pad}Total"), format!("Total{pad}")] {
        let (w, h) = col0(&cell);
        assert!(w > plain_w + 60.0, "{w} should exceed {plain_w} by 20 nbsp");
        assert_close(h, plain_h, "padded cell stays on one line");
    }
}

#[test]
fn nbsp_survives_at_line_edges_and_beside_collapsible_space() {
    assert_eq!(
        lines_of("<p>  &nbsp; a &nbsp; b &nbsp;  </p>", "p"),
        vec!["\u{A0} a \u{A0} b \u{A0}".to_string()]
    );
    assert_eq!(
        lines_of("<p style='white-space:nowrap'> &nbsp; a&nbsp;&nbsp;b &nbsp; </p>", "p"),
        vec!["\u{A0} a\u{A0}\u{A0}b \u{A0}".to_string()]
    );
    assert_eq!(
        lines_of("<p>&nbsp;a<br>&nbsp;b&nbsp;</p>", "p"),
        vec!["\u{A0}a".to_string(), "\u{A0}b\u{A0}".to_string()]
    );
}

#[test]
fn nbsp_is_not_a_line_break_opportunity() {
    // Each word pair fits on one line only by itself, so a break beside the nbsp would show up.
    for (word, extra) in [
        ("100&nbsp;kg", ""),
        ("漢字&nbsp;漢字", "word-break:keep-all"),
        ("漢&nbsp;字", ""),
        ("漢。&nbsp;字", ""),
        ("A&nbsp;字", ""),
        ("a/&nbsp;b", ""),
        ("km&nbsp;h", "word-break:break-all"),
    ] {
        let glued = word.replace("&nbsp;", "\u{A0}");
        let mut widths_checked = 0;
        for w in (10..160).step_by(3) {
            let html = format!("<p style='margin:0;width:{w}px;{extra}'>xx {word} yy</p>");
            let lines = lines_of(&html, "p");
            // Below the pair's own width the engine may break anywhere rather than overflow.
            let own = lines_of(
                &format!("<p style='margin:0;width:{w}px;{extra}'>{word}</p>"),
                "p",
            );
            if own.len() != 1 {
                continue;
            }
            widths_checked += 1;
            for l in &lines {
                assert!(
                    !l.starts_with('\u{A0}') && !l.ends_with('\u{A0}'),
                    "{glued:?} broke beside nbsp at {w}px: {lines:?}"
                );
            }
        }
        assert!(widths_checked > 5, "{glued:?} was never tested");
    }
}

#[test]
fn padded_span_holding_only_nbsp_keeps_its_padding_when_shaped() {
    let x_of_b = |dir: &str| {
        let root = layout(&format!(
            "<p style='margin:0' >a<span style='background:#eee;padding:0 20px' {dir}>&nbsp;</span>b</p>"
        ));
        let p = boxes(&root, "p")[0].clone();
        let BoxContent::InlineText(inline) = &p.content else {
            panic!("inline leaf expected");
        };
        inline.lines[0].runs.last().unwrap().x
    };
    // `dir` sends the line through the bidi/shaping path; the result must match the plain path.
    assert_close(x_of_b("dir='ltr'"), x_of_b(""), "x after padded nbsp span");
}

#[test]
fn form_controls_treat_nbsp_as_text() {
    let root = layout(
        "<select><option> &nbsp;&nbsp;Child </option></select>\
         <textarea placeholder='hint'>&nbsp;</textarea><textarea placeholder='hint'> </textarea>",
    );
    let BoxContent::FormControl(FormControl::Select { selected_text }) =
        &boxes(&root, "select")[0].content
    else {
        panic!("select expected");
    };
    assert_eq!(selected_text, "\u{A0}\u{A0}Child");
    let placeholders: Vec<bool> = boxes(&root, "textarea")
        .iter()
        .map(|b| match &b.content {
            BoxContent::FormControl(FormControl::Textarea { is_placeholder, .. }) => *is_placeholder,
            _ => panic!("textarea expected"),
        })
        .collect();
    assert_eq!(placeholders, vec![false, true]);
}
