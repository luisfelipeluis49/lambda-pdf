use skia_safe::Color;

use crate::css::{
    ComputedStyle, EdgeSizes, TextAlign, TextTransform, VerticalAlign, WhiteSpace,
};
use crate::fonts::FontRegistry;

/// A flattened inline text or break fragment collected from an inline formatting context.
#[derive(Debug, Clone)]
pub struct InlineFragment {
    pub text: String,
    pub style: ComputedStyle,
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
    pub style: ComputedStyle,
    pub href: Option<String>,
    pub anchor_id: Option<String>,
    pub struct_node_id: Option<i32>,
    pub inline_bg: Option<Color>,
    pub inline_pad: EdgeSizes,
    pub inline_radius: f32,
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

#[derive(Debug, Clone)]
struct Token {
    text: String,
    is_space: bool,
    is_newline: bool,
    width: f32,
    ascent: f32,
    descent: f32,
    line_height: f32,
    style: ComputedStyle,
    href: Option<String>,
    anchor_id: Option<String>,
    struct_node_id: Option<i32>,
    inline_bg: Option<Color>,
    inline_pad: EdgeSizes,
    inline_radius: f32,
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
    let resolved = fonts.resolve(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let (mut advance, _) = resolved.font.measure_str(text, None);
    let (_, metrics) = resolved.font.metrics();
    let ascent = (-metrics.ascent).max(style.font_size * 0.8);
    let descent = metrics.descent.max(style.font_size * 0.2);

    if style.letter_spacing.abs() > 0.001 {
        let chars = text.chars().count();
        if chars > 0 {
            advance += style.letter_spacing * (chars as f32);
        }
    }
    if style.word_spacing.abs() > 0.001 {
        let spaces = text.chars().filter(|&c| c == ' ').count();
        advance += style.word_spacing * (spaces as f32);
    }
    (advance.max(0.0), ascent, descent)
}

fn tokenize_fragments(fragments: &[InlineFragment], fonts: &FontRegistry) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut prev_was_collapsible_space = true; // Trim leading collapsible whitespace in block.

    for frag in fragments {
        if frag.is_hard_break {
            let (_, asc, desc) = measure_text_width(" ", &frag.style, fonts);
            tokens.push(Token {
                text: String::new(),
                is_space: false,
                is_newline: true,
                width: 0.0,
                ascent: asc,
                descent: desc,
                line_height: frag.style.line_height.max(asc + desc),
                style: frag.style.clone(),
                href: frag.href.clone(),
                anchor_id: frag.anchor_id.clone(),
                struct_node_id: frag.struct_node_id,
                inline_bg: None,
                inline_pad: EdgeSizes {
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                },
                inline_radius: 0.0,
            });
            prev_was_collapsible_space = true;
            continue;
        }

        let transformed = apply_text_transform(&frag.text, frag.style.text_transform);
        let ws = frag.style.white_space;
        let preserve_newlines = matches!(
            ws,
            WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine
        );
        let preserve_spaces = matches!(ws, WhiteSpace::Pre | WhiteSpace::PreWrap);

        let mut chars = transformed.chars().peekable();
        while let Some(&ch) = chars.peek() {
            if ch == '\r' {
                chars.next();
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if preserve_newlines {
                    let (_, asc, desc) = measure_text_width(" ", &frag.style, fonts);
                    tokens.push(Token {
                        text: String::new(),
                        is_space: false,
                        is_newline: true,
                        width: 0.0,
                        ascent: asc,
                        descent: desc,
                        line_height: frag.style.line_height.max(asc + desc),
                        style: frag.style.clone(),
                        href: frag.href.clone(),
                        anchor_id: frag.anchor_id.clone(),
                        struct_node_id: frag.struct_node_id,
                        inline_bg: None,
                        inline_pad: EdgeSizes {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: 0.0,
                        },
                        inline_radius: 0.0,
                    });
                    prev_was_collapsible_space = true;
                } else if !prev_was_collapsible_space {
                    let (w, asc, desc) = measure_text_width(" ", &frag.style, fonts);
                    tokens.push(make_token(" ".to_string(), true, w, asc, desc, frag));
                    prev_was_collapsible_space = true;
                }
                continue;
            }
            if ch == '\n' {
                chars.next();
                if preserve_newlines {
                    let (_, asc, desc) = measure_text_width(" ", &frag.style, fonts);
                    tokens.push(Token {
                        text: String::new(),
                        is_space: false,
                        is_newline: true,
                        width: 0.0,
                        ascent: asc,
                        descent: desc,
                        line_height: frag.style.line_height.max(asc + desc),
                        style: frag.style.clone(),
                        href: frag.href.clone(),
                        anchor_id: frag.anchor_id.clone(),
                        struct_node_id: frag.struct_node_id,
                        inline_bg: None,
                        inline_pad: EdgeSizes {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: 0.0,
                        },
                        inline_radius: 0.0,
                    });
                    prev_was_collapsible_space = true;
                } else if !prev_was_collapsible_space {
                    let (w, asc, desc) = measure_text_width(" ", &frag.style, fonts);
                    tokens.push(make_token(" ".to_string(), true, w, asc, desc, frag));
                    prev_was_collapsible_space = true;
                }
                continue;
            }

            if ch == ' ' || ch == '\t' {
                if preserve_spaces {
                    let mut run = String::new();
                    while let Some(&c) = chars.peek() {
                        if c == ' ' {
                            run.push(' ');
                            chars.next();
                        } else if c == '\t' {
                            run.push_str("    ");
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let (w, asc, desc) = measure_text_width(&run, &frag.style, fonts);
                    tokens.push(make_token(run, false, w, asc, desc, frag));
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
                        let (w, asc, desc) = measure_text_width(" ", &frag.style, fonts);
                        tokens.push(make_token(" ".to_string(), true, w, asc, desc, frag));
                        prev_was_collapsible_space = true;
                    }
                }
                continue;
            }

            // Collect a non-whitespace word (breaking after '-' or '/' if helpful for long tokens).
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                    break;
                }
                word.push(c);
                chars.next();
                if (c == '-' || c == '/') && word.len() > 1 {
                    break;
                }
            }
            if !word.is_empty() {
                let (w, asc, desc) = measure_text_width(&word, &frag.style, fonts);
                tokens.push(make_token(word, false, w, asc, desc, frag));
                prev_was_collapsible_space = false;
            }
        }
    }

    // Trim trailing collapsible space token.
    while matches!(tokens.last(), Some(t) if t.is_space) {
        tokens.pop();
    }

    tokens
}

fn make_token(
    text: String,
    is_space: bool,
    width: f32,
    ascent: f32,
    descent: f32,
    frag: &InlineFragment,
) -> Token {
    Token {
        text,
        is_space,
        is_newline: false,
        width,
        ascent,
        descent,
        line_height: frag.style.line_height.max(ascent + descent),
        style: frag.style.clone(),
        href: frag.href.clone(),
        anchor_id: frag.anchor_id.clone(),
        struct_node_id: frag.struct_node_id,
        inline_bg: frag.inline_bg,
        inline_pad: frag.inline_pad,
        inline_radius: frag.inline_radius,
    }
}

/// Splits a single overly-long word token across character boundaries to fit `max_width`.
fn break_long_token(tok: &Token, max_width: f32, fonts: &FontRegistry) -> Vec<Token> {
    if tok.width <= max_width || max_width <= 0.0 || tok.text.chars().count() <= 1 {
        return vec![tok.clone()];
    }
    let mut result = Vec::new();
    let mut current = String::new();
    for ch in tok.text.chars() {
        let mut candidate = current.clone();
        candidate.push(ch);
        let (cand_w, _, _) = measure_text_width(&candidate, &tok.style, fonts);
        if cand_w > max_width && !current.is_empty() {
            let (w, asc, desc) = measure_text_width(&current, &tok.style, fonts);
            let mut piece = tok.clone();
            piece.text = std::mem::take(&mut current);
            piece.width = w;
            piece.ascent = asc;
            piece.descent = desc;
            result.push(piece);
        }
        current.push(ch);
    }
    if !current.is_empty() {
        let (w, asc, desc) = measure_text_width(&current, &tok.style, fonts);
        let mut piece = tok.clone();
        piece.text = current;
        piece.width = w;
        piece.ascent = asc;
        piece.descent = desc;
        result.push(piece);
    }
    result
}

/// Computes intrinsic minimum and maximum content widths for Taffy sizing.
pub fn measure_inline_intrinsic(
    fragments: &[InlineFragment],
    fonts: &FontRegistry,
) -> (f32, f32) {
    let tokens = tokenize_fragments(fragments, fonts);
    let mut min_w: f32 = 0.0;
    let mut max_w: f32 = 0.0;
    let mut current_line_w: f32 = 0.0;

    for tok in &tokens {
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
    (min_w, max_w)
}

/// Lays out inline fragments into wrapped, aligned lines within `max_width` (if `Some`).
pub fn layout_inline(
    fragments: &[InlineFragment],
    max_width: Option<f32>,
    text_align: TextAlign,
    block_white_space: WhiteSpace,
    fonts: &FontRegistry,
) -> InlineLayout {
    let tokens = tokenize_fragments(fragments, fonts);
    if tokens.is_empty() {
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

    let mut raw_lines: Vec<(Vec<Token>, bool)> = Vec::new(); // (tokens, ended_by_hard_break)
    let mut current: Vec<Token> = Vec::new();
    let mut current_w: f32 = 0.0;

    for tok in tokens {
        if tok.is_newline {
            while matches!(current.last(), Some(t) if t.is_space) {
                current.pop();
            }
            if current.is_empty() {
                // Preserve empty line height for explicit `<br>` or `\n`.
                current.push(tok);
            }
            raw_lines.push((std::mem::take(&mut current), true));
            current_w = 0.0;
            continue;
        }

        // Skip leading collapsible spaces on wrapped lines.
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
                    let pieces = break_long_token(&tok, max_w, fonts);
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

    // Position runs inside each line and merge adjacent identical-style runs.
    let container_w = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let mut lines = Vec::with_capacity(raw_lines.len());
    let mut y: f32 = 0.0;
    let mut max_line_w: f32 = 0.0;

    for (line_idx, (line_tokens, is_last_or_hard)) in raw_lines.into_iter().enumerate() {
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
        let (start_x, extra_space) = match text_align {
            TextAlign::Left => (0.0, 0.0),
            TextAlign::Center => (((avail - total_w) * 0.5).max(0.0), 0.0),
            TextAlign::Right => ((avail - total_w).max(0.0), 0.0),
            TextAlign::Justify => {
                if !is_last_or_hard && space_count > 0 && avail > total_w {
                    (0.0, (avail - total_w) / (space_count as f32))
                } else {
                    (0.0, 0.0)
                }
            }
        };

        let mut runs: Vec<LaidOutRun> = Vec::new();
        let mut x = start_x;
        let _ = line_idx;

        for t in line_tokens {
            if t.is_newline {
                continue;
            }
            let run_w = t.width + if t.is_space { extra_space } else { 0.0 };
            let can_merge = if let Some(prev) = runs.last() {
                extra_space == 0.0
                    && !t.is_space
                    && prev.inline_bg == t.inline_bg
                    && prev.href == t.href
                    && prev.anchor_id == t.anchor_id
                    && prev.struct_node_id == t.struct_node_id
                    && prev.style.color == t.style.color
                    && (prev.style.font_size - t.style.font_size).abs() < 0.01
                    && prev.style.font_weight == t.style.font_weight
                    && prev.style.font_italic == t.style.font_italic
                    && prev.style.font_family == t.style.font_family
                    && prev.style.text_underline == t.style.text_underline
                    && prev.style.text_line_through == t.style.text_line_through
                    && prev.style.vertical_align == t.style.vertical_align
                    && (prev.style.letter_spacing - t.style.letter_spacing).abs() < 0.01
                    && (prev.style.word_spacing - t.style.word_spacing).abs() < 0.01
            } else {
                false
            };

            if can_merge {
                let prev = runs.last_mut().unwrap();
                prev.text.push_str(&t.text);
                prev.width += run_w;
                x += run_w;
            } else {
                let pad_x = if !t.is_space && t.inline_bg.is_some() {
                    t.inline_pad.left + t.inline_pad.right
                } else {
                    0.0
                };
                let v_shift_asc = match t.style.vertical_align {
                    VerticalAlign::Super => t.ascent + t.style.font_size * 0.35,
                    VerticalAlign::Sub => t.ascent - t.style.font_size * 0.2,
                    _ => t.ascent,
                };
                runs.push(LaidOutRun {
                    text: t.text,
                    x,
                    width: run_w + pad_x,
                    ascent: v_shift_asc,
                    descent: t.descent,
                    style: t.style,
                    href: t.href,
                    anchor_id: t.anchor_id,
                    struct_node_id: t.struct_node_id,
                    inline_bg: t.inline_bg,
                    inline_pad: t.inline_pad,
                    inline_radius: t.inline_radius,
                });
                x += run_w + pad_x;
            }
        }

        let effective_w = (x - start_x).max(total_w);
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
        width: container_w.unwrap_or(max_line_w).min(max_line_w.max(0.0)).max(max_line_w),
        height: y,
        lines,
    }
}
