use crate::css::BreakValue;

/// Parses Puppeteer-compatible `pageRanges` (e.g. `"1-5, 8, 11-13"`, `"-3"`, `"4-"`).
/// Returns 0-indexed page numbers to emit, preserving sorted unique order.
pub fn parse_page_ranges(ranges: &str, total_pages: usize) -> Result<Vec<usize>, String> {
    if total_pages == 0 {
        return Ok(Vec::new());
    }
    let trimmed = ranges.trim();
    if trimmed.is_empty() {
        return Ok((0..total_pages).collect());
    }

    let mut selected = vec![false; total_pages];

    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("Invalid empty page range in '{ranges}'"));
        }

        if let Some((start_s, end_s)) = part.split_once('-') {
            let start_s = start_s.trim();
            let end_s = end_s.trim();

            if start_s.is_empty() && end_s.is_empty() {
                return Err(format!("Invalid page range '{part}'"));
            }

            let start: usize = if start_s.is_empty() {
                1
            } else {
                start_s
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid page number '{start_s}' in pageRanges"))?
            };

            let end: usize = if end_s.is_empty() {
                total_pages
            } else {
                end_s
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid page number '{end_s}' in pageRanges"))?
            };

            if start == 0 || end == 0 {
                return Err(format!("Page numbers must be >= 1 in '{part}'"));
            }
            if start > end {
                return Err(format!("Invalid page range '{part}': start > end"));
            }
            if start > total_pages {
                return Err(format!(
                    "Page range start {start} exceeds total page count ({total_pages})"
                ));
            }
            let clamped_end = end.min(total_pages);
            for p in start..=clamped_end {
                selected[p - 1] = true;
            }
        } else {
            let page: usize = part
                .parse::<usize>()
                .map_err(|_| format!("Invalid page number '{part}' in pageRanges"))?;
            if page == 0 {
                return Err(format!("Page number must be >= 1 in '{part}'"));
            }
            if page > total_pages {
                return Err(format!(
                    "Page {page} exceeds total page count ({total_pages})"
                ));
            }
            selected[page - 1] = true;
        }
    }

    let pages: Vec<usize> = selected
        .into_iter()
        .enumerate()
        .filter_map(|(i, keep)| if keep { Some(i) } else { None })
        .collect();
    Ok(pages)
}

/// Break hint emitted from the laid-out box tree for pagination.
#[derive(Debug, Clone)]
pub struct BreakCandidate {
    pub y_top: f32,
    pub y_bottom: f32,
    pub break_before: BreakValue,
    pub break_after: BreakValue,
    pub keep_together: bool,
    /// Optional table context so repeated `<thead>` height is accounted for on continuation pages.
    pub table_id: Option<usize>,
}

/// Information about a table whose `<thead>` should repeat on continuation pages.
#[derive(Debug, Clone)]
pub struct RepeatableTableHeader {
    pub table_id: usize,
    pub table_top: f32,
    pub table_bottom: f32,
    pub thead_top: f32,
    pub thead_height: f32,
}

/// A single paginated vertical slice of the laid-out document canvas.
#[derive(Debug, Clone)]
pub struct PageSlice {
    /// Document Y coordinate mapped to the top of the page's content area.
    pub doc_y_start: f32,
    /// Document Y coordinate mapped to the bottom clip of this page's content area.
    pub doc_y_end: f32,
    /// Optional repeated `<thead>` to draw at the top of this continuation page,
    /// shifting the remaining content down by `thead_height`.
    pub repeat_header: Option<RepeatableTableHeader>,
}

/// Computes clean multi-page vertical slices from atomic break candidates
/// (wrapped text lines, table rows, images, and `break-inside: avoid` blocks)
/// without slicing text lines or rows in half.
pub fn compute_page_slices(
    total_content_height: f32,
    page_content_height: f32,
    candidates: &[BreakCandidate],
    table_headers: &[RepeatableTableHeader],
) -> Vec<PageSlice> {
    let page_h = page_content_height.max(1.0);
    if total_content_height <= 0.5 && candidates.is_empty() {
        return vec![PageSlice {
            doc_y_start: 0.0,
            doc_y_end: page_h,
            repeat_header: None,
        }];
    }

    // Collect explicit forced page break Y positions (break-before / break-after).
    let mut forced_breaks: Vec<f32> = Vec::new();
    for c in candidates {
        if c.break_before == BreakValue::Always && c.y_top > 0.5 {
            forced_breaks.push(c.y_top);
        }
        if c.break_after == BreakValue::Always && c.y_bottom < total_content_height - 0.5 {
            forced_breaks.push(c.y_bottom);
        }
    }
    forced_breaks.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    forced_breaks.dedup_by(|a, b| (*a - *b).abs() < 0.5);

    // Atomic / keep-together spans `(y_top, y_bottom)` sorted by top coordinate.
    let mut atomics: Vec<(f32, f32)> = candidates
        .iter()
        .filter(|c| c.keep_together && c.y_bottom > c.y_top + 0.1)
        .map(|c| (c.y_top, c.y_bottom))
        .collect();

    // Honor `break-after: avoid` / `page-break-after: avoid` by gluing each such candidate
    // to the earliest following non-empty candidate so headings are never orphaned at page bottom.
    for c in candidates {
        if c.break_after != BreakValue::Avoid || c.y_bottom <= c.y_top + 0.1 {
            continue;
        }
        let mut best_next: Option<(f32, f32)> = None;
        for next in candidates {
            if next.y_bottom <= next.y_top + 0.1 || next.y_top < c.y_bottom - 0.5 {
                continue;
            }
            if !(next.keep_together || next.break_after == BreakValue::Avoid) {
                continue;
            }
            let cand_pair = (next.y_top, next.y_bottom);
            best_next = match best_next {
                None => Some(cand_pair),
                Some(prev) => {
                    if cand_pair.0 + 0.25 < prev.0
                        || ((cand_pair.0 - prev.0).abs() <= 0.25 && cand_pair.1 < prev.1)
                    {
                        Some(cand_pair)
                    } else {
                        Some(prev)
                    }
                }
            };
        }
        if let Some((_, next_bottom)) = best_next {
            if next_bottom > c.y_bottom + 0.1 {
                atomics.push((c.y_top, next_bottom));
            }
        }
    }

    atomics.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut slices: Vec<PageSlice> = Vec::new();
    let mut cursor_y: f32 = 0.0;
    let max_pages = 2000usize;
    let mut fb_idx: usize = 0;
    let mut start_idx: usize = 0;

    while slices.len() < max_pages {
        // Check if we're continuing inside a table that has a repeatable `<thead>`.
        let active_header = if cursor_y > 0.5 {
            table_headers
                .iter()
                .find(|th| {
                    cursor_y >= th.thead_top + th.thead_height - 0.5
                        && cursor_y < th.table_bottom - 0.5
                        && th.thead_height < page_h * 0.5
                })
                .cloned()
        } else {
            None
        };

        let header_h = active_header.as_ref().map(|h| h.thead_height).unwrap_or(0.0);
        let usable_h = (page_h - header_h).max(1.0);
        let mut proposed_end = cursor_y + usable_h;

        // Advance monotonic cursors past `cursor_y + 0.5`.
        while fb_idx < forced_breaks.len() && forced_breaks[fb_idx] <= cursor_y + 0.5 {
            fb_idx += 1;
        }
        while start_idx < atomics.len() && atomics[start_idx].0 <= cursor_y + 0.5 {
            start_idx += 1;
        }

        // 1. Honor the earliest forced break strictly inside (cursor_y, proposed_end].
        if fb_idx < forced_breaks.len() && forced_breaks[fb_idx] <= proposed_end + 0.5 {
            proposed_end = forced_breaks[fb_idx];
        } else if proposed_end < total_content_height - 0.5 {
            // 2. Avoid slicing any atomic item (line, table row, image, break-inside: avoid block,
            //    or break-after: avoid glued pair) that straddles `proposed_end`.
            //    Iterate to settle if pulling `proposed_end` up crosses another atomic span.
            for _ in 0..8 {
                let mut pulled = proposed_end;
                for &(y_top, y_bottom) in &atomics[start_idx..] {
                    if y_top >= pulled - 0.25 {
                        break;
                    }
                    let span_h = y_bottom - y_top;
                    if y_bottom > pulled + 0.25 && span_h <= usable_h {
                        pulled = pulled.min(y_top);
                    }
                }
                if (pulled - proposed_end).abs() < 0.1 {
                    break;
                }
                proposed_end = pulled;
            }
        }

        // Guarantee forward progress even if an atomic item is taller than the page.
        if proposed_end <= cursor_y + 0.5 {
            proposed_end = cursor_y + usable_h;
        }

        let clamped_end = proposed_end.min(total_content_height.max(cursor_y + 1.0));
        slices.push(PageSlice {
            doc_y_start: cursor_y,
            doc_y_end: clamped_end,
            repeat_header: active_header,
        });

        cursor_y = proposed_end;
        if cursor_y >= total_content_height - 0.5 {
            break;
        }
    }

    if slices.is_empty() {
        slices.push(PageSlice {
            doc_y_start: 0.0,
            doc_y_end: page_h,
            repeat_header: None,
        });
    }

    slices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_page_ranges() {
        assert_eq!(parse_page_ranges("", 5).unwrap(), vec![0, 1, 2, 3, 4]);
        assert_eq!(parse_page_ranges("1-3, 5", 6).unwrap(), vec![0, 1, 2, 4]);
        assert_eq!(parse_page_ranges("-2, 4-", 5).unwrap(), vec![0, 1, 3, 4]);
        assert_eq!(parse_page_ranges("2, 2, 1", 3).unwrap(), vec![0, 1]);
        assert!(parse_page_ranges("0", 3).is_err());
        assert!(parse_page_ranges("4-2", 5).is_err());
        assert!(parse_page_ranges("10", 5).is_err());
        assert!(parse_page_ranges("abc", 5).is_err());
    }

    #[test]
    fn test_compute_page_slices_avoids_splitting_lines() {
        let candidates = vec![
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 40.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 40.0,
                y_bottom: 80.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 80.0,
                y_bottom: 120.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];
        // Page height 100 would slice item [80..120], so break must pull back to 80!
        let slices = compute_page_slices(120.0, 100.0, &candidates, &[]);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].doc_y_start - 0.0).abs() < 0.01);
        assert!((slices[0].doc_y_end - 80.0).abs() < 0.01);
        assert!((slices[1].doc_y_start - 80.0).abs() < 0.01);
    }

    #[test]
    fn test_compute_page_slices_forced_break() {
        let candidates = vec![
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 30.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 30.0,
                y_bottom: 60.0,
                break_before: BreakValue::Always,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];
        let slices = compute_page_slices(60.0, 200.0, &candidates, &[]);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].doc_y_end - 30.0).abs() < 0.01);
        assert!((slices[1].doc_y_start - 30.0).abs() < 0.01);
    }

    #[test]
    fn test_compute_page_slices_break_after_avoid_prevents_heading_orphan() {
        let candidates = vec![
            // Normal content filling top of page 1: [0..60]
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 60.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            // Heading with `break-after: avoid` at [65..85] (fits on page 1 of height 100)
            BreakCandidate {
                y_top: 65.0,
                y_bottom: 85.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Avoid,
                keep_together: false,
                table_id: None,
            },
            // Heading's own line at [65..85]
            BreakCandidate {
                y_top: 65.0,
                y_bottom: 85.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            // Following paragraph line 1 at [90..115] (overflows page 1 height 100)
            BreakCandidate {
                y_top: 90.0,
                y_bottom: 115.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];

        // Page height 100: without break-after: avoid, page 1 would end at 90 (orphaning the heading).
        // With break-after: avoid, page 1 MUST pull back to 65 so heading + paragraph start page 2 together!
        let slices = compute_page_slices(115.0, 100.0, &candidates, &[]);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].doc_y_end - 65.0).abs() < 0.01);
        assert!((slices[1].doc_y_start - 65.0).abs() < 0.01);
    }

    #[test]
    fn test_compute_page_slices_chained_break_after_avoid_and_oversized_fallback() {
        // Chained H2 -> H3 -> P near bottom of page 1 (height 100)
        let candidates = vec![
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 50.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 50.0,
                y_bottom: 70.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Avoid,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 70.0,
                y_bottom: 90.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Avoid,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 90.0,
                y_bottom: 115.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];
        let slices = compute_page_slices(115.0, 100.0, &candidates, &[]);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].doc_y_end - 50.0).abs() < 0.01);
        assert!((slices[1].doc_y_start - 50.0).abs() < 0.01);

        // Oversized pair taller than a full page must still make forward progress without blank pages.
        let huge = vec![
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 30.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Avoid,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 30.0,
                y_bottom: 200.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];
        let slices2 = compute_page_slices(200.0, 100.0, &huge, &[]);
        assert_eq!(slices2.len(), 2);
        assert!((slices2[0].doc_y_end - 100.0).abs() < 0.01);
    }
}
