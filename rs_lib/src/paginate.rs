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

/// Information about a table whose `<thead>` and/or `<tfoot>` should repeat on multi-page splits.
#[derive(Debug, Clone)]
pub struct RepeatableTableHeader {
    pub table_id: usize,
    pub table_top: f32,
    pub table_bottom: f32,
    pub thead_top: f32,
    pub thead_height: f32,
    pub tfoot_top: f32,
    pub tfoot_height: f32,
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
    /// Optional repeated `<tfoot>` to draw at the bottom of a split table page
    /// whenever the real `<tfoot>` falls on a later page.
    pub repeat_footer: Option<RepeatableTableHeader>,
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
    compute_page_slices_with_heights(
        total_content_height,
        |_| page_content_height,
        candidates,
        table_headers,
    )
}

/// Computes clean multi-page vertical slices where each page index can have a distinct
/// content height (e.g., `@page :first`, `@page :left`, `@page :right`).
pub fn compute_page_slices_with_heights<F: Fn(usize) -> f32>(
    total_content_height: f32,
    page_height_for_idx: F,
    candidates: &[BreakCandidate],
    table_headers: &[RepeatableTableHeader],
) -> Vec<PageSlice> {
    let first_page_h = page_height_for_idx(0).max(1.0);
    if total_content_height <= 0.5 && candidates.is_empty() {
        return vec![PageSlice {
            doc_y_start: 0.0,
            doc_y_end: first_page_h,
            repeat_header: None,
            repeat_footer: None,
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

    let mut has_break_after_avoid = false;
    let mut has_break_before_avoid = false;
    for c in candidates {
        if c.y_bottom <= c.y_top + 0.1 {
            continue;
        }
        if c.break_after == BreakValue::Avoid {
            has_break_after_avoid = true;
        }
        if c.break_before == BreakValue::Avoid {
            has_break_before_avoid = true;
        }
    }

    // Honor `break-after: avoid` / `page-break-after: avoid` by gluing each such candidate
    // to the earliest following non-empty candidate so headings are never orphaned at page bottom.
    // Sorted binary search turns the previous O(H * N) scan into O((N + H) log N).
    if has_break_after_avoid {
        let mut next_pool: Vec<(f32, f32)> = candidates
            .iter()
            .filter(|n| {
                n.y_bottom > n.y_top + 0.1
                    && (n.keep_together || n.break_after == BreakValue::Avoid)
            })
            .map(|n| (n.y_top, n.y_bottom))
            .collect();
        next_pool.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        });

        for c in candidates {
            if c.break_after != BreakValue::Avoid || c.y_bottom <= c.y_top + 0.1 {
                continue;
            }
            let min_top = c.y_bottom - 0.5;
            let idx = next_pool.partition_point(|&(top, _)| top < min_top);
            if idx < next_pool.len() {
                let mut best = next_pool[idx];
                for &cand in &next_pool[idx + 1..] {
                    if cand.0 > best.0 + 0.25 {
                        break;
                    }
                    if cand.1 < best.1 {
                        best = cand;
                    }
                }
                if best.1 > c.y_bottom + 0.1 {
                    atomics.push((c.y_top, best.1));
                }
            }
        }
    }

    // Honor `break-before: avoid` / `page-break-before: avoid` by gluing each such candidate
    // to the latest preceding non-empty candidate so it stays attached to the element before it.
    // Sorted binary search turns the previous O(H * N) scan into O((N + H) log N).
    if has_break_before_avoid {
        let mut prev_pool: Vec<(f32, f32)> = candidates
            .iter()
            .filter(|p| {
                p.y_bottom > p.y_top + 0.1
                    && (p.keep_together || p.break_before == BreakValue::Avoid)
            })
            .map(|p| (p.y_top, p.y_bottom))
            .collect();
        prev_pool.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        });

        for c in candidates {
            if c.break_before != BreakValue::Avoid || c.y_bottom <= c.y_top + 0.1 {
                continue;
            }
            let max_bottom = c.y_top + 0.5;
            let end = prev_pool.partition_point(|&(_, bottom)| bottom <= max_bottom);
            if end > 0 {
                let mut best = prev_pool[end - 1];
                let mut j = end - 1;
                while j > 0 {
                    j -= 1;
                    let cand = prev_pool[j];
                    if cand.1 < best.1 - 0.25 {
                        break;
                    }
                    if cand.0 > best.0 {
                        best = cand;
                    }
                }
                if best.0 < c.y_top - 0.1 {
                    atomics.push((best.0, c.y_bottom));
                }
            }
        }
    }

    atomics.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });

    // Sort table header descriptors by `table_top` for monotonic O(1) amortized lookup per page.
    let mut sorted_tables: Vec<&RepeatableTableHeader> = table_headers.iter().collect();
    if sorted_tables.len() > 1 {
        sorted_tables.sort_by(|a, b| {
            a.table_top
                .partial_cmp(&b.table_top)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    let mut slices: Vec<PageSlice> = Vec::new();
    let mut cursor_y: f32 = 0.0;
    let max_pages = 2000usize;
    let mut fb_idx: usize = 0;
    let mut start_idx: usize = 0;
    let mut table_min_idx: usize = 0;

    while slices.len() < max_pages {
        let page_h = page_height_for_idx(slices.len()).max(1.0);

        // Advance monotonic table cursor past tables completely above `cursor_y`.
        while table_min_idx < sorted_tables.len()
            && sorted_tables[table_min_idx].table_bottom <= cursor_y + 0.5
        {
            table_min_idx += 1;
        }

        // Check if we're continuing inside a table that has a repeatable `<thead>`.
        let active_header = if cursor_y > 0.5 && table_min_idx < sorted_tables.len() {
            let mut found: Option<RepeatableTableHeader> = None;
            for &th in &sorted_tables[table_min_idx..] {
                if th.table_top > cursor_y + 0.5 {
                    break;
                }
                if th.thead_height > 0.5
                    && cursor_y >= th.thead_top + th.thead_height - 0.5
                    && cursor_y < th.table_bottom - 0.5
                    && th.thead_height < page_h * 0.5
                {
                    found = Some(th.clone());
                    break;
                }
            }
            found
        } else {
            None
        };

        let header_h = active_header.as_ref().map(|h| h.thead_height).unwrap_or(0.0);
        let base_usable_h = (page_h - header_h).max(1.0);

        // Check if this page cuts through a table that has a repeatable `<tfoot>` on a later page.
        let candidate_footer = if table_min_idx < sorted_tables.len() {
            let page_bottom_limit = cursor_y + base_usable_h - 0.5;
            let mut found: Option<RepeatableTableHeader> = None;
            for &th in &sorted_tables[table_min_idx..] {
                if th.table_top >= page_bottom_limit {
                    break;
                }
                if th.tfoot_height > 0.5
                    && th.tfoot_height < (base_usable_h * 0.5)
                    && cursor_y < th.tfoot_top - 0.5
                    && cursor_y + base_usable_h < th.table_bottom - 0.5
                {
                    found = Some(th.clone());
                    break;
                }
            }
            found
        } else {
            None
        };

        let footer_h = candidate_footer
            .as_ref()
            .map(|f| f.tfoot_height)
            .unwrap_or(0.0);
        let usable_h = (base_usable_h - footer_h).max(1.0);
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
            //    or break-after/before: avoid glued pair) that straddles `proposed_end`.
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
        // Only emit repeated `<tfoot>` if this slice actually contains part of that table
        // and ends strictly before the real `<tfoot>` at the end of the table.
        let active_footer = candidate_footer.filter(|th| {
            clamped_end > th.table_top + th.thead_height + 0.5 && clamped_end < th.tfoot_top - 0.5
        });

        slices.push(PageSlice {
            doc_y_start: cursor_y,
            doc_y_end: clamped_end,
            repeat_header: active_header,
            repeat_footer: active_footer,
        });

        cursor_y = proposed_end;
        if cursor_y >= total_content_height - 0.5 {
            break;
        }
    }

    if slices.is_empty() {
        slices.push(PageSlice {
            doc_y_start: 0.0,
            doc_y_end: first_page_h,
            repeat_header: None,
            repeat_footer: None,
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

    #[test]
    fn test_compute_page_slices_break_before_avoid_and_repeat_tfoot() {
        let candidates = vec![
            BreakCandidate {
                y_top: 0.0,
                y_bottom: 65.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 65.0,
                y_bottom: 85.0,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
            BreakCandidate {
                y_top: 85.0,
                y_bottom: 115.0,
                break_before: BreakValue::Avoid,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: None,
            },
        ];
        // Item [85..115] has break-before: avoid, so it glues with [65..85] -> break pulls back to 65!
        let slices = compute_page_slices(115.0, 100.0, &candidates, &[]);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].doc_y_end - 65.0).abs() < 0.01);
        assert!((slices[1].doc_y_start - 65.0).abs() < 0.01);

        // Table spanning 2 pages with repeatable tfoot: page 1 gets repeat_footer, page 2 does not.
        let th = vec![RepeatableTableHeader {
            table_id: 1,
            table_top: 0.0,
            table_bottom: 180.0,
            thead_top: 0.0,
            thead_height: 20.0,
            tfoot_top: 160.0,
            tfoot_height: 20.0,
        }];
        let rows: Vec<BreakCandidate> = (0..9)
            .map(|i| BreakCandidate {
                y_top: (i * 20) as f32,
                y_bottom: ((i + 1) * 20) as f32,
                break_before: BreakValue::Auto,
                break_after: BreakValue::Auto,
                keep_together: true,
                table_id: Some(1),
            })
            .collect();
        let tslices = compute_page_slices(180.0, 100.0, &rows, &th);
        assert!(tslices.len() >= 2);
        assert!(tslices[0].repeat_footer.is_some());
        assert!(tslices[1].repeat_header.is_some());
        assert!(tslices.last().unwrap().repeat_footer.is_none());
    }
}
