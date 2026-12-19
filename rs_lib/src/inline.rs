use std::cell::Cell;
use std::sync::Arc;

use skia_safe::Color;

use crate::css::{
    ComputedStyle, Direction, EdgeSizes, TextAlign, TextTransform, UnicodeBidi, VerticalAlign,
    WhiteSpace,
};
use crate::fonts::FontRegistry;
use crate::shaping::{
    compute_line_bidi_levels, measure_shaped_width, needs_complex_shaping, reorder_bidi_levels,
    shape_run, shape_text_harfbuzz, ShapedRun,
};

/// A flattened inline text or break fragment collected from an inline formatting context.
#[derive(Debug, Clone)]
pub struct InlineFragment {
    pub text: String,
    pub style: Arc<ComputedStyle>,
    pub href: Option<String>,
    pub anchor_id: Option<String>,
    pub is_hard_break: bool,
    pub struct_node_id: Option<i32>,
    /// Inline padding/background/border for inline elements like `<code>` or `<mark>`.
    pub inline_bg: Option<Color>,
    pub inline_pad: EdgeSizes,
    pub inline_radius: f32,
}

/// A single positioned text run inside a wrapped line.
#[derive(Debug, Clone)]
pub struct LaidOutRun {
    pub text: String,
    pub x: f32,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub style: Arc<ComputedStyle>,
    pub href: Option<String>,
    pub anchor_id: Option<String>,
    pub struct_node_id: Option<i32>,
    pub inline_bg: Option<Color>,
    pub inline_pad: EdgeSizes,
    pub inline_radius: f32,
    /// Optional HarfBuzz-shaped glyph sequence for BiDi / complex scripts / combining marks.
    /// `None` on the fast LTR ASCII path for zero allocation overhead.
    pub shaped: Option<ShapedRun>,
}

/// A single wrapped line inside an inline formatting context (indivisible during pagination).
#[derive(Debug, Clone)]
pub struct LaidOutLine {
    /// Relative Y offset from the top of the IFC content box.
    pub y: f32,
    pub height: f32,
    /// Baseline Y offset relative to `y`.
    pub baseline: f32,
    pub width: f32,
    pub runs: Vec<LaidOutRun>,
}

/// Result of laying out an inline formatting context at a given maximum width.
#[derive(Debug, Clone)]
pub struct InlineLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<LaidOutLine>,
}

#[derive(Debug, Clone, Copy)]
struct CompactToken {
    frag_idx: u32,
    text_start: u32,
    text_len: u32,
    width: f32,
    ascent: f32,
    descent: f32,
    line_height: f32,
    is_space: bool,
    is_newline: bool,
}

impl CompactToken {
    #[inline]
    fn as_str<'a>(&self, text_buf: &'a str) -> &'a str {
        let start = self.text_start as usize;
        let end = start + self.text_len as usize;
        &text_buf[start..end]
    }
}

/// Pre-tokenized inline formatting context with cached intrinsic metrics and 1-slot measurement cache.
pub struct PreparedInline {
    fragments: Vec<InlineFragment>,
    text_buf: String,
    tokens: Vec<CompactToken>,
    pub min_content_w: f32,
    pub max_content_w: f32,
    pub single_line_height: f32,
    pub has_hard_break: bool,
    pub has_inline_pad: bool,
    pub has_complex_text: bool,
    last_measure: Cell<Option<(u32, f32, f32)>>,
}

pub fn apply_text_transform(text: &str, transform: TextTransform) -> String {
    match transform {
        TextTransform::None => text.to_string(),
        TextTransform::Uppercase => text.to_uppercase(),
        TextTransform::Lowercase => text.to_lowercase(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut prev_space = true;
            for ch in text.chars() {
                if ch.is_whitespace() {
                    out.push(ch);
                    prev_space = true;
                } else if prev_space {
                    for uc in ch.to_uppercase() {
                        out.push(uc);
                    }
                    prev_space = false;
                } else {
                    out.push(ch);
                }
            }
            out
        }
    }
}

pub fn measure_text_width(
    text: &str,
    style: &ComputedStyle,
    fonts: &FontRegistry,
) -> (f32, f32, f32) {
    let cached = fonts.resolve_cached(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let advance = if needs_complex_shaping(text, style.direction, style.unicode_bidi) {
        measure_shaped_width(
            &cached.raw_bytes,
            cached.size_px,
            text,
            style.direction,
            style.unicode_bidi,
            style.letter_spacing,
            style.word_spacing,
        )
        .unwrap_or_else(|| cached.measure_str_fast(text, style.letter_spacing, style.word_spacing))
    } else {
        cached.measure_str_fast(text, style.letter_spacing, style.word_spacing)
    };
    (advance, cached.ascent, cached.descent)
}

#[inline]
fn styles_mergeable(a: &Arc<ComputedStyle>, b: &Arc<ComputedStyle>) -> bool {
    if Arc::ptr_eq(a, b) {
        return true;
    }
    a.color == b.color
        && (a.font_size - b.font_size).abs() < 0.01
        && a.font_weight == b.font_weight
        && a.font_italic == b.font_italic
        && a.font_family == b.font_family
        && a.text_underline == b.text_underline
        && a.text_line_through == b.text_line_through
        && a.vertical_align == b.vertical_align
        && a.direction == b.direction
        && a.unicode_bidi == b.unicode_bidi
        && (a.letter_spacing - b.letter_spacing).abs() < 0.01
        && (a.word_spacing - b.word_spacing).abs() < 0.01
}

#[inline]
fn frags_mergeable(a: &InlineFragment, b: &InlineFragment) -> bool {
    a.inline_bg == b.inline_bg
        && a.inline_pad == b.inline_pad
        && (a.inline_radius - b.inline_radius).abs() < 0.01
        && a.href == b.href
        && a.anchor_id == b.anchor_id
        && a.struct_node_id == b.struct_node_id
        && styles_mergeable(&a.style, &b.style)
}

/// Tokenizes inline fragments ONCE into a compact, zero-style-clone representation.
pub fn prepare_inline(fragments: Vec<InlineFragment>, fonts: &FontRegistry) -> PreparedInline {
    let est_text: usize = fragments.iter().map(|f| f.text.len()).sum();
    let mut text_buf = String::with_capacity(est_text);
    let mut tokens: Vec<CompactToken> = Vec::with_capacity((est_text / 5).max(4));
    let mut prev_was_collapsible_space = true; // Trim leading collapsible whitespace in block.
    let mut has_hard_break = false;
    let mut has_inline_pad = false;
    let mut has_complex_text = false;

    for (frag_i, frag) in fragments.iter().enumerate() {
        let frag_idx = frag_i as u32;
        if frag.style.direction == Direction::Rtl || frag.style.unicode_bidi != UnicodeBidi::Normal
        {
            has_complex_text = true;
        }
        if frag.inline_bg.is_some()
            && (frag.inline_pad.left > 0.0 || frag.inline_pad.right > 0.0)
        {
            has_inline_pad = true;
        }

        let cached = fonts.resolve_cached(
            &frag.style.font_family,
            frag.style.font_size,
            frag.style.font_weight,
            frag.style.font_italic,
        );
        let asc = cached.ascent;
        let desc = cached.descent;
        let line_height = frag.style.line_height.max(asc + desc);
        let ls = frag.style.letter_spacing;
        let ws_sp = frag.style.word_spacing;

        if frag.is_hard_break {
            has_hard_break = true;
            tokens.push(CompactToken {
                frag_idx,
                text_start: text_buf.len() as u32,
                text_len: 0,
                width: 0.0,
                ascent: asc,
                descent: desc,
                line_height,
                is_space: false,
                is_newline: true,
            });
            prev_was_collapsible_space = true;
            continue;
        }

        let transformed_owned;
        let source: &str = match frag.style.text_transform {
            TextTransform::None => frag.text.as_str(),
            tf => {
                transformed_owned = apply_text_transform(&frag.text, tf);
                transformed_owned.as_str()
            }
        };

        let ws = frag.style.white_space;
        let preserve_newlines = matches!(
            ws,
            WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine
        );
        let preserve_spaces = matches!(ws, WhiteSpace::Pre | WhiteSpace::PreWrap);
        let space_w = cached.measure_str_fast(" ", ls, ws_sp);

        let mut chars = source.chars().peekable();
        while let Some(&ch) = chars.peek() {
            if ch == '\r' || ch == '\n' {
                chars.next();
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if preserve_newlines {
                    has_hard_break = true;
                    tokens.push(CompactToken {
                        frag_idx,
                        text_start: text_buf.len() as u32,
                        text_len: 0,
                        width: 0.0,
                        ascent: asc,
                        descent: desc,
                        line_height,
                        is_space: false,
                        is_newline: true,
                    });
                    prev_was_collapsible_space = true;
                } else if !prev_was_collapsible_space {
                    let start = text_buf.len() as u32;
                    text_buf.push(' ');
                    tokens.push(CompactToken {
                        frag_idx,
                        text_start: start,
                        text_len: 1,
                        width: space_w,
                        ascent: asc,
                        descent: desc,
                        line_height,
                        is_space: true,
                        is_newline: false,
                    });
                    prev_was_collapsible_space = true;
                }
                continue;
            }

            if ch == ' ' || ch == '\t' {
                if preserve_spaces {
                    let start = text_buf.len();
                    while let Some(&c) = chars.peek() {
                        if c == ' ' {
                            text_buf.push(' ');
                            chars.next();
                        } else if c == '\t' {
                            text_buf.push_str("    ");
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let slice = &text_buf[start..];
                    let w = cached.measure_str_fast(slice, ls, ws_sp);
                    tokens.push(CompactToken {
                        frag_idx,
                        text_start: start as u32,
                        text_len: slice.len() as u32,
                        width: w,
                        ascent: asc,
                        descent: desc,
                        line_height,
                        is_space: false,
                        is_newline: false,
                    });
                    prev_was_collapsible_space = false;
                } else {
                    while let Some(&c) = chars.peek() {
                        if c == ' ' || c == '\t' {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    if !prev_was_collapsible_space {
                        let start = text_buf.len() as u32;
                        text_buf.push(' ');
                        tokens.push(CompactToken {
                            frag_idx,
                            text_start: start,
                            text_len: 1,
                            width: space_w,
                            ascent: asc,
                            descent: desc,
                            line_height,
                            is_space: true,
                            is_newline: false,
                        });
                        prev_was_collapsible_space = true;
                    }
                }
                continue;
            }

            // Collect a non-whitespace word (breaking after '-' or '/' if helpful for long tokens).
            let start = text_buf.len();
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                    break;
                }
                text_buf.push(c);
                chars.next();
                if (c == '-' || c == '/') && text_buf.len() - start > 1 {
                    break;
                }
            }
            if text_buf.len() > start {
                let slice = &text_buf[start..];
                let complex =
                    needs_complex_shaping(slice, frag.style.direction, frag.style.unicode_bidi);
                if complex {
                    has_complex_text = true;
                }
                let w = if complex {
                    measure_shaped_width(
                        &cached.raw_bytes,
                        cached.size_px,
                        slice,
                        frag.style.direction,
                        frag.style.unicode_bidi,
                        ls,
                        ws_sp,
                    )
                    .unwrap_or_else(|| cached.measure_str_fast(slice, ls, ws_sp))
                } else {
                    cached.measure_str_fast(slice, ls, ws_sp)
                };
                tokens.push(CompactToken {
                    frag_idx,
                    text_start: start as u32,
                    text_len: slice.len() as u32,
                    width: w,
                    ascent: asc,
                    descent: desc,
                    line_height,
                    is_space: false,
                    is_newline: false,
                });
                prev_was_collapsible_space = false;
            }
        }
    }

    // Trim trailing collapsible space tokens.
    while matches!(tokens.last(), Some(t) if t.is_space) {
        tokens.pop();
    }

    let mut min_w: f32 = 0.0;
    let mut max_w: f32 = 0.0;
    let mut current_line_w: f32 = 0.0;
    let mut single_line_height: f32 = 0.0;

    for tok in &tokens {
        single_line_height = single_line_height.max(tok.line_height);
        if tok.is_newline {
            max_w = max_w.max(current_line_w);
            current_line_w = 0.0;
            continue;
        }
        if !tok.is_space {
            min_w = min_w.max(tok.width);
        }
        current_line_w += tok.width;
    }
    max_w = max_w.max(current_line_w);

    PreparedInline {
        fragments,
        text_buf,
        tokens,
        min_content_w: min_w,
        max_content_w: max_w,
        single_line_height,
        has_hard_break,
        has_inline_pad,
        has_complex_text,
        last_measure: Cell::new(None),
    }
}

/// Single-pass O(L) measurement of a broken overly-long word token (zero heap allocations).
/// Commits all completed lines into `total_height` and `max_line_w`, and returns the width
/// of the trailing piece remaining on the current open line.
#[allow(clippy::too_many_arguments)]
fn measure_broken_token(
    text: &str,
    style: &ComputedStyle,
    max_width: f32,
    fonts: &FontRegistry,
    line_h: f32,
    pad_x: f32,
    total_height: &mut f32,
    max_line_w: &mut f32,
) -> f32 {
    if max_width <= 0.0 || text.chars().nth(1).is_none() {
        return fonts
            .resolve_cached(
                &style.font_family,
                style.font_size,
                style.font_weight,
                style.font_italic,
            )
            .measure_str_fast(text, style.letter_spacing, style.word_spacing);
    }

    let cached = fonts.resolve_cached(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let ls = if style.letter_spacing.abs() > 0.001 {
        style.letter_spacing
    } else {
        0.0
    };
    let ws = if style.word_spacing.abs() > 0.001 {
        style.word_spacing
    } else {
        0.0
    };

    let mut cur_w = 0.0f32;
    let mut has_char = false;

    for ch in text.chars() {
        let (_, gw) = cached.char_glyph_and_width(ch);
        let ch_w = gw + ls + if ch == ' ' { ws } else { 0.0 };
        if has_char && (cur_w + ch_w).max(0.0) > max_width {
            *max_line_w = (*max_line_w).max(cur_w.max(0.0) + pad_x);
            *total_height += line_h;
            cur_w = ch_w;
        } else {
            cur_w += ch_w;
            has_char = true;
        }
    }

    cur_w.max(0.0)
}

/// Single-pass O(L) splitting of an overly-long word token across character boundaries.
fn break_long_compact_token(
    tok: CompactToken,
    text_buf: &str,
    style: &ComputedStyle,
    max_width: f32,
    fonts: &FontRegistry,
) -> Vec<CompactToken> {
    let text = tok.as_str(text_buf);
    if tok.width <= max_width || max_width <= 0.0 || text.chars().nth(1).is_none() {
        return vec![tok];
    }

    let cached = fonts.resolve_cached(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let ls = if style.letter_spacing.abs() > 0.001 {
        style.letter_spacing
    } else {
        0.0
    };
    let ws = if style.word_spacing.abs() > 0.001 {
        style.word_spacing
    } else {
        0.0
    };

    let mut result = Vec::new();
    let mut piece_start = 0usize;
    let mut cur_w = 0.0f32;
    let mut has_char = false;

    for (byte_idx, ch) in text.char_indices() {
        let (_, gw) = cached.char_glyph_and_width(ch);
        let ch_w = gw + ls + if ch == ' ' { ws } else { 0.0 };
        if has_char && (cur_w + ch_w).max(0.0) > max_width {
            let mut piece = tok;
            piece.text_start = tok.text_start + piece_start as u32;
            piece.text_len = (byte_idx - piece_start) as u32;
            piece.width = cur_w.max(0.0);
            result.push(piece);
            piece_start = byte_idx;
            cur_w = ch_w;
        } else {
            cur_w += ch_w;
            has_char = true;
        }
    }

    if piece_start < text.len() {
        let mut piece = tok;
        piece.text_start = tok.text_start + piece_start as u32;
        piece.text_len = (text.len() - piece_start) as u32;
        piece.width = cur_w.max(0.0);
        result.push(piece);
    }

    result
}

/// Fast float-only measurement of a `PreparedInline` for Taffy's measure callback.
/// Uses an O(1) unwrapped fast path + 1-slot width cache + zero-allocation wrapping loop.
pub fn measure_prepared_inline(
    prepared: &PreparedInline,
    max_width: Option<f32>,
    allow_wrap: bool,
    fonts: &FontRegistry,
) -> (f32, f32) {
    if prepared.tokens.is_empty() {
        return (0.0, 0.0);
    }

    let limit = if allow_wrap {
        max_width.filter(|w| w.is_finite() && *w > 0.0)
    } else {
        None
    };

    // O(1) unwrapped single-line fast path.
    if !prepared.has_hard_break
        && !prepared.has_inline_pad
        && limit.map_or(true, |mw| prepared.max_content_w <= mw + 0.01)
    {
        return (prepared.max_content_w, prepared.single_line_height);
    }

    // 1-slot cache (u32::MAX is NaN so never collides with finite f32::to_bits).
    let cache_key = limit.map_or(u32::MAX, f32::to_bits);
    if let Some((k, w, h)) = prepared.last_measure.get() {
        if k == cache_key {
            return (w, h);
        }
    }

    let frags = &prepared.fragments;
    let has_pad = prepared.has_inline_pad;

    let mut total_h: f32 = 0.0;
    let mut max_line_w: f32 = 0.0;
    let mut cur_w: f32 = 0.0;
    let mut cur_trimmed_w: f32 = 0.0;
    let mut cur_pad_x: f32 = 0.0;
    let mut cur_line_h: f32 = 0.0;
    let mut pending_space_lh: f32 = 0.0;
    let mut has_non_space = false;
    let mut prev_run_frag: Option<u32> = None;

    for &tok in &prepared.tokens {
        if tok.is_newline {
            if has_non_space {
                max_line_w = max_line_w.max(cur_trimmed_w + cur_pad_x);
                total_h += cur_line_h;
            } else {
                total_h += tok.line_height;
            }
            cur_w = 0.0;
            cur_trimmed_w = 0.0;
            cur_pad_x = 0.0;
            cur_line_h = 0.0;
            pending_space_lh = 0.0;
            has_non_space = false;
            prev_run_frag = None;
            continue;
        }

        if tok.is_space {
            if !has_non_space {
                continue;
            }
            cur_w += tok.width;
            pending_space_lh = pending_space_lh.max(tok.line_height);
            if has_pad {
                if let Some(pf) = prev_run_frag {
                    if pf != tok.frag_idx
                        && !frags_mergeable(&frags[pf as usize], &frags[tok.frag_idx as usize])
                    {
                        prev_run_frag = Some(tok.frag_idx);
                    }
                }
            }
            continue;
        }

        if let Some(max_w) = limit {
            if cur_w + tok.width > max_w + 0.01 {
                if has_non_space {
                    max_line_w = max_line_w.max(cur_trimmed_w + cur_pad_x);
                    total_h += cur_line_h;
                }
                if tok.width > max_w + 0.01 {
                    let frag = &frags[tok.frag_idx as usize];
                    let pad_x = if has_pad && frag.inline_bg.is_some() {
                        frag.inline_pad.left + frag.inline_pad.right
                    } else {
                        0.0
                    };
                    let last_w = measure_broken_token(
                        tok.as_str(&prepared.text_buf),
                        &frag.style,
                        max_w,
                        fonts,
                        tok.line_height,
                        pad_x,
                        &mut total_h,
                        &mut max_line_w,
                    );
                    cur_w = last_w;
                    cur_trimmed_w = last_w;
                    cur_pad_x = pad_x;
                    cur_line_h = tok.line_height;
                    pending_space_lh = 0.0;
                    has_non_space = true;
                    prev_run_frag = Some(tok.frag_idx);
                    continue;
                }
                cur_w = 0.0;
                cur_pad_x = 0.0;
                cur_line_h = 0.0;
                pending_space_lh = 0.0;
                prev_run_frag = None;
            }
        }

        if pending_space_lh > 0.0 {
            cur_line_h = cur_line_h.max(pending_space_lh);
            pending_space_lh = 0.0;
        }

        if has_pad {
            let frag = &frags[tok.frag_idx as usize];
            let merges = prev_run_frag.is_some_and(|pf| {
                pf == tok.frag_idx || frags_mergeable(&frags[pf as usize], frag)
            });
            if !merges {
                if frag.inline_bg.is_some() {
                    cur_pad_x += frag.inline_pad.left + frag.inline_pad.right;
                }
                prev_run_frag = Some(tok.frag_idx);
            }
        }

        cur_w += tok.width;
        cur_trimmed_w = cur_w;
        cur_line_h = cur_line_h.max(tok.line_height);
        has_non_space = true;
    }

    if has_non_space {
        max_line_w = max_line_w.max(cur_trimmed_w + cur_pad_x);
        total_h += cur_line_h;
    }

    prepared.last_measure.set(Some((cache_key, max_line_w, total_h)));
    (max_line_w, total_h)
}

/// Lays out a `PreparedInline` into wrapped, aligned, merged `LaidOutLine`s.
pub fn layout_prepared_inline(
    prepared: &PreparedInline,
    max_width: Option<f32>,
    text_align: TextAlign,
    block_direction: Direction,
    block_unicode_bidi: UnicodeBidi,
    block_white_space: WhiteSpace,
    fonts: &FontRegistry,
) -> InlineLayout {
    if prepared.tokens.is_empty() {
        return InlineLayout {
            width: 0.0,
            height: 0.0,
            lines: Vec::new(),
        };
    }

    let allow_wrap = !matches!(block_white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
    let limit = if allow_wrap {
        max_width.filter(|w| w.is_finite() && *w > 0.0)
    } else {
        None
    };

    let frags = &prepared.fragments;
    let text_buf = &prepared.text_buf;

    let mut raw_lines: Vec<(Vec<CompactToken>, bool)> = Vec::new();
    let mut current: Vec<CompactToken> = Vec::new();
    let mut current_w: f32 = 0.0;

    for &tok in &prepared.tokens {
        if tok.is_newline {
            while matches!(current.last(), Some(t) if t.is_space) {
                current.pop();
            }
            if current.is_empty() {
                current.push(tok);
            }
            raw_lines.push((std::mem::take(&mut current), true));
            current_w = 0.0;
            continue;
        }

        if current.is_empty() && tok.is_space {
            continue;
        }

        if let Some(max_w) = limit {
            if !tok.is_space && current_w + tok.width > max_w + 0.01 {
                if !current.is_empty() {
                    while matches!(current.last(), Some(t) if t.is_space) {
                        current.pop();
                    }
                    raw_lines.push((std::mem::take(&mut current), false));
                    current_w = 0.0;
                }
                if tok.width > max_w + 0.01 {
                    let frag = &frags[tok.frag_idx as usize];
                    let pieces =
                        break_long_compact_token(tok, text_buf, &frag.style, max_w, fonts);
                    let pieces_len = pieces.len();
                    for (idx, piece) in pieces.into_iter().enumerate() {
                        current_w += piece.width;
                        current.push(piece);
                        if idx + 1 < pieces_len {
                            raw_lines.push((std::mem::take(&mut current), false));
                            current_w = 0.0;
                        }
                    }
                    continue;
                }
            }
        }

        current_w += tok.width;
        current.push(tok);
    }

    while matches!(current.last(), Some(t) if t.is_space) {
        current.pop();
    }
    if !current.is_empty() {
        raw_lines.push((current, true));
    }

    // Position runs inside each line and merge adjacent identical-style runs (including spaces!).
    let container_w = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let resolved_align = text_align.resolve(block_direction);
    let block_is_complex =
        block_direction == Direction::Rtl || block_unicode_bidi != UnicodeBidi::Normal;
    let line_needs_complex = block_is_complex || prepared.has_complex_text;
    let mut lines = Vec::with_capacity(raw_lines.len());
    let mut y: f32 = 0.0;
    let mut max_line_w: f32 = 0.0;

    for (line_tokens, is_last_or_hard) in raw_lines {
        let mut line_h: f32 = 0.0;
        let mut max_asc: f32 = 0.0;
        let mut max_desc: f32 = 0.0;
        let mut total_w: f32 = 0.0;
        let mut space_count: usize = 0;

        for t in &line_tokens {
            line_h = line_h.max(t.line_height);
            max_asc = max_asc.max(t.ascent);
            max_desc = max_desc.max(t.descent);
            total_w += t.width;
            if t.is_space {
                space_count += 1;
            }
        }
        let text_box_h = max_asc + max_desc;
        let leading = (line_h - text_box_h).max(0.0);
        let baseline = leading * 0.5 + max_asc;

        let avail = container_w.unwrap_or(total_w);
        let compute_start_x = |w_sum: f32| -> (f32, f32) {
            match resolved_align {
                TextAlign::Left | TextAlign::Start => (0.0, 0.0),
                TextAlign::Center => (((avail - w_sum) * 0.5).max(0.0), 0.0),
                TextAlign::Right | TextAlign::End => ((avail - w_sum).max(0.0), 0.0),
                TextAlign::Justify => {
                    if !is_last_or_hard && space_count > 0 && avail > w_sum {
                        (0.0, (avail - w_sum) / (space_count as f32))
                    } else if block_direction == Direction::Rtl {
                        ((avail - w_sum).max(0.0), 0.0)
                    } else {
                        (0.0, 0.0)
                    }
                }
            }
        };
        let (start_x, extra_space) = compute_start_x(total_w);

        let mut runs: Vec<LaidOutRun> = Vec::new();
        let mut x = start_x;

        for t in line_tokens {
            if t.is_newline {
                continue;
            }
            let frag = &frags[t.frag_idx as usize];
            let tok_str = t.as_str(text_buf);
            let run_w = t.width + if t.is_space { extra_space } else { 0.0 };
            let can_merge = if let Some(prev) = runs.last() {
                extra_space == 0.0
                    && prev.inline_bg == frag.inline_bg
                    && prev.inline_pad == frag.inline_pad
                    && (prev.inline_radius - frag.inline_radius).abs() < 0.01
                    && prev.href == frag.href
                    && prev.anchor_id == frag.anchor_id
                    && prev.struct_node_id == frag.struct_node_id
                    && styles_mergeable(&prev.style, &frag.style)
            } else {
                false
            };

            if can_merge {
                let prev = runs.last_mut().unwrap();
                prev.text.push_str(tok_str);
                prev.width += run_w;
                x += run_w;
            } else {
                let pad_x = if !t.is_space && frag.inline_bg.is_some() {
                    frag.inline_pad.left + frag.inline_pad.right
                } else {
                    0.0
                };
                let v_shift_asc = match frag.style.vertical_align {
                    VerticalAlign::Super => t.ascent + frag.style.font_size * 0.35,
                    VerticalAlign::Sub => t.ascent - frag.style.font_size * 0.2,
                    _ => t.ascent,
                };
                runs.push(LaidOutRun {
                    text: tok_str.to_string(),
                    x,
                    width: run_w + pad_x,
                    ascent: v_shift_asc,
                    descent: t.descent,
                    style: Arc::clone(&frag.style),
                    href: frag.href.clone(),
                    anchor_id: frag.anchor_id.clone(),
                    struct_node_id: frag.struct_node_id,
                    inline_bg: frag.inline_bg,
                    inline_pad: frag.inline_pad,
                    inline_radius: frag.inline_radius,
                    shaped: None,
                });
                x += run_w + pad_x;
            }
        }

        let effective_w = if line_needs_complex && !runs.is_empty() {
            shape_and_reorder_line_runs(
                &mut runs,
                block_direction,
                block_unicode_bidi,
                resolved_align,
                avail,
                is_last_or_hard,
                extra_space,
                fonts,
            )
        } else {
            (x - start_x).max(total_w)
        };

        max_line_w = max_line_w.max(effective_w);
        lines.push(LaidOutLine {
            y,
            height: line_h,
            baseline,
            width: effective_w,
            runs,
        });
        y += line_h;
    }

    InlineLayout {
        width: max_line_w,
        height: y,
        lines,
    }
}

/// Applies line-level UAX #9 BiDi visual reordering and HarfBuzz shaping to `runs`,
/// updating each run's `shaped`, `width`, and `x` coordinates.
#[allow(clippy::too_many_arguments)]
fn shape_and_reorder_line_runs(
    runs: &mut Vec<LaidOutRun>,
    block_direction: Direction,
    block_unicode_bidi: UnicodeBidi,
    resolved_align: TextAlign,
    avail: f32,
    is_last_or_hard: bool,
    justify_extra_space: f32,
    fonts: &FontRegistry,
) -> f32 {
    let block_override = matches!(
        block_unicode_bidi,
        UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
    );

    if runs.len() == 1 {
        let run = &mut runs[0];
        let eff_bidi = if run.style.unicode_bidi != UnicodeBidi::Normal {
            run.style.unicode_bidi
        } else {
            block_unicode_bidi
        };
        let eff_dir = if block_override {
            block_direction
        } else {
            run.style.direction
        };
        if needs_complex_shaping(&run.text, eff_dir, eff_bidi) {
            let cached = fonts.resolve_cached(
                &run.style.font_family,
                run.style.font_size,
                run.style.font_weight,
                run.style.font_italic,
            );
            if let Some(shaped) = shape_run(
                &cached.raw_bytes,
                cached.size_px,
                &run.text,
                eff_dir,
                eff_bidi,
                run.style.letter_spacing,
                run.style.word_spacing,
            ) {
                let pad_x = if run.inline_bg.is_some() {
                    run.inline_pad.left + run.inline_pad.right
                } else {
                    0.0
                };
                run.width = shaped.advance_width + pad_x;
                run.shaped = Some(shaped);
            }
        }
        let total_w = run.width;
        let start_x = match resolved_align {
            TextAlign::Left | TextAlign::Start => 0.0,
            TextAlign::Center => ((avail - total_w) * 0.5).max(0.0),
            TextAlign::Right | TextAlign::End => (avail - total_w).max(0.0),
            TextAlign::Justify => {
                if !is_last_or_hard && justify_extra_space > 0.0 {
                    0.0
                } else if block_direction == Direction::Rtl {
                    (avail - total_w).max(0.0)
                } else {
                    0.0
                }
            }
        };
        run.x = start_x;
        return total_w;
    }

    // Multi-run line: compute line-level UAX #9 BiDi levels, split runs at level boundaries,
    // reorder via Rule L2, shape each directional run with HarfBuzz, and lay out X positions.
    let total_bytes: usize = runs.iter().map(|r| r.text.len()).sum();
    let mut line_text = String::with_capacity(total_bytes);
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for r in runs.iter() {
        let s = line_text.len();
        line_text.push_str(&r.text);
        ranges.push((s, line_text.len()));
    }

    let levels = compute_line_bidi_levels(&line_text, block_direction, block_unicode_bidi);
    let mut leveled: Vec<(LaidOutRun, u8)> = Vec::with_capacity(runs.len());
    let old_runs = std::mem::take(runs);

    for (run, (r_start, r_end)) in old_runs.into_iter().zip(ranges.into_iter()) {
        if r_start == r_end {
            leveled.push((run, if block_direction == Direction::Rtl { 1 } else { 0 }));
            continue;
        }
        let run_override = matches!(
            run.style.unicode_bidi,
            UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
        );
        if block_override || run_override {
            let dir = if run_override {
                run.style.direction
            } else {
                block_direction
            };
            let lvl = match (block_direction, dir) {
                (Direction::Rtl, Direction::Rtl) => 1u8,
                (Direction::Rtl, Direction::Ltr) => 2u8,
                (Direction::Ltr, Direction::Rtl) => 1u8,
                (Direction::Ltr, Direction::Ltr) => 0u8,
            };
            leveled.push((run, lvl));
            continue;
        }

        // Split `run` at BiDi level transitions within `r_start..r_end`.
        let mut sub_start = 0usize;
        let mut cur_lvl = levels[r_start];
        let mut split_points: Vec<(usize, usize, u8)> = Vec::new();
        for (rel_idx, _) in run.text.char_indices().skip(1) {
            let lvl = levels[r_start + rel_idx];
            if lvl != cur_lvl {
                split_points.push((sub_start, rel_idx, cur_lvl));
                sub_start = rel_idx;
                cur_lvl = lvl;
            }
        }
        split_points.push((sub_start, run.text.len(), cur_lvl));

        if split_points.len() == 1 {
            leveled.push((run, split_points[0].2));
        } else {
            for (a, b, lvl) in split_points {
                let mut sub = run.clone();
                sub.text = run.text[a..b].to_string();
                sub.shaped = None;
                leveled.push((sub, lvl));
            }
        }
    }

    reorder_bidi_levels(&mut leveled);

    let mut total_w = 0.0f32;
    for (run, lvl) in &mut leveled {
        let is_rtl = (*lvl & 1) == 1;
        let pad_x = if run.inline_bg.is_some() && run.text.trim().len() == run.text.len() {
            run.inline_pad.left + run.inline_pad.right
        } else if run.inline_bg.is_some() && !run.text.trim().is_empty() {
            run.inline_pad.left + run.inline_pad.right
        } else {
            0.0
        };
        let eff_bidi = if run.style.unicode_bidi != UnicodeBidi::Normal {
            run.style.unicode_bidi
        } else {
            block_unicode_bidi
        };
        if is_rtl || needs_complex_shaping(&run.text, run.style.direction, eff_bidi) {
            let cached = fonts.resolve_cached(
                &run.style.font_family,
                run.style.font_size,
                run.style.font_weight,
                run.style.font_italic,
            );
            if let Some(shaped) = shape_text_harfbuzz(
                &cached.raw_bytes,
                cached.size_px,
                &run.text,
                is_rtl,
                run.style.letter_spacing,
                run.style.word_spacing,
            ) {
                let extra = if justify_extra_space > 0.0 && run.text == " " {
                    justify_extra_space
                } else {
                    0.0
                };
                run.width = shaped.advance_width + pad_x + extra;
                run.shaped = Some(shaped);
            }
        } else if run.shaped.is_none() {
            // Re-measure split non-complex sub-run if it was split from a larger run.
            let cached = fonts.resolve_cached(
                &run.style.font_family,
                run.style.font_size,
                run.style.font_weight,
                run.style.font_italic,
            );
            let extra = if justify_extra_space > 0.0 && run.text == " " {
                justify_extra_space
            } else {
                0.0
            };
            run.width = cached.measure_str_fast(
                &run.text,
                run.style.letter_spacing,
                run.style.word_spacing,
            ) + pad_x
                + extra;
        }
        total_w += run.width;
    }

    let start_x = match resolved_align {
        TextAlign::Left | TextAlign::Start => 0.0,
        TextAlign::Center => ((avail - total_w) * 0.5).max(0.0),
        TextAlign::Right | TextAlign::End => (avail - total_w).max(0.0),
        TextAlign::Justify => {
            if !is_last_or_hard && justify_extra_space > 0.0 {
                0.0
            } else if block_direction == Direction::Rtl {
                (avail - total_w).max(0.0)
            } else {
                0.0
            }
        }
    };

    let mut x = start_x;
    for (mut run, _) in leveled {
        run.x = x;
        x += run.width;
        runs.push(run);
    }

    total_w
}

/// Computes intrinsic minimum and maximum content widths for Taffy sizing.
pub fn measure_inline_intrinsic(
    fragments: &[InlineFragment],
    fonts: &FontRegistry,
) -> (f32, f32) {
    let prepared = prepare_inline(fragments.to_vec(), fonts);
    (prepared.min_content_w, prepared.max_content_w)
}

/// Lays out inline fragments into wrapped, aligned lines within `max_width` (if `Some`).
pub fn layout_inline(
    fragments: &[InlineFragment],
    max_width: Option<f32>,
    text_align: TextAlign,
    block_white_space: WhiteSpace,
    fonts: &FontRegistry,
) -> InlineLayout {
    let block_dir = fragments
        .first()
        .map_or(Direction::Ltr, |f| f.style.direction);
    let block_bidi = fragments
        .first()
        .map_or(UnicodeBidi::Normal, |f| f.style.unicode_bidi);
    let prepared = prepare_inline(fragments.to_vec(), fonts);
    layout_prepared_inline(
        &prepared,
        max_width,
        text_align,
        block_dir,
        block_bidi,
        block_white_space,
        fonts,
    )
}
