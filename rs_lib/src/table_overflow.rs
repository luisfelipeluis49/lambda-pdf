//! Warning for tables whose columns do not fit: a table grows past its container when its cells
//! cannot wrap any further, and everything past the content edge of the page is cut off.

use crate::css::Overflow;
use crate::layout::LaidOutBox;
use crate::missing_glyph::RenderWarning;
use crate::paginate::PageSlice;

/// Rounding and collapsed borders may stick out by less than this without losing content.
const TOLERANCE_PX: f32 = 1.5;

/// Tables cut off at the left or right edge of the visible area.
#[derive(Default)]
struct CutOffTables {
    count: usize,
    /// `(cut px, table width, 1-based page)` of the table that loses the most.
    worst: Option<(f32, f32, usize)>,
}

/// The `table_overflow` warning for the tables on the `selected` pages, if any is cut off.
#[inline(never)]
pub fn table_overflow_warning(
    root: &LaidOutBox,
    content_width: f32,
    slices: &[PageSlice],
    selected: &[usize],
) -> Option<RenderWarning> {
    let mut found = CutOffTables::default();
    // `overflow` on the root applies to the whole page, which already ends at the content edge.
    for child in &root.children {
        visit(child, (0.0, content_width), slices, selected, &mut found);
    }
    let (cut, width, page) = found.worst?;
    let (width, cut) = (width.round(), cut.round());
    let visible = (width - cut).max(0.0);
    let subject = if found.count == 1 {
        format!("A table on page {page} is")
    } else {
        format!(
            "{} tables are cut off at the edge of the page. The widest overflow is on page {page}: a table",
            found.count
        )
    };
    Some(RenderWarning {
        code: "table_overflow",
        message: format!(
            "{subject} {width}px wide but only {visible}px are visible, so {cut}px of it are \
             missing from the PDF. Use a wider page (`landscape`, `format`), smaller margins or \
             `scale`, a smaller font, or let long words break with `overflow-wrap: anywhere`."
        ),
    })
}

fn visit(
    b: &LaidOutBox,
    visible: (f32, f32),
    slices: &[PageSlice],
    selected: &[usize],
    found: &mut CutOffTables,
) {
    // A transform moves or shrinks the content, which makes the layout position meaningless.
    if b.style.visibility_hidden || b.style.opacity <= 0.001 || b.style.transform.is_some() {
        return;
    }
    let (left, right) = (b.x, b.x + b.width);
    let is_off_page = right <= 0.0 || b.width <= 0.0;
    if b.tag == "table" && !is_off_page {
        let cut = (visible.0 - left).max(0.0) + (right - visible.1).max(0.0);
        if cut > TOLERANCE_PX {
            let (top, bottom) = (b.y, b.y + b.height);
            let page = selected.iter().copied().find(|&i| {
                slices[i].doc_y_start < bottom && slices[i].doc_y_end > top
            });
            if let Some(page) = page {
                found.count += 1;
                if found.worst.is_none_or(|(worst, ..)| cut > worst) {
                    found.worst = Some((cut, b.width, page + 1));
                }
                // The tables inside are cut off for the same reason.
                return;
            }
        }
    }
    let visible = match b.style.overflow_x {
        Overflow::Visible => visible,
        // Nobody can scroll a page, so a scroll container loses what does not fit.
        Overflow::Scroll => (visible.0.max(left), visible.1.min(right)),
        // The document asked for its content to be cut.
        Overflow::Hidden | Overflow::Clip => return,
    };
    for child in &b.children {
        visit(child, visible, slices, selected, found);
    }
}

#[cfg(test)]
mod tests {
    use crate::render::render_document_with_warnings;
    use crate::request::RenderRequest;

    const WIDE: &str = "<table><tr><td>AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA</td><td>LAST</td></tr></table>";

    fn warnings_with(html: &str, extra: serde_json::Value) -> Vec<String> {
        let mut req = serde_json::json!({ "html": html, "widthPx": 400.0, "heightPx": 600.0 });
        for (k, v) in extra.as_object().unwrap() {
            req[k] = v.clone();
        }
        let req: RenderRequest = serde_json::from_value(req).unwrap();
        let out = render_document_with_warnings(&req).unwrap();
        out.warnings
            .into_iter()
            .map(|w| {
                assert_eq!(w.code, "table_overflow");
                w.message
            })
            .collect()
    }

    fn warnings(html: &str) -> Vec<String> {
        warnings_with(html, serde_json::json!({}))
    }

    #[test]
    fn a_table_past_the_page_edge_warns_once() {
        let found = warnings(WIDE);
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("A table on page 1 is "), "{}", found[0]);

        let two = warnings(&format!("{WIDE}<div style=\"break-before:page\">{WIDE}</div>"));
        assert_eq!(two.len(), 1);
        assert!(two[0].starts_with("2 tables are cut off"), "{}", two[0]);
    }

    #[test]
    fn tables_that_fit_do_not_warn() {
        for html in [
            "<table><tr><td>a</td><td>b</td></tr></table>".to_string(),
            // The engine narrows a fixed width to the space there is.
            "<table style=\"width:900px\"><tr><td>a</td></tr></table>".to_string(),
            "<table style=\"width:100%;border-collapse:collapse\"><tr><td style=\"border:3px solid\">a</td></tr></table>".to_string(),
            WIDE.replace("<table>", "<table style=\"overflow-wrap:anywhere\">"),
            WIDE.replace("<table>", "<table style=\"font-size:3px\">"),
        ] {
            assert_eq!(warnings(&html), Vec::<String>::new(), "{html}");
        }
    }

    #[test]
    fn percent_widths_rtl_and_scroll_containers_are_checked() {
        for html in [
            "<table style=\"width:200%\"><tr><td>a</td></tr></table>".to_string(),
            format!("<div dir=\"rtl\">{WIDE}</div>"),
            format!("<div style=\"overflow-x:auto\">{WIDE}</div>"),
            format!("<body style=\"overflow-x:hidden\">{WIDE}</body>"),
        ] {
            assert_eq!(warnings(&html).len(), 1, "{html}");
        }
        // Fits the page, but not the box that scrolls on a screen.
        let inner = "<div style=\"width:80px;overflow:auto\"><table><tr><td>AAAAAAAAAAAAAAAAAA</td></tr></table></div>";
        assert_eq!(warnings(inner).len(), 1);
    }

    #[test]
    fn deliberate_or_invisible_overflow_does_not_warn() {
        for style in [
            "overflow:hidden",
            "visibility:hidden",
            "opacity:0",
            "transform:scale(0.3)",
            "display:none",
        ] {
            let html = format!("<div style=\"{style}\">{WIDE}</div>");
            assert_eq!(warnings(&html), Vec::<String>::new(), "{style}");
        }
    }

    #[test]
    fn nested_tables_count_as_one() {
        let html = format!("<table><tr><td>{WIDE}</td></tr></table>");
        let found = warnings(&html);
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("A table on page 1"), "{}", found[0]);
    }

    #[test]
    fn scale_and_page_ranges_are_respected() {
        assert!(warnings_with(WIDE, serde_json::json!({ "scale": 0.3 })).is_empty());
        let html = format!("<p>first</p><div style=\"break-before:page\">{WIDE}</div>");
        assert!(warnings_with(&html, serde_json::json!({ "pageRanges": "1" })).is_empty());
        let found = warnings_with(&html, serde_json::json!({ "pageRanges": "2" }));
        assert!(found[0].starts_with("A table on page 2"), "{}", found[0]);
    }
}
