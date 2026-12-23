use std::cell::Cell;
use std::sync::Arc;

use skia_safe::Color;

use crate::css::{
    ComputedStyle, Direction, EdgeSizes, Length, OverflowWrap, TextAlign, TextTransform,
    UnicodeBidi, VerticalAlign, WhiteSpace, WordBreak,
};
use crate::fonts::{CachedFont, FontRegistry, ResolvedFontSlot, TextFontRuns};
use crate::shaping::{
    build_hb_features, compute_line_bidi_levels, needs_complex_shaping, reorder_bidi_levels,
    shape_run_with_options, shape_text_with_font,
    ShapeOptions, ShapedRun,
};

/// A flattened inline text or break fragment collected from an inline formatting context.
#[derive(Debug, Clone)]
pub struct InlineFragment {
    pub text: String,
    pub style: Arc<ComputedStyle>,
    pub href: Option<Arc<str>>,
    pub anchor_id: Option<Arc<str>>,
    pub is_hard_break: bool,
    pub struct_node_id: Option<i32>,
    /// Inline background of elements like `<code>` or `<mark>`.
    pub inline_bg: Option<Color>,
    /// `left` and `right` are set only on the fragments at the edges of the padded element.
    pub inline_pad: EdgeSizes,
    /// The part of `inline_pad` that is not painted with `inline_bg`.
    pub outer_pad: Option<Box<OuterPadding>>,
    pub inline_radius: f32,
    /// Non-zero group ID for inline BiDi isolate elements (`<bdi>`, `<span dir="...">`).
    pub bidi_group: u32,
}

/// Padding of the elements around a descendant with a background of its own, as in
/// `<a style="padding: 0 9px"><code>x</code></a>`, from the innermost to the outermost.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OuterPadding {
    pub layers: Vec<PaddingLayer>,
}

/// Padding that is painted with `bg`, the background of its element, if any.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaddingLayer {
    pub left: f32,
    pub right: f32,
    pub bg: Option<Color>,
}

impl OuterPadding {
    pub fn left(&self) -> f32 {
        self.layers.iter().map(|l| l.left).sum()
    }

    pub fn right(&self) -> f32 {
        self.layers.iter().map(|l| l.right).sum()
    }

    /// Adds padding around the existing layers.
    pub fn push(&mut self, layer: PaddingLayer) {
        match self.layers.last_mut() {
            Some(last) if last.bg == layer.bg => {
                last.left += layer.left;
                last.right += layer.right;
            }
            _ => self.layers.push(layer),
        }
    }

    /// The layers with only the given sides, or `None` if nothing is left.
    fn sides(&self, left: bool, right: bool) -> Option<Box<Self>> {
        let layers: Vec<_> = self
            .layers
            .iter()
            .map(|l| PaddingLayer {
                left: if left { l.left } else { 0.0 },
                right: if right { l.right } else { 0.0 },
                bg: l.bg,
            })
            .filter(|l| l.left > 0.0 || l.right > 0.0)
            .collect();
        (!layers.is_empty()).then(|| Box::new(Self { layers }))
    }
}

impl InlineFragment {
    /// Whether the text holds more than collapsible spaces and invisible break opportunities.
    pub fn has_words(&self) -> bool {
        let keeps_spaces = matches!(self.style.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
        self.text.chars().any(|c| match c {
            '\u{200B}' | '\u{00AD}' | '\n' | '\r' => false,
            ' ' | '\t' => keeps_spaces,
            _ => true,
        })
    }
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
    pub href: Option<Arc<str>>,
    pub anchor_id: Option<Arc<str>>,
    pub struct_node_id: Option<i32>,
    pub inline_bg: Option<Color>,
    pub inline_pad: EdgeSizes,
    /// The part of `inline_pad.left` / `right` painted without `inline_bg`.
    pub outer_pad: Option<Box<OuterPadding>>,
    pub inline_radius: f32,
    /// Optional explicit font slot when font fallback itemization chose a non-primary face.
    pub font_slot: Option<ResolvedFontSlot>,
    /// Non-zero group ID for inline BiDi isolate elements (`<bdi>`, `<span dir="...">`).
    pub bidi_group: u32,
    /// Optional HarfBuzz-shaped glyph sequence for BiDi / complex scripts / OpenType features.
    /// `None` on the fast LTR ASCII path for zero allocation overhead.
    pub shaped: Option<Box<ShapedRun>>,
    /// Extra width in px after every U+0020 of an unshaped run, from `text-align: justify`.
    pub justify_space: f32,
}

/// A single wrapped line inside an inline formatting context (indivisible during pagination).
#[derive(Debug, Clone)]
pub struct LaidOutLine {
    /// Relative Y offset from the top of the IFC content box.
    pub y: f32,
    pub height: f32,
    /// Baseline Y offset relative to `y`.
    pub baseline: f32,
    /// Width of the line's content, excluding `indent`.
    pub width: f32,
    /// Used `text-indent` in px (non-zero only on the first line, negative when hanging).
    pub indent: f32,
    pub runs: Vec<LaidOutRun>,
}

/// Result of laying out an inline formatting context at a given maximum width.
#[derive(Debug, Clone)]
pub struct InlineLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<LaidOutLine>,
}

const TOK_SPACE: u8 = 1 << 0;
const TOK_NEWLINE: u8 = 1 << 1;
const TOK_SOFT_HYPHEN: u8 = 1 << 2;
const TOK_NOWRAP: u8 = 1 << 3;
/// The token's width includes the left / right padding of its fragment.
const TOK_PAD_LEFT: u8 = 1 << 4;
const TOK_PAD_RIGHT: u8 = 1 << 5;
/// Preserved spaces that hang past the end of a full line instead of wrapping (`pre-wrap`).
const TOK_HANGING: u8 = 1 << 6;

#[derive(Debug, Clone, Copy)]
struct CompactToken {
    frag_idx: u32,
    text_start: u32,
    text_len: u32,
    width: f32,
    ascent: f32,
    descent: f32,
    line_height: f32,
    flags: u8,
}

impl CompactToken {
    #[inline]
    fn as_str<'a>(&self, text_buf: &'a str) -> &'a str {
        let start = self.text_start as usize;
        let end = start + self.text_len as usize;
        &text_buf[start..end]
    }

    #[inline]
    fn is_space(self) -> bool {
        (self.flags & TOK_SPACE) != 0
    }

    #[inline]
    fn is_newline(self) -> bool {
        (self.flags & TOK_NEWLINE) != 0
    }

    #[inline]
    fn has_soft_hyphen(self) -> bool {
        (self.flags & TOK_SOFT_HYPHEN) != 0
    }

    #[inline]
    fn is_nowrap(self) -> bool {
        (self.flags & TOK_NOWRAP) != 0
    }

    /// Whether these are preserved spaces that never start a line because of wrapping.
    #[inline]
    fn is_hanging(self) -> bool {
        (self.flags & (TOK_HANGING | TOK_PAD_LEFT | TOK_PAD_RIGHT)) == TOK_HANGING
    }

    /// Left and right padding included in the width.
    #[inline]
    fn padding(self, frag: &InlineFragment) -> (f32, f32) {
        let on = |flag, pad| if (self.flags & flag) != 0 { pad } else { 0.0 };
        (on(TOK_PAD_LEFT, frag.inline_pad.left), on(TOK_PAD_RIGHT, frag.inline_pad.right))
    }
}

/// Pre-tokenized inline formatting context with cached intrinsic metrics and 1-slot measurement cache.
pub struct PreparedInline {
    fragments: Vec<InlineFragment>,
    text_buf: String,
    tokens: Vec<CompactToken>,
    /// Widest unbreakable piece, including inline padding and the hyphen of a broken soft hyphen.
    /// Lines never wrap in a `nowrap`/`pre` block, so there use `max_content_w` instead.
    pub min_content_w: f32,
    /// Widest line when nothing wraps, including inline padding.
    pub max_content_w: f32,
    pub single_line_height: f32,
    pub has_hard_break: bool,
    pub has_complex_text: bool,
    pub has_fallback_fonts: bool,
    pub has_soft_hyphen: bool,
    /// `text-indent` of the block container (see `set_text_indent`).
    text_indent: Length,
    /// Unindented width of the first line, including inline padding.
    first_line_w: f32,
    /// Address of the node this was collected from, set while measuring table cells.
    pub cache_key: usize,
    last_measure: Cell<Option<((u32, u32), f32, f32)>>,
}

impl PreparedInline {
    /// Frees the text and tokens once the final lines are built from them.
    pub fn release(&mut self) {
        self.fragments = Vec::new();
        self.text_buf = String::new();
        self.tokens = Vec::new();
    }

    /// Applies the block container's `text-indent` and counts it in the intrinsic widths.
    /// Percentages count as 0 there, as in browsers, because the block width is not known yet.
    /// Replaces any indent set before, so a tokenization can be reused with another one.
    pub fn set_text_indent(&mut self, text_indent: Length, fonts: &FontRegistry) {
        if self.text_indent == text_indent {
            return;
        }
        self.text_indent = text_indent;
        self.last_measure.set(None);
        let widths = intrinsic_widths(
            &self.tokens,
            &self.fragments,
            &self.text_buf,
            self.resolve_text_indent(0.0),
            fonts,
        );
        self.min_content_w = widths.min;
        self.max_content_w = widths.max;
    }

    /// Used `text-indent` in px for a block whose content box is `content_w` wide.
    #[inline]
    pub fn resolve_text_indent(&self, content_w: f32) -> f32 {
        self.text_indent.resolve_px(content_w).unwrap_or(0.0)
    }
}

/// Returns `true` if `ch` is a CJK/Kana/Hangul ideographic character allowing mid-word line breaks.
#[inline]
pub fn is_cjk_breakable(ch: char) -> bool {
    let cp = ch as u32;
    if cp < 0x2E80 {
        return false;
    }
    matches!(
        cp,
        0x2E80..=0x2FDF
            | 0x3000..=0x30FF
            | 0x3100..=0x318F
            | 0x31F0..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FA1F
    )
}

/// Kinsoku non-starter characters (forbidden at the start of a wrapped line).
#[inline]
pub fn is_kinsoku_no_start(ch: char) -> bool {
    matches!(
        ch,
        '。' | '、'
            | '.'
            | ','
            | '!'
            | '?'
            | '！'
            | '？'
            | ')'
            | '）'
            | '」'
            | '』'
            | '】'
            | '》'
            | '〉'
            | '：'
            | '；'
            | 'ー'
            | '・'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | '％'
            | ']'
            | '}'
            | ':'
            | ';'
    )
}

/// Kinsoku non-ender characters (forbidden at the end of a wrapped line).
#[inline]
pub fn is_kinsoku_no_end(ch: char) -> bool {
    matches!(
        ch,
        '（' | '「' | '『' | '【' | '《' | '〈' | '(' | '[' | '{' | '￥' | '＄'
    )
}

/// Combining marks that must remain attached to their preceding base character.
#[inline]
pub fn is_combining_mark(ch: char) -> bool {
    let cp = ch as u32;
    if cp < 0x0300 {
        return false;
    }
    matches!(
        cp,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
    )
}

/// White space that CSS collapses (css-text-3 "document white space"). Every other Unicode space,
/// including U+00A0, is content.
#[inline]
pub fn is_css_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// Spaces that forbid a line break on both sides (UAX #14 class GL).
#[inline]
fn is_no_break_space(ch: char) -> bool {
    matches!(ch, '\u{00A0}' | '\u{2007}' | '\u{202F}')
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

fn measure_single_slot(
    slice: &str,
    cached: &CachedFont,
    style: &ComputedStyle,
    use_hb: bool,
    features: &[rustybuzz::Feature],
) -> f32 {
    let shaped = if use_hb { cached.shape_font() } else { None }.and_then(|font| {
        shape_run_with_options(
            font,
            cached.size_px,
            slice,
            style.direction,
            style.unicode_bidi,
            style.letter_spacing,
            style.word_spacing,
            ShapeOptions {
                features,
                replace_missing: cached.replace_missing,
            },
        )
    });
    match shaped {
        Some(run) => run.advance_width,
        None => cached.measure_str_fast(slice, style.letter_spacing, style.word_spacing),
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_token_slice(
    slice: &str,
    style: &ComputedStyle,
    primary_cached: &CachedFont,
    fonts: &FontRegistry,
    has_complex_text: &mut bool,
    has_fallback_fonts: &mut bool,
) -> f32 {
    let has_ot = style.has_opentype_features();
    let complex = has_ot || needs_complex_shaping(slice, style.direction, style.unicode_bidi);
    if complex {
        *has_complex_text = true;
    }

    // Zero-overhead fast path for plain ASCII fully covered by the primary font.
    if !complex
        && slice.is_ascii()
        && primary_cached.all_ascii_covered
        && primary_cached.covers_all_ascii_range
    {
        return primary_cached.measure_str_fast(slice, style.letter_spacing, style.word_spacing);
    }

    let features = if has_ot {
        build_hb_features(style)
    } else {
        Vec::new()
    };

    match fonts.itemize_text(
        slice,
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    ) {
        TextFontRuns::Single(slot) => {
            if slot != primary_cached.slot {
                *has_fallback_fonts = true;
                let alt = fonts.resolve_cached_slot(slot, style.font_size);
                measure_single_slot(slice, &alt, style, complex, &features)
            } else {
                measure_single_slot(slice, primary_cached, style, complex, &features)
            }
        }
        TextFontRuns::Multiple(subruns) => {
            *has_fallback_fonts = true;
            let mut total = 0.0f32;
            for (a, b, slot) in subruns {
                let sub = &slice[a..b];
                let sub_complex =
                    has_ot || needs_complex_shaping(sub, style.direction, style.unicode_bidi);
                if slot == primary_cached.slot {
                    total +=
                        measure_single_slot(sub, primary_cached, style, sub_complex, &features);
                } else {
                    let alt = fonts.resolve_cached_slot(slot, style.font_size);
                    total += measure_single_slot(sub, &alt, style, sub_complex, &features);
                }
            }
            total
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
    let mut dummy_c = false;
    let mut dummy_f = false;
    let advance = measure_token_slice(text, style, &cached, fonts, &mut dummy_c, &mut dummy_f);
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
        && a.white_space == b.white_space
        && a.word_break == b.word_break
        && a.overflow_wrap == b.overflow_wrap
        && a.font_variant_numeric == b.font_variant_numeric
        && a.font_kerning == b.font_kerning
        && a.font_feature_settings == b.font_feature_settings
        && (a.letter_spacing - b.letter_spacing).abs() < 0.01
        && (a.word_spacing - b.word_spacing).abs() < 0.01
}

/// Sorts a `(left, right)` pair, or the padding flags, into `(first, last)` in reading order.
#[inline]
fn reading_order<T>(left: T, right: T, direction: Direction) -> (T, T) {
    if direction == Direction::Rtl { (right, left) } else { (left, right) }
}

/// Counts the padding of inline elements in the width of their first and last word.
#[inline(never)]
fn add_inline_padding(tokens: &mut [CompactToken], fragments: &[InlineFragment]) {
    for group in tokens.chunk_by_mut(|a, b| a.frag_idx == b.frag_idx) {
        let frag = &fragments[group[0].frag_idx as usize];
        let pad = frag.inline_pad;
        if pad.left <= 0.0 && pad.right <= 0.0 {
            continue;
        }
        let is_word = |t: &CompactToken| !t.is_space() && !t.is_newline();
        let Some(first) = group.iter().position(is_word) else {
            continue;
        };
        let last = group.iter().rposition(is_word).unwrap_or(first);
        let (start, end) = reading_order(
            (TOK_PAD_LEFT, pad.left),
            (TOK_PAD_RIGHT, pad.right),
            frag.style.direction,
        );
        for (i, (flag, width)) in [(first, start), (last, end)] {
            group[i].flags |= flag;
            group[i].width += width;
        }
    }
}

/// Keeps the padding of a run only on the pieces at its edges when it is split.
fn split_padding(run: &mut LaidOutRun, is_first: bool, is_last: bool) {
    let direction = run.style.direction;
    let pad = &mut run.inline_pad;
    let (start, end) = reading_order(&mut pad.left, &mut pad.right, direction);
    if !is_first {
        *start = 0.0;
    }
    if !is_last {
        *end = 0.0;
    }
    if let Some(outer) = run.outer_pad.take() {
        let (left, right) = reading_order(is_first, is_last, direction);
        run.outer_pad = outer.sides(left, right);
    }
}

#[inline]
fn hyphen_width_for_frag(frag: &InlineFragment, fonts: &FontRegistry) -> f32 {
    let cached = fonts.resolve_cached(
        &frag.style.font_family,
        frag.style.font_size,
        frag.style.font_weight,
        frag.style.font_italic,
    );
    cached.ascii_widths[(b'-' - 32) as usize] + frag.style.letter_spacing
}

/// Room to keep for the hyphen of a soft hyphen at the end of a word, which is shown only if the
/// next word does not fit on the line.
#[derive(Clone, Copy, Default)]
struct HyphenRoom {
    hyphen_w: f32,
    next_w: f32,
}

impl HyphenRoom {
    fn after(prepared: &PreparedInline, tok_i: usize, fonts: &FontRegistry) -> Self {
        let tok = prepared.tokens[tok_i];
        let next = prepared.tokens.get(tok_i + 1);
        match next.filter(|n| tok.has_soft_hyphen() && !n.is_newline() && !n.is_space()) {
            Some(next) if next.width > 0.0 => Self {
                hyphen_w: hyphen_width_for_frag(&prepared.fragments[tok.frag_idx as usize], fonts),
                next_w: next.width,
            },
            _ => Self::default(),
        }
    }

    /// Width needed after a word that ends at `end`.
    #[inline]
    fn needed(self, end: f32, max_w: f32) -> f32 {
        if end + self.next_w > max_w + 0.01 { self.hyphen_w } else { 0.0 }
    }
}

/// Tokenizes inline fragments ONCE into a compact, zero-style-clone representation.
pub fn prepare_inline(mut fragments: Vec<InlineFragment>, fonts: &FontRegistry) -> PreparedInline {
    let est_text: usize = fragments.iter().map(|f| f.text.len()).sum();
    let mut text_buf = String::with_capacity(est_text);
    let mut tokens: Vec<CompactToken> = Vec::with_capacity((est_text / 5).max(4));
    let mut prev_was_collapsible_space = true; // Trim leading collapsible whitespace in block.
    let mut has_hard_break = false;
    let mut has_complex_text = false;
    let mut has_fallback_fonts = false;
    let mut has_soft_hyphen = false;

    for (frag_i, frag) in fragments.iter().enumerate() {
        let frag_idx = frag_i as u32;
        if frag.style.direction == Direction::Rtl
            || frag.style.unicode_bidi != UnicodeBidi::Normal
            || frag.style.has_opentype_features()
            || frag.bidi_group != 0
        {
            has_complex_text = true;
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
                flags: TOK_NEWLINE,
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
        let frag_nowrap = matches!(ws, WhiteSpace::NoWrap | WhiteSpace::Pre);
        let word_break = frag.style.word_break;
        let space_w = cached.measure_str_fast(" ", ls, ws_sp);

        // Inline `white-space: nowrap` collapses spaces inside the span while keeping
        // the entire non-edge text glued together as a single unbreakable token.
        if ws == WhiteSpace::NoWrap {
            let mut chars = source.chars().peekable();
            // Leading collapsible whitespace.
            let mut had_leading_ws = false;
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                    chars.next();
                    had_leading_ws = true;
                } else {
                    break;
                }
            }
            if had_leading_ws && !prev_was_collapsible_space {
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
                    flags: TOK_SPACE,
                });
                prev_was_collapsible_space = true;
            }
            let start = text_buf.len();
            let mut pending_ws = false;
            for c in chars {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                    pending_ws = true;
                } else if c == '\u{00AD}' || c == '\u{200B}' {
                    // Invisible inside nowrap.
                } else {
                    if pending_ws {
                        text_buf.push(' ');
                        pending_ws = false;
                    }
                    text_buf.push(c);
                }
            }
            if text_buf.len() > start {
                let slice = &text_buf[start..];
                let w = measure_token_slice(
                    slice,
                    &frag.style,
                    &cached,
                    fonts,
                    &mut has_complex_text,
                    &mut has_fallback_fonts,
                );
                tokens.push(CompactToken {
                    frag_idx,
                    text_start: start as u32,
                    text_len: slice.len() as u32,
                    width: w,
                    ascent: asc,
                    descent: desc,
                    line_height,
                    flags: TOK_NOWRAP,
                });
                prev_was_collapsible_space = false;
            }
            if pending_ws && !prev_was_collapsible_space {
                let sp_start = text_buf.len() as u32;
                text_buf.push(' ');
                tokens.push(CompactToken {
                    frag_idx,
                    text_start: sp_start,
                    text_len: 1,
                    width: space_w,
                    ascent: asc,
                    descent: desc,
                    line_height,
                    flags: TOK_SPACE,
                });
                prev_was_collapsible_space = true;
            }
            continue;
        }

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
                        flags: TOK_NEWLINE,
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
                        flags: TOK_SPACE,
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
                        flags: if frag_nowrap { TOK_NOWRAP } else { TOK_HANGING },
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
                            flags: TOK_SPACE,
                        });
                        prev_was_collapsible_space = true;
                    }
                }
                continue;
            }

            // Zero-width space (U+200B) and standalone soft hyphen (U+00AD): break opportunity only.
            if ch == '\u{200B}' || ch == '\u{00AD}' {
                chars.next();
                continue;
            }

            // Ideographic space (U+3000): non-collapsible full-width space + break opportunity.
            if ch == '\u{3000}' {
                chars.next();
                let start = text_buf.len();
                text_buf.push(ch);
                let slice = &text_buf[start..];
                let w = measure_token_slice(
                    slice,
                    &frag.style,
                    &cached,
                    fonts,
                    &mut has_complex_text,
                    &mut has_fallback_fonts,
                );
                tokens.push(CompactToken {
                    frag_idx,
                    text_start: start as u32,
                    text_len: slice.len() as u32,
                    width: w,
                    ascent: asc,
                    descent: desc,
                    line_height,
                    flags: if frag_nowrap { TOK_NOWRAP } else { 0 },
                });
                prev_was_collapsible_space = false;
                continue;
            }

            // Collect a non-whitespace token (honoring CJK kinsoku, word-break, ZWSP, &shy;).
            let start = text_buf.len();
            let mut tok_flags: u8 = if frag_nowrap { TOK_NOWRAP } else { 0 };
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\u{3000}' {
                    break;
                }
                if c == '\u{200B}' {
                    chars.next();
                    break;
                }
                if c == '\u{00AD}' {
                    chars.next();
                    if text_buf.len() > start {
                        tok_flags |= TOK_SOFT_HYPHEN;
                        has_soft_hyphen = true;
                    }
                    break;
                }
                text_buf.push(c);
                chars.next();

                // Always keep combining marks attached to their preceding base character.
                while let Some(&mc) = chars.peek() {
                    if is_combining_mark(mc) {
                        text_buf.push(mc);
                        chars.next();
                    } else {
                        break;
                    }
                }

                if frag_nowrap {
                    continue;
                }

                // UAX #14 LB12/LB12a: no break beside a no-break space, except after a hyphen.
                if is_no_break_space(c)
                    || (c != '-' && chars.peek().is_some_and(|&nc| is_no_break_space(nc)))
                {
                    continue;
                }

                if word_break == WordBreak::BreakAll {
                    if chars.next_if_eq(&'\u{00AD}').is_some() {
                        tok_flags |= TOK_SOFT_HYPHEN;
                        has_soft_hyphen = true;
                    }
                    break;
                }

                if (c == '-' || c == '/') && text_buf.len() - start > 1 {
                    if chars.peek().is_none_or(|&nc| !is_kinsoku_no_start(nc)) {
                        break;
                    }
                    continue;
                }

                if word_break == WordBreak::KeepAll {
                    continue;
                }

                // Normal CJK/Kana/Hangul breaking with Japanese/Chinese kinsoku rules.
                if is_kinsoku_no_end(c) {
                    // Opening bracket / non-ender must stay attached to the following character.
                    continue;
                }

                if is_cjk_breakable(c) {
                    // Attach any trailing kinsoku non-starters (`。、」』）ー` etc.) to this token.
                    while let Some(&nc) = chars.peek() {
                        if is_kinsoku_no_start(nc) {
                            text_buf.push(nc);
                            chars.next();
                            while let Some(&mc) = chars.peek() {
                                if is_combining_mark(mc) {
                                    text_buf.push(mc);
                                    chars.next();
                                } else {
                                    break;
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    if chars.peek().is_some_and(|&nc| is_no_break_space(nc)) {
                        continue;
                    }
                    break;
                }

                // Allow breaking between a non-CJK word and a following CJK character.
                if let Some(&nc) = chars.peek() {
                    if is_cjk_breakable(nc) && !is_kinsoku_no_start(nc) {
                        break;
                    }
                }
            }

            if text_buf.len() > start {
                let slice = &text_buf[start..];
                let w = measure_token_slice(
                    slice,
                    &frag.style,
                    &cached,
                    fonts,
                    &mut has_complex_text,
                    &mut has_fallback_fonts,
                );
                tokens.push(CompactToken {
                    frag_idx,
                    text_start: start as u32,
                    text_len: slice.len() as u32,
                    width: w,
                    ascent: asc,
                    descent: desc,
                    line_height,
                    flags: tok_flags,
                });
                prev_was_collapsible_space = false;
            }
        }
    }

    // Trim trailing collapsible space tokens.
    while matches!(tokens.last(), Some(t) if t.is_space()) {
        tokens.pop();
    }

    add_inline_padding(&mut tokens, &fragments);

    let single_line_height = tokens.iter().fold(0.0f32, |h, t| h.max(t.line_height));
    let widths = intrinsic_widths(&tokens, &fragments, &text_buf, 0.0, fonts);

    // Every block of the document is prepared before the first one is laid out.
    fragments.shrink_to_fit();
    text_buf.shrink_to_fit();
    tokens.shrink_to_fit();

    PreparedInline {
        fragments,
        text_buf,
        tokens,
        min_content_w: widths.min,
        max_content_w: widths.max,
        single_line_height,
        has_hard_break,
        has_complex_text,
        has_fallback_fonts,
        has_soft_hyphen,
        text_indent: Length::Px(0.0),
        first_line_w: widths.first_line,
        cache_key: 0,
        last_measure: Cell::new(None),
    }
}

impl PreparedInline {
    /// Sets the structure element all of the text belongs to.
    pub fn set_struct_node_id(&mut self, struct_node_id: Option<i32>) {
        for frag in &mut self.fragments {
            frag.struct_node_id = struct_node_id;
        }
    }

    /// Reuses this tokenization for freshly collected fragments of the same nodes, whose text and
    /// styles are equal but whose structure and BiDi ids may differ. Hands `fragments` back when
    /// they do not match.
    pub fn with_fragments(
        mut self,
        fragments: Vec<InlineFragment>,
    ) -> Result<Self, Vec<InlineFragment>> {
        let same = self.fragments.len() == fragments.len()
            && self.fragments.iter().zip(&fragments).all(|(a, b)| {
                a.is_hard_break == b.is_hard_break
                    && Arc::ptr_eq(&a.style, &b.style)
                    && a.text == b.text
            });
        if !same {
            return Err(fragments);
        }
        self.fragments = fragments;
        Ok(self)
    }
}

/// `overflow-wrap: anywhere` (and `word-break: break-word`) let a word break between any two
/// characters for intrinsic sizing. `overflow-wrap: break-word` does not.
#[inline]
fn breaks_anywhere(style: &ComputedStyle) -> bool {
    style.overflow_wrap == OverflowWrap::Anywhere || style.word_break == WordBreak::BreakWord
}

fn max_cluster_width(text: &str, style: &ComputedStyle, fonts: &FontRegistry) -> f32 {
    let cached = fonts.resolve_cached(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let mut widest = 0.0f32;
    let mut cluster = 0.0f32;
    for ch in text.chars() {
        let (_, gw) = cached.char_glyph_and_width(ch);
        cluster = if is_combining_mark(ch) {
            cluster + gw
        } else {
            gw + style.letter_spacing
        };
        widest = widest.max(cluster);
    }
    widest
}

/// Whether a line may break between two tokens that touch, with no collapsible space in between.
fn can_break_between(
    prev: CompactToken,
    next: CompactToken,
    fragments: &[InlineFragment],
    text_buf: &str,
) -> bool {
    if prev.is_nowrap() && next.is_nowrap() {
        return false;
    }
    // The tokenizer splits a wrapping fragment only where a break is allowed.
    if prev.frag_idx == next.frag_idx || prev.has_soft_hyphen() {
        return true;
    }
    let (pi, ni) = (prev.frag_idx as usize, next.frag_idx as usize);
    // A zero-width space (or `<wbr>`) leaves no token behind, so look for it in the source text.
    if fragments[pi].text.ends_with('\u{200B}')
        || fragments[ni].text.starts_with('\u{200B}')
        || fragments[pi + 1..ni].iter().any(|f| f.text.contains('\u{200B}'))
    {
        return true;
    }
    let prev_text = prev.as_str(text_buf);
    let (Some(a), Some(b)) = (prev_text.chars().next_back(), next.as_str(text_buf).chars().next())
    else {
        return true;
    };
    if is_no_break_space(a) || (a != '-' && is_no_break_space(b)) {
        return false;
    }
    let is_space = |c: char| matches!(c, ' ' | '\u{3000}');
    if is_space(a) || is_space(b) {
        return true;
    }
    if is_combining_mark(b) || is_kinsoku_no_start(b) || is_kinsoku_no_end(a) {
        return false;
    }
    let breaks = |wb: WordBreak| {
        fragments[pi].style.word_break == wb || fragments[ni].style.word_break == wb
    };
    if breaks(WordBreak::BreakAll) || (matches!(a, '-' | '/') && prev_text.len() > 1) {
        return true;
    }
    !breaks(WordBreak::KeepAll) && (is_cjk_breakable(a) || is_cjk_breakable(b))
}

/// Tokens looked at to find out how far an unbreakable piece extends.
const MAX_GLUED_TOKENS: usize = 256;

/// Width of what must stay on the same line after `tokens[i]`, such as the comma in
/// `<code>x</code>,`, when the line holds `line_w` before it. 0 if the whole piece is wider than
/// `max_w`, so that it breaks anyway.
/// Follows the same rules as `intrinsic_widths`, except that `overflow-wrap: anywhere` keeps a
/// piece together too: it only breaks inside words that fit on no line.
#[inline(never)]
fn glued_width(
    prepared: &PreparedInline,
    i: usize,
    line_w: f32,
    max_w: f32,
    fonts: &FontRegistry,
) -> f32 {
    let frags = &prepared.fragments;
    let tokens = &prepared.tokens;
    let mut prev = tokens[i];
    let budget = max_w + 0.01 - prev.width;
    let mut glued = 0.0f32;
    let mut space: Option<f32> = None;
    for (j, &tok) in tokens.iter().enumerate().skip(i + 1).take(MAX_GLUED_TOKENS) {
        if tok.is_newline() {
            break;
        }
        if tok.is_space() {
            let white_space = frags[tok.frag_idx as usize].style.white_space;
            if !matches!(white_space, WhiteSpace::NoWrap | WhiteSpace::Pre) {
                break;
            }
            space = Some(space.unwrap_or(0.0) + tok.width);
            continue;
        }
        let is_glued = if space.is_some() {
            prev.is_nowrap() && tok.is_nowrap()
        } else {
            !can_break_between(prev, tok, frags, &prepared.text_buf)
        };
        if !is_glued {
            break;
        }
        glued += space.take().unwrap_or(0.0) + tok.width;
        // The piece ends at a soft hyphen. Its hyphen is shown if the next word does not fit,
        // as in the line breaking loops.
        if tok.has_soft_hyphen() {
            let next = tokens.get(j + 1).filter(|n| !n.is_space() && !n.is_newline());
            if next.is_some_and(|n| line_w + tokens[i].width + glued + n.width > max_w + 0.01) {
                glued += hyphen_width_for_frag(&frags[tok.frag_idx as usize], fonts);
            }
        }
        if glued > budget {
            return 0.0;
        }
        prev = tok;
    }
    glued
}

struct IntrinsicWidths {
    min: f32,
    max: f32,
    /// First line when nothing wraps, without `text-indent`.
    first_line: f32,
}

/// Computes the intrinsic widths of a tokenized inline formatting context whose first line is
/// indented by `indent` px.
fn intrinsic_widths(
    tokens: &[CompactToken],
    fragments: &[InlineFragment],
    text_buf: &str,
    indent: f32,
    fonts: &FontRegistry,
) -> IntrinsicWidths {
    let mut min_w = 0.0f32;
    let mut max_w = 0.0f32;
    let mut line_w = indent;
    let mut first_line_w: Option<f32> = None;
    // `text-indent` still to be added to the first unbreakable piece of the first line.
    let mut piece_indent = indent;
    // Current unbreakable piece, and the `nowrap` spaces that follow it.
    let mut piece_w = 0.0f32;
    let mut glued_space_w = 0.0f32;
    let mut has_glued_space = false;
    // Last word of the piece; `None` once a break is allowed.
    let mut prev: Option<CompactToken> = None;

    for (i, &tok) in tokens.iter().enumerate() {
        if tok.is_newline() {
            max_w = max_w.max(line_w);
            first_line_w.get_or_insert(line_w - indent);
            min_w = min_w.max(std::mem::take(&mut piece_indent));
            line_w = 0.0;
            prev = None;
            continue;
        }

        let frag = &fragments[tok.frag_idx as usize];
        line_w += tok.width;

        if tok.is_space() {
            if matches!(frag.style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre) {
                glued_space_w += tok.width;
                has_glued_space = true;
            } else {
                prev = None;
            }
            continue;
        }

        if !tok.is_nowrap() && breaks_anywhere(&frag.style) {
            let cluster_w = max_cluster_width(tok.as_str(text_buf), &frag.style, fonts);
            let (left, right) = tok.padding(frag);
            min_w = min_w.max(cluster_w + left + right + std::mem::take(&mut piece_indent));
            prev = None;
            continue;
        }

        let mut tok_w = tok.width;
        if tok.has_soft_hyphen()
            && tokens.get(i + 1).is_some_and(|n| !n.is_space() && !n.is_newline())
        {
            tok_w += hyphen_width_for_frag(frag, fonts);
        }
        let glued = prev.is_some_and(|p| {
            if has_glued_space {
                p.is_nowrap() && tok.is_nowrap()
            } else {
                !can_break_between(p, tok, fragments, text_buf)
            }
        });
        if glued {
            piece_w += glued_space_w + tok_w;
        } else {
            piece_w = tok_w + std::mem::take(&mut piece_indent);
        }
        min_w = min_w.max(piece_w);
        glued_space_w = 0.0;
        has_glued_space = false;
        prev = Some(tok);
    }
    max_w = max_w.max(line_w);
    IntrinsicWidths {
        // Nothing needs to break at the width of the longest line.
        min: min_w.min(max_w),
        max: max_w,
        first_line: first_line_w.unwrap_or(line_w - indent),
    }
}

/// Single-pass O(L) measurement of a broken overly-long word token (zero heap allocations).
/// Never splits combining marks away from their base character.
/// `line_start` is the `text-indent` already used on the line that receives the first piece.
#[allow(clippy::too_many_arguments)]
fn measure_broken_token(
    tok: CompactToken,
    text_buf: &str,
    frag: &InlineFragment,
    max_width: f32,
    mut line_start: f32,
    hyphen: HyphenRoom,
    fonts: &FontRegistry,
    line_h: f32,
    total_height: &mut f32,
    max_line_w: &mut f32,
) -> f32 {
    let text = tok.as_str(text_buf);
    if max_width <= 0.0 || text.chars().nth(1).is_none() {
        return line_start + tok.width;
    }
    let style = &frag.style;
    let cached = fonts.resolve_cached(
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    );
    let (left, right) = tok.padding(frag);
    let (pad_start, pad_end) = reading_order(left, right, style.direction);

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

    let mut cur_w = pad_start;
    let mut has_cluster = false;
    let mut iter = text.chars().peekable();

    while let Some(ch) = iter.next() {
        let (_, gw) = cached.char_glyph_and_width(ch);
        let mut cluster_w = gw + ls + if ch == ' ' { ws } else { 0.0 };
        while let Some(&mc) = iter.peek() {
            if is_combining_mark(mc) {
                iter.next();
                let (_, mw) = cached.char_glyph_and_width(mc);
                cluster_w += mw;
            } else {
                break;
            }
        }
        if iter.peek().is_none() {
            cluster_w += pad_end;
        }
        let end = line_start + cur_w + cluster_w;
        let hyphen_w = if iter.peek().is_none() { hyphen.needed(end, max_width) } else { 0.0 };
        if has_cluster && (end + hyphen_w).max(0.0) > max_width {
            *max_line_w = (*max_line_w).max(line_start + cur_w.max(0.0));
            *total_height += line_h;
            line_start = 0.0;
            cur_w = cluster_w;
        } else {
            cur_w += cluster_w;
            has_cluster = true;
        }
    }

    line_start + cur_w.max(0.0)
}

/// Single-pass O(L) splitting of an overly-long word token across grapheme boundaries.
/// Never splits combining marks away from their base character.
/// `line_start` is the `text-indent` already used on the line that receives the first piece.
fn break_long_compact_token(
    tok: CompactToken,
    text_buf: &str,
    frag: &InlineFragment,
    max_width: f32,
    mut line_start: f32,
    hyphen: HyphenRoom,
    fonts: &FontRegistry,
) -> Vec<CompactToken> {
    let text = tok.as_str(text_buf);
    if tok.is_nowrap()
        || line_start + tok.width + hyphen.needed(line_start + tok.width, max_width) <= max_width
        || max_width <= 0.0
        || text.chars().nth(1).is_none()
    {
        return vec![tok];
    }

    let style = &frag.style;
    let (left, right) = tok.padding(frag);
    let (pad_start, pad_end) = reading_order(left, right, style.direction);
    let (start_flag, end_flag) = reading_order(TOK_PAD_LEFT, TOK_PAD_RIGHT, style.direction);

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
    let mut cur_w = pad_start;
    let mut has_cluster = false;
    let mut iter = text.char_indices().peekable();

    while let Some((byte_idx, ch)) = iter.next() {
        let (_, gw) = cached.char_glyph_and_width(ch);
        let mut cluster_w = gw + ls + if ch == ' ' { ws } else { 0.0 };
        while let Some(&(_, mc)) = iter.peek() {
            if is_combining_mark(mc) {
                iter.next();
                let (_, mw) = cached.char_glyph_and_width(mc);
                cluster_w += mw;
            } else {
                break;
            }
        }
        if iter.peek().is_none() {
            cluster_w += pad_end;
        }
        let end = line_start + cur_w + cluster_w;
        let hyphen_w = if iter.peek().is_none() { hyphen.needed(end, max_width) } else { 0.0 };
        if has_cluster && (end + hyphen_w).max(0.0) > max_width {
            let mut piece = tok;
            piece.text_start = tok.text_start + piece_start as u32;
            piece.text_len = (byte_idx - piece_start) as u32;
            piece.width = cur_w.max(0.0);
            piece.flags &= !(TOK_SOFT_HYPHEN | end_flag);
            if piece_start > 0 {
                piece.flags &= !start_flag;
            }
            result.push(piece);
            piece_start = byte_idx;
            line_start = 0.0;
            cur_w = cluster_w;
        } else {
            cur_w += cluster_w;
            has_cluster = true;
        }
    }

    if piece_start < text.len() {
        let mut piece = tok;
        piece.text_start = tok.text_start + piece_start as u32;
        piece.text_len = (text.len() - piece_start) as u32;
        piece.width = cur_w.max(0.0);
        if piece_start > 0 {
            piece.flags &= !start_flag;
        }
        result.push(piece);
    }

    result
}

/// Whether `tok`, placed first on a line that already starts at `line_start`, must be split.
/// A word that only overflows because of `text-indent` or its hyphen is split only when
/// `overflow-wrap` allows it.
#[inline]
fn must_break_token(
    tok: CompactToken,
    style: &ComputedStyle,
    max_w: f32,
    line_start: f32,
    hyphen: HyphenRoom,
) -> bool {
    let end = line_start + tok.width;
    !tok.is_nowrap()
        && end + hyphen.needed(end, max_w) > max_w + 0.01
        && (tok.width > max_w + 0.01
            || style.overflow_wrap != OverflowWrap::Normal
            || style.word_break == WordBreak::BreakWord)
}

/// Fast float-only measurement of a `PreparedInline` for Taffy's measure callback.
/// `text_indent` is the used first-line indent in px (see `PreparedInline::resolve_text_indent`).
/// Uses an O(1) unwrapped fast path + 1-slot width cache + zero-allocation wrapping loop.
pub fn measure_prepared_inline(
    prepared: &PreparedInline,
    max_width: Option<f32>,
    text_indent: f32,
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
    let single_line_w = if text_indent == 0.0 {
        prepared.max_content_w
    } else {
        (prepared.first_line_w + text_indent).max(0.0)
    };
    if !prepared.has_hard_break && limit.map_or(true, |mw| single_line_w <= mw + 0.01) {
        return (single_line_w, prepared.single_line_height);
    }

    // 1-slot cache (u32::MAX is NaN so never collides with finite f32::to_bits).
    let cache_key = (limit.map_or(u32::MAX, f32::to_bits), text_indent.to_bits());
    if let Some((k, w, h)) = prepared.last_measure.get() {
        if k == cache_key {
            return (w, h);
        }
    }

    let frags = &prepared.fragments;

    let mut total_h: f32 = 0.0;
    let mut max_line_w: f32 = 0.0;
    let mut cur_w: f32 = text_indent;
    let mut cur_trimmed_w: f32 = 0.0;
    // `cur_trimmed_w` plus preserved spaces, which count unless they hang past the end.
    let mut cur_full_w: f32 = 0.0;
    let mut cur_line_h: f32 = 0.0;
    let mut pending_space_lh: f32 = 0.0;
    let mut has_non_space = false;
    let mut last_non_space_shy: Option<u32> = None;

    let ended_line_w = |full: f32, trimmed: f32| {
        if limit.is_some_and(|max_w| full > max_w + 0.01) { trimmed } else { full }
    };

    for (tok_i, &tok) in prepared.tokens.iter().enumerate() {
        if tok.is_newline() {
            if has_non_space {
                max_line_w = max_line_w.max(ended_line_w(cur_full_w, cur_trimmed_w));
                total_h += cur_line_h;
            } else {
                max_line_w = max_line_w.max(cur_w); // `text-indent` of an empty first line.
                total_h += tok.line_height;
            }
            cur_w = 0.0;
            cur_trimmed_w = 0.0;
            cur_full_w = 0.0;
            cur_line_h = 0.0;
            pending_space_lh = 0.0;
            has_non_space = false;
            last_non_space_shy = None;
            continue;
        }

        if tok.is_space() {
            if !has_non_space {
                continue;
            }
            cur_w += tok.width;
            pending_space_lh = pending_space_lh.max(tok.line_height);
            continue;
        }

        if let Some(max_w) = limit.filter(|_| !tok.is_hanging()) {
            let hyphen = HyphenRoom::after(prepared, tok_i, fonts);
            let glued = glued_width(prepared, tok_i, cur_w, max_w, fonts);
            let needed = tok.width + hyphen.needed(cur_w + tok.width, max_w) + glued;
            if cur_w + needed > max_w + 0.01 {
                if has_non_space {
                    let shy_extra = last_non_space_shy
                        .map_or(0.0, |fi| hyphen_width_for_frag(&frags[fi as usize], fonts));
                    max_line_w = max_line_w.max(cur_trimmed_w + shy_extra);
                    total_h += cur_line_h;
                    cur_w = 0.0;
                }
                let frag = &frags[tok.frag_idx as usize];
                if must_break_token(tok, &frag.style, max_w, cur_w, hyphen) {
                    let last_w = measure_broken_token(
                        tok,
                        &prepared.text_buf,
                        frag,
                        max_w,
                        cur_w,
                        hyphen,
                        fonts,
                        tok.line_height,
                        &mut total_h,
                        &mut max_line_w,
                    );
                    cur_w = last_w;
                    cur_trimmed_w = last_w;
                    cur_full_w = last_w;
                    cur_line_h = tok.line_height;
                    pending_space_lh = 0.0;
                    has_non_space = true;
                    last_non_space_shy = tok.has_soft_hyphen().then_some(tok.frag_idx);
                    continue;
                }
                cur_line_h = 0.0;
                pending_space_lh = 0.0;
            }
        }

        if pending_space_lh > 0.0 {
            cur_line_h = cur_line_h.max(pending_space_lh);
            pending_space_lh = 0.0;
        }

        cur_w += tok.width;
        cur_full_w = cur_w;
        cur_line_h = cur_line_h.max(tok.line_height);
        if !tok.is_hanging() || !has_non_space {
            cur_trimmed_w = cur_w;
            last_non_space_shy = tok.has_soft_hyphen().then_some(tok.frag_idx);
        }
        has_non_space = true;
    }

    if has_non_space {
        max_line_w = max_line_w.max(ended_line_w(cur_full_w, cur_trimmed_w));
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

    let container_w = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let text_indent = prepared.resolve_text_indent(container_w.unwrap_or(0.0));

    let frags = &prepared.fragments;
    let text_buf = &prepared.text_buf;

    // `(tokens, is_last_or_hard, ends_with_visible_soft_hyphen)`
    let mut raw_lines: Vec<(Vec<CompactToken>, bool, bool)> = Vec::new();
    let mut current: Vec<CompactToken> = Vec::new();
    let mut current_w: f32 = text_indent;

    // Preserved spaces that do not fit hang past the end of the line, so they are left out.
    let trim_hanging = |line: &mut Vec<CompactToken>, line_w: f32| {
        if limit.is_some_and(|max_w| line_w > max_w + 0.01) {
            while line.len() > 1 && line.last().is_some_and(|t| t.is_hanging()) {
                line.pop();
            }
        }
    };

    for (tok_i, &tok) in prepared.tokens.iter().enumerate() {
        if tok.is_newline() {
            while matches!(current.last(), Some(t) if t.is_space()) {
                current.pop();
            }
            trim_hanging(&mut current, current_w);
            if current.is_empty() {
                current.push(tok);
            }
            raw_lines.push((std::mem::take(&mut current), true, false));
            current_w = 0.0;
            continue;
        }

        if current.is_empty() && tok.is_space() {
            continue;
        }

        if let Some(max_w) = limit {
            if !tok.is_space() && !tok.is_hanging() {
                let hyphen = HyphenRoom::after(prepared, tok_i, fonts);
                let glued = glued_width(prepared, tok_i, current_w, max_w, fonts);
                let needed = tok.width + hyphen.needed(current_w + tok.width, max_w) + glued;
                if current_w + needed > max_w + 0.01 {
                    if !current.is_empty() {
                        while current.len() > 1
                            && current.last().is_some_and(|t| t.is_space() || t.is_hanging())
                        {
                            current.pop();
                        }
                        let show_shy = current.last().is_some_and(|t| t.has_soft_hyphen());
                        raw_lines.push((std::mem::take(&mut current), false, show_shy));
                        current_w = 0.0;
                    }
                    let frag = &frags[tok.frag_idx as usize];
                    if must_break_token(tok, &frag.style, max_w, current_w, hyphen) {
                        let pieces = break_long_compact_token(
                            tok,
                            text_buf,
                            frag,
                            max_w,
                            current_w,
                            hyphen,
                            fonts,
                        );
                        let pieces_len = pieces.len();
                        for (idx, piece) in pieces.into_iter().enumerate() {
                            current_w += piece.width;
                            current.push(piece);
                            if idx + 1 < pieces_len {
                                raw_lines.push((std::mem::take(&mut current), false, false));
                                current_w = 0.0;
                            }
                        }
                        continue;
                    }
                }
            }
        }

        current_w += tok.width;
        current.push(tok);
    }

    while matches!(current.last(), Some(t) if t.is_space()) {
        current.pop();
    }
    trim_hanging(&mut current, current_w);
    if !current.is_empty() {
        raw_lines.push((current, true, false));
    }

    // Position runs inside each line and merge adjacent identical-style runs (including spaces!).
    let resolved_align = text_align.resolve(block_direction);
    let block_is_complex =
        block_direction == Direction::Rtl || block_unicode_bidi != UnicodeBidi::Normal;
    let line_needs_complex = block_is_complex || prepared.has_complex_text;
    let mut lines = Vec::with_capacity(raw_lines.len());
    let mut y: f32 = 0.0;
    let mut max_line_w: f32 = 0.0;

    for (line_i, (line_tokens, is_last_or_hard, show_shy)) in raw_lines.into_iter().enumerate() {
        // `text-indent` narrows only the first line, not the one after a forced break.
        let indent = if line_i == 0 { text_indent } else { 0.0 };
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
            if t.is_space() {
                space_count += 1;
            }
        }
        let shy_hyphen_w = if show_shy {
            line_tokens
                .last()
                .map_or(0.0, |t| hyphen_width_for_frag(&frags[t.frag_idx as usize], fonts))
        } else {
            0.0
        };
        total_w += shy_hyphen_w;

        let text_box_h = max_asc + max_desc;
        let leading = (line_h - text_box_h).max(0.0);
        let baseline = leading * 0.5 + max_asc;

        let avail = container_w.map_or(total_w, |w| w - indent);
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
        // Justified words stay in one run, painted with wider spaces. Shaping and font fallback
        // position each word themselves. Painting widens every U+0020, so each one must be a space
        // token of its own, unlike those inside a `nowrap` span.
        let merge_justified = !line_needs_complex
            && !prepared.has_fallback_fonts
            && line_tokens.iter().all(|t| {
                let text = t.as_str(text_buf);
                if t.is_space() { text == " " } else { !text.contains(' ') }
            });
        let justify_space = if merge_justified { extra_space } else { 0.0 };

        for t in line_tokens {
            if t.is_newline() {
                continue;
            }
            let frag = &frags[t.frag_idx as usize];
            let tok_str = t.as_str(text_buf);
            let run_w = t.width + if t.is_space() { extra_space } else { 0.0 };
            let (pad_left, pad_right) = t.padding(frag);
            let (pad_start, _) = reading_order(pad_left, pad_right, frag.style.direction);
            let outer_pad = frag
                .outer_pad
                .as_deref()
                .and_then(|outer| outer.sides(pad_left > 0.0, pad_right > 0.0));
            let can_merge = if let Some(prev) = runs.last() {
                let (_, prev_end) =
                    reading_order(prev.inline_pad.left, prev.inline_pad.right, prev.style.direction);
                (extra_space == 0.0 || merge_justified)
                    && prev_end == 0.0
                    && pad_start == 0.0
                    && outer_pad.is_none()
                    && prev.inline_bg == frag.inline_bg
                    && prev.inline_pad.top == frag.inline_pad.top
                    && prev.inline_pad.bottom == frag.inline_pad.bottom
                    && (prev.inline_radius - frag.inline_radius).abs() < 0.01
                    && prev.href == frag.href
                    && prev.anchor_id == frag.anchor_id
                    && prev.struct_node_id == frag.struct_node_id
                    && prev.bidi_group == frag.bidi_group
                    && styles_mergeable(&prev.style, &frag.style)
            } else {
                false
            };

            if can_merge {
                let prev = runs.last_mut().unwrap();
                prev.text.push_str(tok_str);
                prev.width += run_w;
                prev.inline_pad.left += pad_left;
                prev.inline_pad.right += pad_right;
                x += run_w;
            } else {
                let v_shift_asc = match frag.style.vertical_align {
                    VerticalAlign::Super => t.ascent + frag.style.font_size * 0.35,
                    VerticalAlign::Sub => t.ascent - frag.style.font_size * 0.2,
                    _ => t.ascent,
                };
                runs.push(LaidOutRun {
                    text: tok_str.to_string(),
                    x,
                    width: run_w,
                    ascent: v_shift_asc,
                    descent: t.descent,
                    style: Arc::clone(&frag.style),
                    href: frag.href.clone(),
                    anchor_id: frag.anchor_id.clone(),
                    struct_node_id: frag.struct_node_id,
                    inline_bg: frag.inline_bg,
                    inline_pad: EdgeSizes {
                        left: pad_left,
                        right: pad_right,
                        ..frag.inline_pad
                    },
                    outer_pad,
                    inline_radius: frag.inline_radius,
                    font_slot: None,
                    bidi_group: frag.bidi_group,
                    shaped: None,
                    justify_space,
                });
                x += run_w;
            }
        }

        if show_shy {
            if let Some(last_run) = runs.last_mut() {
                last_run.text.push('-');
                last_run.width += shy_hyphen_w;
                x += shy_hyphen_w;
            }
        }

        // Split mixed-script / `unicode-range` runs across fallback fonts when needed.
        if prepared.has_fallback_fonts && !runs.is_empty() {
            itemize_line_runs(&mut runs, fonts, extra_space);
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
        } else if prepared.has_fallback_fonts && !runs.is_empty() {
            let sum_w: f32 = runs.iter().map(|r| r.width).sum();
            let (sx, _) = compute_start_x(sum_w);
            let mut rx = sx;
            for r in &mut runs {
                r.x = rx;
                rx += r.width;
            }
            sum_w
        } else {
            (x - start_x).max(total_w)
        };

        // The runs were aligned inside `avail`. In RTL the indent is on the right, so only LTR moves.
        if indent != 0.0 && block_direction == Direction::Ltr {
            for r in &mut runs {
                r.x += indent;
            }
        }

        // Lines live until the document is painted, so they keep no spare capacity.
        for r in &mut runs {
            r.text.shrink_to_fit();
        }
        runs.shrink_to_fit();
        max_line_w = max_line_w.max(effective_w + indent);
        lines.push(LaidOutLine {
            y,
            height: line_h,
            baseline,
            width: effective_w,
            indent,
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

/// Splits runs in a line whenever characters require different fonts along the CSS fallback chain
/// (e.g., Google Fonts `unicode-range` subsets, mixed Latin + Hebrew/CJK in one `<p>`).
#[inline(never)]
fn itemize_line_runs(runs: &mut Vec<LaidOutRun>, fonts: &FontRegistry, justify_extra_space: f32) {
    let old = std::mem::take(runs);
    runs.reserve(old.len());
    for mut run in old {
        if run.text.is_empty() {
            runs.push(run);
            continue;
        }
        match fonts.itemize_text(
            &run.text,
            &run.style.font_family,
            run.style.font_size,
            run.style.font_weight,
            run.style.font_italic,
        ) {
            TextFontRuns::Single(slot) => {
                run.font_slot = Some(slot);
                runs.push(run);
            }
            TextFontRuns::Multiple(subruns) => {
                let count = subruns.len();
                for (i, (a, b, slot)) in subruns.into_iter().enumerate() {
                    let cached = fonts.resolve_cached_slot(slot, run.style.font_size);
                    let mut sub = run.clone();
                    sub.text = run.text[a..b].to_string();
                    sub.font_slot = Some(slot);
                    sub.shaped = None;
                    split_padding(&mut sub, i == 0, i + 1 == count);
                    let pad_x = sub.inline_pad.left + sub.inline_pad.right;
                    let extra = if justify_extra_space > 0.0 && sub.text == " " {
                        justify_extra_space
                    } else {
                        0.0
                    };
                    sub.width = cached.measure_str_fast(
                        &sub.text,
                        sub.style.letter_spacing,
                        sub.style.word_spacing,
                    ) + pad_x
                        + extra;
                    runs.push(sub);
                }
            }
        }
    }
}

#[inline]
fn resolve_run_cached(run: &LaidOutRun, fonts: &FontRegistry) -> std::rc::Rc<CachedFont> {
    if let Some(slot) = run.font_slot {
        fonts.resolve_cached_slot(slot, run.style.font_size)
    } else {
        fonts.resolve_cached(
            &run.style.font_family,
            run.style.font_size,
            run.style.font_weight,
            run.style.font_italic,
        )
    }
}

#[inline]
fn isolate_prefix_for_run(run: &LaidOutRun, block_direction: Direction) -> Option<char> {
    if run.style.unicode_bidi == UnicodeBidi::Plaintext {
        return Some('\u{2068}'); // FSI
    }
    if run.style.unicode_bidi == UnicodeBidi::Isolate {
        if run.style.direction != block_direction {
            return Some(if run.style.direction == Direction::Rtl {
                '\u{2067}' // RLI
            } else {
                '\u{2066}' // LRI
            });
        }
        return Some('\u{2068}'); // FSI for `<bdi>` with inherited direction
    }
    if run.style.direction != block_direction
        && !matches!(
            run.style.unicode_bidi,
            UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
        )
    {
        return Some(if run.style.direction == Direction::Rtl {
            '\u{2067}' // RLI
        } else {
            '\u{2066}' // LRI
        });
    }
    if run.bidi_group != 0 {
        return Some('\u{2068}');
    }
    None
}

/// Puts the runs of a line in visual order. Reordering can move the first or last run of a padded
/// element inside it, so the padding is moved to the runs that end up at its edges.
#[inline(never)]
fn reorder_padded_runs(mut runs: Vec<(LaidOutRun, u8)>) -> Vec<(LaidOutRun, u8)> {
    if runs.iter().all(|(r, _)| r.inline_pad.left == 0.0 && r.inline_pad.right == 0.0) {
        reorder_bidi_levels(&mut runs);
        return runs;
    }
    // Number the elements that start and end on this line; 0 is everything else.
    let mut elements = vec![0usize; runs.len()];
    let mut sizes = vec![0usize];
    let mut open: Option<usize> = None;
    for i in 0..runs.len() {
        let run = &runs[i].0;
        let (start, end) =
            reading_order(run.inline_pad.left, run.inline_pad.right, run.style.direction);
        if start > 0.0 {
            open = Some(i);
        }
        if end > 0.0 {
            if let Some(first) = open.take() {
                elements[first..=i].fill(sizes.len());
                sizes.push(i + 1 - first);
            }
        }
    }
    let mut tagged: Vec<((LaidOutRun, usize), u8)> =
        runs.into_iter().zip(elements).map(|((run, lvl), e)| ((run, e), lvl)).collect();
    reorder_bidi_levels(&mut tagged);

    // An element split by other text keeps its padding where it is.
    let mut left = 0;
    while left < tagged.len() {
        let element = tagged[left].0 .1;
        let len = tagged[left..].iter().take_while(|((_, e), _)| *e == element).count();
        if element != 0 && len == sizes[element] {
            let mut pad = (0.0f32, 0.0f32);
            let mut outer = OuterPadding::default();
            for ((run, _), _) in &mut tagged[left..left + len] {
                pad.0 += std::mem::take(&mut run.inline_pad.left);
                pad.1 += std::mem::take(&mut run.inline_pad.right);
                if let Some(o) = run.outer_pad.take() {
                    outer.layers.extend(o.layers);
                }
            }
            let first = &mut tagged[left].0 .0;
            first.inline_pad.left = pad.0;
            first.outer_pad = outer.sides(true, len == 1);
            let last = &mut tagged[left + len - 1].0 .0;
            last.inline_pad.right = pad.1;
            if len > 1 {
                last.outer_pad = outer.sides(false, true);
            }
        }
        left += len;
    }
    tagged.into_iter().map(|((run, _), lvl)| (run, lvl)).collect()
}

/// Applies line-level UAX #9 BiDi visual reordering (with `<bdi>` / inline `dir` isolation)
/// and HarfBuzz shaping to `runs`, updating each run's `shaped`, `width`, and `x` coordinates.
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
        let has_ot = run.style.has_opentype_features();
        if has_ot || needs_complex_shaping(&run.text, eff_dir, eff_bidi) {
            let cached = resolve_run_cached(run, fonts);
            let features = if has_ot {
                build_hb_features(&run.style)
            } else {
                Vec::new()
            };
            let shaped = cached.shape_font().and_then(|font| {
                shape_run_with_options(
                    font,
                    cached.size_px,
                    &run.text,
                    eff_dir,
                    eff_bidi,
                    run.style.letter_spacing,
                    run.style.word_spacing,
                    ShapeOptions {
                        features: &features,
                        replace_missing: fonts.replace_missing(),
                    },
                )
            });
            if let Some(shaped) = shaped {
                let pad_x = run.inline_pad.left + run.inline_pad.right;
                run.width = shaped.advance_width + pad_x;
                run.shaped = Some(Box::new(shaped));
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

    // Multi-run line: build UAX #9 line text with LRI/RLI/FSI..PDI isolate controls for
    // `<bdi>` and inline `dir` spans so direction never leaks into adjacent numbers/punctuation.
    let total_bytes: usize = runs.iter().map(|r| r.text.len()).sum();
    let mut line_text = String::with_capacity(total_bytes + runs.len() * 6);
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(runs.len());

    let mut active_iso_group: Option<u32> = None;
    for r in runs.iter() {
        let iso_prefix = isolate_prefix_for_run(r, block_direction);
        let r_group = if r.bidi_group != 0 {
            Some(r.bidi_group)
        } else {
            None
        };

        // Close previous isolate group if leaving it.
        if active_iso_group.is_some() && active_iso_group != r_group {
            line_text.push('\u{2069}'); // PDI
            active_iso_group = None;
        }

        let mut close_immediately = false;
        if active_iso_group.is_none() {
            if let Some(prefix) = iso_prefix {
                line_text.push(prefix);
                if let Some(gid) = r_group {
                    active_iso_group = Some(gid);
                } else {
                    close_immediately = true;
                }
            }
        }

        let s = line_text.len();
        line_text.push_str(&r.text);
        let e = line_text.len();
        ranges.push((s, e));

        if close_immediately {
            line_text.push('\u{2069}'); // PDI
        }
    }
    if active_iso_group.is_some() {
        line_text.push('\u{2069}'); // PDI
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
            let count = split_points.len();
            for (i, (a, b, lvl)) in split_points.into_iter().enumerate() {
                let mut sub = run.clone();
                split_padding(&mut sub, i == 0, i + 1 == count);
                sub.text = run.text[a..b].to_string();
                sub.shaped = None;
                leveled.push((sub, lvl));
            }
        }
    }

    let mut leveled = reorder_padded_runs(leveled);

    let mut total_w = 0.0f32;
    for (run, lvl) in &mut leveled {
        let is_rtl = (*lvl & 1) == 1;
        let eff_bidi = if run.style.unicode_bidi != UnicodeBidi::Normal {
            run.style.unicode_bidi
        } else {
            block_unicode_bidi
        };
        let has_ot = run.style.has_opentype_features();
        let cached = resolve_run_cached(run, fonts);
        let pad_x = run.inline_pad.left + run.inline_pad.right;
        if is_rtl || has_ot || needs_complex_shaping(&run.text, run.style.direction, eff_bidi) {
            let features = if has_ot {
                build_hb_features(&run.style)
            } else {
                Vec::new()
            };
            if let Some(font) = cached.shape_font() {
                if let Some(shaped) = shape_text_with_font(
                    font,
                    cached.size_px,
                    &run.text,
                    is_rtl,
                    run.style.letter_spacing,
                    run.style.word_spacing,
                    &features,
                    fonts.replace_missing(),
                ) {
                    run.width = shaped.advance_width + pad_x;
                    run.shaped = Some(Box::new(shaped));
                }
            }
        } else if run.shaped.is_none() {
            // Re-measure split non-complex sub-run if it was split from a larger run.
            run.width = cached.measure_str_fast(
                &run.text,
                run.style.letter_spacing,
                run.style.word_spacing,
            ) + pad_x;
        }
        total_w += run.width;
    }

    // Shaped runs can be wider or narrower than the words measured to break the line, so the room
    // for justified spaces is only known now.
    if justify_extra_space > 0.0 && avail > total_w {
        let spaces = leveled.iter().filter(|(run, _)| run.text == " ").count();
        let extra = (avail - total_w) / spaces.max(1) as f32;
        for (run, _) in leveled.iter_mut().filter(|(run, _)| run.text == " ") {
            run.width += extra;
            total_w += extra;
        }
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

/// Truncates overflowing lines in `layout` to fit within `max_width`, appending `"…"`
/// (`U+2026`) when CSS `text-overflow: ellipsis` is active.
#[inline(never)]
pub fn apply_ellipsis_to_layout(layout: &mut InlineLayout, max_width: f32, fonts: &FontRegistry) {
    if !max_width.is_finite() || max_width <= 0.0 {
        return;
    }
    let mut new_max_w = 0.0f32;
    for line in &mut layout.lines {
        if line.width + line.indent <= max_width + 0.5 || line.runs.is_empty() {
            new_max_w = new_max_w.max(line.width + line.indent);
            continue;
        }
        let ref_cached = resolve_run_cached(&line.runs[0], fonts);
        let ell_w = ref_cached.measure_str_fast("\u{2026}", 0.0, 0.0);
        let budget = (max_width - line.indent - ell_w).max(0.0);
        // An overflowing line starts at its left edge (0, or the indent in LTR).
        let start_x = line.runs[0].x;

        let mut kept: Vec<LaidOutRun> = Vec::new();
        let mut acc_x = 0.0f32;
        for mut run in std::mem::take(&mut line.runs) {
            if acc_x + run.width <= budget + 0.01 {
                run.x = start_x + acc_x;
                acc_x += run.width;
                kept.push(run);
            } else {
                let cached = resolve_run_cached(&run, fonts);
                let ls = run.style.letter_spacing;
                let ws = run.style.word_spacing;
                let pad_x = run.inline_pad.left + run.inline_pad.right;
                let rem = (budget - acc_x - pad_x).max(0.0);
                let mut cut = 0usize;
                let mut cur = 0.0f32;
                for (byte_idx, ch) in run.text.char_indices() {
                    let (_, gw) = cached.char_glyph_and_width(ch);
                    let step = gw + ls + if ch == ' ' { ws } else { 0.0 };
                    if cur + step > rem + 0.01 {
                        break;
                    }
                    cur += step;
                    cut = byte_idx + ch.len_utf8();
                }
                let trimmed = run.text[..cut].trim_end_matches(is_css_space);
                let mut truncated = trimmed.to_string();
                if cached.has_glyph('\u{2026}') {
                    truncated.push('\u{2026}');
                } else {
                    truncated.push_str("...");
                }
                let w = cached.measure_str_fast(&truncated, ls, ws) + pad_x;
                run.text = truncated;
                run.x = start_x + acc_x;
                run.width = w;
                run.shaped = None;
                acc_x += w;
                kept.push(run);
                break;
            }
        }
        line.runs = kept;
        line.width = acc_x;
        new_max_w = new_max_w.max(acc_x + line.indent);
    }
    layout.width = new_max_w;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn justified_words_share_one_run_that_fills_the_line() {
        let fonts = FontRegistry::new();
        let text = "one two three four five six seven eight nine ten eleven twelve";
        let frag = make_frag(text, ComputedStyle::default());
        let layout = layout_inline(
            &[frag],
            Some(200.0),
            TextAlign::Justify,
            WhiteSpace::Normal,
            &fonts,
        );
        assert!(layout.lines.len() > 2);
        let (last, full) = layout.lines.split_last().unwrap();
        for line in full {
            assert_eq!(line.runs.len(), 1);
            let run = &line.runs[0];
            assert!(run.justify_space > 0.0);
            assert!((run.width - 200.0).abs() < 0.1, "{}", run.width);
            // What the painter advances: the natural width plus the extra of each space.
            let cached = resolve_run_cached(run, &fonts);
            let painted = cached.measure_str_fast(&run.text, 0.0, run.justify_space);
            assert!((painted - 200.0).abs() < 0.1, "{painted}");
        }
        assert_eq!(last.runs[0].justify_space, 0.0);
    }

    #[test]
    fn justified_line_does_not_widen_spaces_inside_nowrap() {
        let fonts = FontRegistry::new();
        let nowrap = ComputedStyle { white_space: WhiteSpace::NoWrap, ..Default::default() };
        let frags = [
            make_frag("one two three ", ComputedStyle::default()),
            make_frag("10 000 000 EUR", nowrap),
            make_frag(" four five six seven eight nine ten eleven", ComputedStyle::default()),
        ];
        let layout =
            layout_inline(&frags, Some(230.0), TextAlign::Justify, WhiteSpace::Normal, &fonts);
        let line = layout.lines.iter().find(|l| l.runs.iter().any(|r| r.text.contains("10 000")));
        let line = line.unwrap();
        let mut x = 0.0f32;
        for run in &line.runs {
            assert!((run.x - x).abs() < 0.1, "{:?} starts at {} not {x}", run.text, run.x);
            let cached = resolve_run_cached(run, &fonts);
            let painted = cached.measure_str_fast(&run.text, 0.0, run.justify_space);
            if run.text != " " {
                assert!((painted - run.width).abs() < 0.1, "{:?}: {painted} {}", run.text, run.width);
            }
            x += run.width;
        }
        assert!((x - 230.0).abs() < 0.1, "line is justified: {x}");
    }

    /// A soft hyphen shows its hyphen when the line breaks there, also in columns so narrow that
    /// the parts of the word break too, and the hyphen stays inside the column.
    #[test]
    fn soft_hyphens_fit_in_narrow_columns() {
        let fonts = FontRegistry::new();
        let base = ComputedStyle::default();
        let styles = [
            ComputedStyle { overflow_wrap: OverflowWrap::Anywhere, ..base.clone() },
            ComputedStyle { overflow_wrap: OverflowWrap::BreakWord, ..base.clone() },
            ComputedStyle { word_break: WordBreak::BreakAll, ..base.clone() },
        ];
        let parts = ["Donau", "dampf", "schiff"];
        for (i, style) in styles.into_iter().enumerate() {
            let p = prepare_inline(vec![make_frag(&parts.join("\u{AD}"), style)], &fonts);
            for w in (18..160).map(|w| w as f32) {
                let (mw, mh) = measure_prepared_inline(&p, Some(w), 0.0, true, &fonts);
                let out = layout_prepared_inline(
                    &p, Some(w), TextAlign::Left, Direction::Ltr, UnicodeBidi::Normal,
                    WhiteSpace::Normal, &fonts,
                );
                let lines: Vec<String> = out.lines.iter()
                    .map(|l| l.runs.iter().map(|r| r.text.as_str()).collect()).collect();
                let at = format!("style {i}, width {w}: {lines:?}");
                assert!((mh - out.height).abs() < 0.01 && (mw - out.width).abs() < 0.05, "{at}");
                assert!(out.width <= w + 0.05, "{at}: {}", out.width);
                // Letters before each line break, and whether the line has a hyphen.
                let mut letters = 0;
                for line in &lines[..lines.len() - 1] {
                    let text = line.trim_end_matches('-');
                    letters += text.len();
                    let at_soft_hyphen = letters == 5 || letters == 10;
                    assert_eq!(text.len() < line.len(), at_soft_hyphen, "{at}");
                }
                assert_eq!(lines.concat().replace('-', ""), parts.concat(), "{at}");
            }
        }
    }

    /// Lays out padded text at many widths. The measuring pass, the final lines and the painted
    /// runs must agree, and every element must have its padding exactly once.
    #[test]
    fn inline_padding_is_counted_once_everywhere() {
        let fonts = FontRegistry::new();
        let normal = ComputedStyle::default();
        let rtl = ComputedStyle { direction: Direction::Rtl, ..normal.clone() };
        let nowrap = ComputedStyle { white_space: WhiteSpace::NoWrap, ..normal.clone() };
        let bold = ComputedStyle { font_weight: 700, ..normal.clone() };
        let kern = ComputedStyle { font_kerning: crate::css::FontKerning::Normal, ..normal.clone() };
        let anywhere = ComputedStyle { overflow_wrap: OverflowWrap::Anywhere, ..normal.clone() };
        let break_all = ComputedStyle { word_break: WordBreak::BreakAll, ..normal.clone() };
        let pre_wrap = ComputedStyle { white_space: WhiteSpace::PreWrap, ..normal.clone() };
        let rtl_pre = ComputedStyle { white_space: WhiteSpace::PreWrap, ..rtl.clone() };
        // `(text, style, left padding, right padding)`
        type Case<'a> = Vec<(&'a str, &'a ComputedStyle, f32, f32)>;
        let cases: Vec<(&str, Case<'_>)> = vec![
            ("words", vec![("one ", &normal, 0., 0.), ("two three", &normal, 9., 5.), (" four five", &normal, 0., 0.)]),
            ("spaces", vec![("one", &normal, 0., 0.), (" two three ", &normal, 9., 5.), ("four", &normal, 0., 0.)]),
            ("nested", vec![("a ", &normal, 0., 0.), ("b ", &normal, 9., 0.), ("c", &bold, 0., 0.), (" d", &normal, 0., 5.), (" e", &normal, 0., 0.)]),
            ("glued", vec![("see ", &normal, 0., 0.), ("code", &normal, 9., 5.), (", or ", &normal, 0., 0.), ("more", &bold, 9., 5.), (").", &normal, 0., 0.)]),
            ("nowrap", vec![("one ", &normal, 0., 0.), ("two three", &nowrap, 9., 5.), (", four", &normal, 0., 0.)]),
            ("shy", vec![("one ", &normal, 0., 0.), ("hy\u{AD}phen\u{AD}ation", &normal, 9., 5.), (" two", &normal, 0., 0.)]),
            ("shy anywhere", vec![("one ", &normal, 0., 0.), ("hy\u{AD}phen\u{AD}ation", &anywhere, 9., 5.), (" two", &normal, 0., 0.)]),
            ("shy break-all", vec![("one ", &normal, 0., 0.), ("hy\u{AD}phen\u{AD}ation", &break_all, 9., 5.), (" two", &normal, 0., 0.)]),
            ("long", vec![("one ", &normal, 0., 0.), ("abcdefghijklmnopqrstuvwxyz", &anywhere, 9., 5.), (" two", &normal, 0., 0.)]),
            ("kern", vec![("AV one ", &kern, 0., 0.), ("To two", &kern, 9., 5.), (" three four", &kern, 0., 0.)]),
            ("fallback", vec![("one ", &normal, 0., 0.), ("a\u{2713}b \u{4E2D}c", &normal, 9., 5.), (" three", &normal, 0., 0.)]),
            ("mixed", vec![("one ", &normal, 0., 0.), ("\u{5D0}\u{5D1} ab \u{5D2}", &normal, 9., 5.), (" three", &normal, 0., 0.)]),
            ("pre-wrap", vec![("one  two ", &pre_wrap, 0., 0.), ("three four", &pre_wrap, 9., 5.), (" five six ", &pre_wrap, 0., 0.)]),
            ("rtl pre-wrap", vec![("\u{5D0}\u{5D1} \u{5D0} ", &rtl_pre, 0., 0.), ("two \u{5D2}\u{5D3} three", &rtl_pre, 9., 5.), (" \u{5D4}\u{5D5} \u{5D0}", &rtl_pre, 0., 0.)]),
            ("rtl mixed spaces", vec![("\u{5D0}\u{5D1} \u{5D0} \u{5D2} ", &rtl, 0., 0.), ("two \u{5D2} three", &rtl_pre, 9., 5.), (" \u{5D4}\u{5D5} \u{5D0} four \u{5D1}", &rtl, 0., 0.)]),
            ("rtl", vec![("\u{5D0}\u{5D1} ", &rtl, 0., 0.), ("two \u{5D2}\u{5D3} three", &rtl, 9., 5.), (" \u{5D4}\u{5D5}", &rtl, 0., 0.)]),
        ];
        let aligns = [TextAlign::Left, TextAlign::Right, TextAlign::Center, TextAlign::Justify];
        for (name, case) in &cases {
            let block_dir = case[0].1.direction;
            for indent in [0.0, 12.0] {
                let frags = case.iter().map(|&(text, style, left, right)| {
                    let mut frag = make_frag(text, style.clone());
                    frag.inline_pad.left = left;
                    frag.inline_pad.right = right;
                    if left + right > 0.0 {
                        frag.inline_bg = Some(Color::RED);
                        // A third belongs to an element around the one with the background.
                        let (left, right, bg) = (left / 3.0, right / 3.0, Some(Color::BLUE));
                        let layers = vec![PaddingLayer { left, right, bg }];
                        frag.outer_pad = Some(Box::new(OuterPadding { layers }));
                    }
                    frag
                });
                let mut prepared = prepare_inline(frags.collect(), &fonts);
                prepared.set_text_indent(Length::Px(indent), &fonts);
                let total = |i: usize| -> f32 {
                    case.iter().map(|c| if i == 0 { c.2 } else { c.3 }).sum()
                };
                let mut widths: Vec<f32> = (3..60).map(|i| i as f32 * 7.3).collect();
                widths.extend([prepared.min_content_w, prepared.max_content_w]);
                for (w, align) in widths.iter().flat_map(|&w| aligns.map(|a| (w, a))) {
                    let at = format!("{name}, indent {indent}, width {w}, {align:?}");
                    let (mw, mh) = measure_prepared_inline(&prepared, Some(w), indent, true, &fonts);
                    let out = layout_prepared_inline(
                        &prepared, Some(w), align, block_dir, UnicodeBidi::Normal,
                        WhiteSpace::Normal, &fonts,
                    );
                    assert!((mh - out.height).abs() < 0.01, "{at}: height {mh} {}", out.height);
                    // Shaping whole runs kerns across spaces, which single words do not have.
                    if align == TextAlign::Left && *name != "kern" {
                        assert!((mw - out.width).abs() < 0.05, "{at}: width {mw} {}", out.width);
                    }
                    let (mut left, mut right) = (0.0, 0.0);
                    let (mut outer_left, mut outer_right) = (0.0, 0.0);
                    for line in &out.lines {
                        if w >= prepared.min_content_w {
                            assert!(line.width + line.indent <= w + 0.5, "{at}: {}", line.width);
                            assert!(!line.runs[0].text.starts_with([',', ')']), "{at}");
                        }
                        let sum: f32 = line.runs.iter().map(|r| r.width).sum();
                        assert!((sum - line.width).abs() < 0.05 || align == TextAlign::Justify, "{at}: {sum} {}", line.width);
                        for pair in line.runs.windows(2) {
                            assert!((pair[0].x + pair[0].width - pair[1].x).abs() < 0.05, "{at}");
                        }
                        let end = line.runs.last().map_or(0.0, |r| r.x + r.width);
                        if w >= prepared.min_content_w {
                            assert!(end <= w + 0.5, "{at}: ends at {end}");
                        }
                        for run in &line.runs {
                            left += run.inline_pad.left;
                            right += run.inline_pad.right;
                            if let Some(outer) = run.outer_pad.as_deref() {
                                assert!(outer.left() <= run.inline_pad.left + 0.01, "{at}");
                                assert!(outer.right() <= run.inline_pad.right + 0.01, "{at}");
                                outer_left += outer.left();
                                outer_right += outer.right();
                            }
                        }
                    }
                    assert_eq!((left, right), (total(0), total(1)), "{at}");
                    let outer = (total(0) / 3.0 - outer_left, total(1) / 3.0 - outer_right);
                    assert!(outer.0.abs() < 0.01 && outer.1.abs() < 0.01, "{at}: {outer:?}");
                }
            }
        }
    }

    fn make_frag(text: &str, style: ComputedStyle) -> InlineFragment {
        InlineFragment {
            text: text.to_string(),
            style: Arc::new(style),
            href: None,
            anchor_id: None,
            is_hard_break: false,
            struct_node_id: None,
            inline_bg: None,
            inline_pad: EdgeSizes::default(),
            outer_pad: None,
            inline_radius: 0.0,
            bidi_group: 0,
        }
    }

    #[test]
    fn preserved_spaces_hang_at_the_end_of_a_wrapped_line() {
        let fonts = FontRegistry::new();
        let style = ComputedStyle { white_space: WhiteSpace::PreWrap, ..Default::default() };
        let frag = make_frag("  one two  three four five six seven", style);
        for w in 40..260 {
            let layout = layout_inline(
                &[frag.clone()], Some(w as f32), TextAlign::Left, WhiteSpace::PreWrap, &fonts,
            );
            let text: Vec<&str> = layout.lines.iter().map(|l| l.runs[0].text.as_str()).collect();
            assert!(text[0].starts_with("  "), "{w}: {text:?}");
            assert!(text[1..].iter().all(|t| !t.starts_with(' ')), "{w}: {text:?}");
        }
    }

    /// Text with no break opportunity between two elements stays on one line: with
    /// `overflow-wrap: anywhere`, which breaks inside words only when nothing else fits, and up to
    /// a soft hyphen, whose hyphen needs room too.
    #[test]
    fn glued_pieces_wrap_together() {
        let fonts = FontRegistry::new();
        let normal = ComputedStyle::default();
        let anywhere = ComputedStyle { overflow_wrap: OverflowWrap::Anywhere, ..normal.clone() };
        let break_word = ComputedStyle { word_break: WordBreak::BreakWord, ..normal.clone() };
        let bold = ComputedStyle { font_weight: 700, ..normal.clone() };
        let cases: Vec<(Vec<(&str, &ComputedStyle)>, &str, &str)> = vec![
            (vec![("see the ", &anywhere), ("thing", &anywhere), (", which", &anywhere)], "thing", ","),
            (vec![("see the ", &break_word), ("thing", &break_word), (", which", &break_word)], "thing", ","),
            (vec![("one ", &normal), ("a", &bold), ("hy\u{AD}phen", &normal)], "a", "hy"),
        ];
        for (case, before, after) in &cases {
            let frags: Vec<InlineFragment> =
                case.iter().map(|&(text, style)| make_frag(text, style.clone())).collect();
            let prepared = prepare_inline(frags.clone(), &fonts);
            let mut w = prepared.min_content_w.max(prepared.max_content_w - 80.0);
            while w < prepared.max_content_w {
                let layout =
                    layout_inline(&frags, Some(w), TextAlign::Left, WhiteSpace::Normal, &fonts);
                for pair in layout.lines.windows(2) {
                    let ends = pair[0].runs.last().is_some_and(|r| r.text.ends_with(before));
                    let starts = pair[1].runs[0].text.starts_with(after);
                    assert!(!(ends && starts), "{before}|{after} split at width {w}");
                }
                w += 0.5;
            }
        }
    }

    #[test]
    fn cjk_kinsoku_wrapping_and_keep_all() {
        let fonts = FontRegistry::new();
        let mut style = ComputedStyle::default();
        style.font_size = 16.0;

        // Japanese sentence with kinsoku non-starters (`。`, `、`, `」`) and non-ender (`「`).
        let jp = "日本語の「テスト」文章です。長いテキストも折り返されます、はい。";
        let layout = layout_inline(
            &[make_frag(jp, style.clone())],
            Some(90.0),
            TextAlign::Left,
            WhiteSpace::Normal,
            &fonts,
        );
        assert!(
            layout.lines.len() >= 3,
            "Expected CJK paragraph to wrap into multiple lines, got {}",
            layout.lines.len()
        );
        for line in &layout.lines {
            let line_text: String = line.runs.iter().map(|r| r.text.as_str()).collect();
            if let Some(first) = line_text.chars().next() {
                assert!(
                    !is_kinsoku_no_start(first),
                    "Kinsoku non-starter '{}' must not start line '{}'",
                    first,
                    line_text
                );
            }
            if let Some(last) = line_text.chars().last() {
                assert!(
                    !is_kinsoku_no_end(last),
                    "Kinsoku non-ender '{}' must not end line '{}'",
                    last,
                    line_text
                );
            }
        }

        // `word-break: keep-all` keeps a CJK token intact (no mid-word token splits).
        let mut keep_style = style;
        keep_style.word_break = WordBreak::KeepAll;
        let prep_keep = prepare_inline(vec![make_frag("日本語テスト", keep_style)], &fonts);
        assert_eq!(prep_keep.tokens.len(), 1);
    }

    #[test]
    fn soft_hyphen_invisible_when_unbroken_and_renders_hyphen_when_broken() {
        let fonts = FontRegistry::new();
        let mut style = ComputedStyle::default();
        style.font_size = 16.0;
        let word = "super\u{00AD}califragilistic";

        // Wide box: fits on one line, soft hyphen is completely invisible.
        let wide = layout_inline(
            &[make_frag(word, style.clone())],
            Some(400.0),
            TextAlign::Left,
            WhiteSpace::Normal,
            &fonts,
        );
        assert_eq!(wide.lines.len(), 1);
        let wide_text: String = wide.lines[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(wide_text, "supercalifragilistic");

        // Narrow box: breaks at `&shy;` and emits trailing `-` on line 1.
        let narrow = layout_inline(
            &[make_frag(word, style)],
            Some(95.0),
            TextAlign::Left,
            WhiteSpace::Normal,
            &fonts,
        );
        assert!(narrow.lines.len() >= 2);
        let first_line: String = narrow.lines[0]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect();
        assert_eq!(first_line, "super-");
        let second_line: String = narrow.lines[1]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect();
        assert!(second_line.starts_with("califragilistic") || second_line.starts_with("cali"));
    }

    #[test]
    fn bdi_isolation_prevents_rtl_leaking_into_adjacent_numbers() {
        let fonts = FontRegistry::new();
        let base_style = ComputedStyle::default();
        let mut bdi_style = ComputedStyle::default();
        bdi_style.unicode_bidi = UnicodeBidi::Isolate;

        let mut f_bdi = make_frag("שלום", bdi_style);
        f_bdi.bidi_group = 1;
        let frags = vec![
            make_frag("User ", base_style.clone()),
            f_bdi,
            make_frag(": 3 points", base_style),
        ];
        let layout = layout_inline(
            &frags,
            Some(400.0),
            TextAlign::Left,
            WhiteSpace::Normal,
            &fonts,
        );
        assert_eq!(layout.lines.len(), 1);
        let runs = &layout.lines[0].runs;
        let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
        // With FSI..PDI isolation, `: 3 points` stays LTR AFTER `שלום`, not dragged before it!
        assert_eq!(texts, vec!["User ", "שלום", ": 3 points"]);
        assert!(runs[0].x < runs[1].x && runs[1].x < runs[2].x);
    }

    fn indented(html_text: &str, style: &ComputedStyle, indent: Length) -> PreparedInline {
        let fonts = FontRegistry::new();
        let mut frags = Vec::new();
        for (i, part) in html_text.split("<br>").enumerate() {
            if i > 0 {
                let mut br = make_frag("", style.clone());
                br.is_hard_break = true;
                frags.push(br);
            }
            frags.push(make_frag(part, style.clone()));
        }
        let mut prepared = prepare_inline(frags, &fonts);
        prepared.set_text_indent(indent, &fonts);
        prepared
    }

    fn lay(p: &PreparedInline, w: f32, align: TextAlign, dir: Direction) -> InlineLayout {
        let fonts = FontRegistry::new();
        layout_prepared_inline(
            p,
            Some(w),
            align,
            dir,
            UnicodeBidi::Normal,
            WhiteSpace::Normal,
            &fonts,
        )
    }

    fn line_left(line: &LaidOutLine) -> f32 {
        line.runs.iter().map(|r| r.x).fold(f32::INFINITY, f32::min)
    }

    fn line_right(line: &LaidOutLine) -> f32 {
        line.runs
            .iter()
            .map(|r| r.x + r.width)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    #[test]
    fn text_indent_moves_only_the_first_line_for_every_alignment() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.05, "{a} != {b}");
        let mut st = ComputedStyle::default();
        st.font_size = 16.0;
        let text = "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi";

        for (indent, px) in [
            (Length::Px(60.0), 60.0),
            (Length::Px(-24.0), -24.0),
            (Length::Percent(10.0), 30.0),
            (Length::Calc { px: 5.0, pct: 10.0 }, 35.0),
        ] {
            let p = indented(text, &st, indent);
            let l = lay(&p, 300.0, TextAlign::Left, Direction::Ltr);
            assert!(l.lines.len() >= 2);
            near(line_left(&l.lines[0]), px);
            near(line_left(&l.lines[1]), 0.0);
            assert!(line_right(&l.lines[0]) <= 300.05);

            // Justified: both edges of the first line stay on the box, minus the indent.
            let l = lay(&p, 300.0, TextAlign::Justify, Direction::Ltr);
            near(line_left(&l.lines[0]), px);
            near(line_right(&l.lines[0]), 300.0);
            near(line_left(&l.lines[1]), 0.0);
        }

        // A forced break does not start a new indented line.
        let p = indented("ab<br>ab", &st, Length::Px(60.0));
        let l = lay(&p, 300.0, TextAlign::Left, Direction::Ltr);
        near(line_left(&l.lines[0]), 60.0);
        near(line_left(&l.lines[1]), 0.0);
        let l = lay(&p, 300.0, TextAlign::Center, Direction::Ltr);
        near(line_left(&l.lines[0]) - line_left(&l.lines[1]), 30.0);
        let l = lay(&p, 300.0, TextAlign::Right, Direction::Ltr);
        near(line_right(&l.lines[0]), 300.0);
        near(line_right(&l.lines[1]), 300.0);
        let p = indented("<br>ab", &st, Length::Px(60.0));
        let l = lay(&p, 300.0, TextAlign::Left, Direction::Ltr);
        near(line_left(&l.lines[1]), 0.0);

        // Lines re-positioned by HarfBuzz shaping (OpenType features) or font fallback.
        let mut ot = st.clone();
        ot.font_kerning = crate::css::FontKerning::None;
        for p in [
            indented(text, &ot, Length::Px(60.0)),
            indented("Alpha \u{5e9}\u{5dc} beta gamma delta epsilon zeta eta theta iota", &st, Length::Px(60.0)),
        ] {
            assert!(p.has_complex_text || p.has_fallback_fonts);
            let l = lay(&p, 200.0, TextAlign::Left, Direction::Ltr);
            near(line_left(&l.lines[0]), 60.0);
            near(line_left(&l.lines[1]), 0.0);
        }
    }

    #[test]
    fn text_indent_is_on_the_right_in_rtl() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.05, "{a} != {b}");
        let mut st = ComputedStyle::default();
        st.direction = Direction::Rtl;
        let shalom = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
        let p = indented(&format!("{shalom}<br>{shalom}"), &st, Length::Px(60.0));
        let l = lay(&p, 300.0, TextAlign::Start, Direction::Rtl);
        near(line_right(&l.lines[0]), 240.0);
        near(line_right(&l.lines[1]), 300.0);
        let l = lay(&p, 300.0, TextAlign::Left, Direction::Rtl);
        near(line_left(&l.lines[0]), 0.0);
        let l = lay(&p, 300.0, TextAlign::Center, Direction::Rtl);
        near(line_left(&l.lines[1]) - line_left(&l.lines[0]), 30.0);

        let p = indented(&format!("{shalom} ").repeat(20), &st, Length::Px(-20.0));
        let l = lay(&p, 300.0, TextAlign::Start, Direction::Rtl);
        near(line_right(&l.lines[0]), 320.0);
        near(line_right(&l.lines[1]), 300.0);
    }

    #[test]
    fn text_indent_counts_in_intrinsic_widths() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} != {b}");
        let fonts = FontRegistry::new();
        let st = ComputedStyle::default();
        let w = |t: &str| measure_text_width(t, &st, &fonts).0;

        let p = indented("ab cdefgh", &st, Length::Px(60.0));
        near(p.min_content_w, 60.0 + w("ab"));
        near(p.max_content_w, 60.0 + w("ab cdefgh"));
        let p = indented("abcdefgh cd", &st, Length::Px(-20.0));
        near(p.min_content_w, w("abcdefgh") - 20.0);
        near(p.max_content_w, w("abcdefgh cd") - 20.0);
        // The widest line or word is not the first one.
        let p = indented("ab<br>abcdefgh", &st, Length::Px(-20.0));
        near(p.min_content_w, w("abcdefgh"));
        near(p.max_content_w, w("abcdefgh"));
        // Percentages count as 0; the px part of calc() does not.
        let p = indented("ab cd", &st, Length::Percent(10.0));
        near(p.max_content_w, w("ab cd"));
        let p = indented("ab cd", &st, Length::Calc { px: 30.0, pct: 10.0 });
        near(p.max_content_w, 30.0 + w("ab cd"));
    }

    /// Taffy sizes the box with `measure_prepared_inline`, so it has to wrap like the real layout.
    #[test]
    fn text_indent_measure_agrees_with_layout() {
        let fonts = FontRegistry::new();
        let mut st = ComputedStyle::default();
        st.font_size = 16.0;
        let mut break_word = st.clone();
        break_word.overflow_wrap = OverflowWrap::BreakWord;
        let mut rtl = st.clone();
        rtl.direction = Direction::Rtl;
        for style in [&st, &break_word, &rtl] {
            for text in [
                "Alpha beta gamma delta epsilon zeta eta theta",
                "wonderful day",
                "Donaudampfschifffahrtsgesellschaft und mehr",
                "super\u{ad}cali\u{ad}fragilistic word",
                "ab<br>gamma delta epsilon",
                "<br>gamma delta",
                "x",
            ] {
                for indent in [
                    Length::Px(0.0),
                    Length::Px(60.0),
                    Length::Px(-30.0),
                    Length::Px(-500.0),
                    Length::Px(160.0),
                    Length::Percent(25.0),
                    Length::Percent(-10.0),
                    Length::Calc { px: -8.0, pct: 50.0 },
                ] {
                    let p = indented(text, style, indent);
                    for w in (20..420).step_by(17).map(|w| w as f32) {
                        let l = layout_prepared_inline(
                            &p,
                            Some(w),
                            TextAlign::Start,
                            style.direction,
                            UnicodeBidi::Normal,
                            WhiteSpace::Normal,
                            &fonts,
                        );
                        let px = p.resolve_text_indent(w);
                        let (mw, mh) = measure_prepared_inline(&p, Some(w), px, true, &fonts);
                        let ctx = format!("{text:?} {indent:?} w={w}");
                        assert!((l.height - mh).abs() < 0.01, "{ctx}: {} vs {mh}", l.height);
                        assert!((l.width.max(0.0) - mw).abs() < 0.05, "{ctx}: {} vs {mw}", l.width);
                    }
                }
            }
        }
    }

    #[test]
    fn text_indent_splits_a_word_on_the_first_line_only_when_allowed() {
        let mut st = ComputedStyle::default();
        st.font_size = 16.0;
        let first = |l: &InlineLayout| -> String {
            l.lines[0].runs.iter().map(|r| r.text.as_str()).collect()
        };
        // Fits a normal line but not the indented one: overflows, as in browsers.
        let p = indented("wonderful day", &st, Length::Px(60.0));
        let l = lay(&p, 100.0, TextAlign::Left, Direction::Ltr);
        assert_eq!(first(&l), "wonderful");
        st.overflow_wrap = OverflowWrap::BreakWord;
        let p = indented("wonderful day", &st, Length::Px(60.0));
        let l = lay(&p, 100.0, TextAlign::Left, Direction::Ltr);
        assert!(first(&l).len() < "wonderful".len());
        // No room at all on the first line: one character, then full-width lines.
        let p = indented("wonderful day", &st, Length::Px(160.0));
        let l = lay(&p, 100.0, TextAlign::Left, Direction::Ltr);
        assert_eq!(first(&l), "w");
        assert_eq!(line_left(&l.lines[1]), 0.0);
    }

    #[test]
    fn text_indent_is_kept_by_text_overflow_ellipsis() {
        let fonts = FontRegistry::new();
        let mut st = ComputedStyle::default();
        st.white_space = WhiteSpace::NoWrap;
        let p = indented("Alpha beta gamma delta epsilon", &st, Length::Px(60.0));
        let mut l = layout_prepared_inline(
            &p,
            Some(150.0),
            TextAlign::Left,
            Direction::Ltr,
            UnicodeBidi::Normal,
            WhiteSpace::NoWrap,
            &fonts,
        );
        apply_ellipsis_to_layout(&mut l, 150.0, &fonts);
        assert!((line_left(&l.lines[0]) - 60.0).abs() < 0.01);
        assert!(line_right(&l.lines[0]) <= 150.01);
        assert!(l.lines[0].runs.last().unwrap().text.ends_with('\u{2026}'));
    }

    #[test]
    fn intrinsic_widths_follow_break_opportunities() {
        let fonts = FontRegistry::new();
        let normal = ComputedStyle::default();
        let mut nowrap = normal.clone();
        nowrap.white_space = WhiteSpace::NoWrap;
        let mut anywhere = normal.clone();
        anywhere.overflow_wrap = OverflowWrap::Anywhere;
        let min = |frags: &[(&str, &ComputedStyle)]| {
            let frags = frags.iter().map(|(t, s)| make_frag(t, (*s).clone())).collect();
            prepare_inline(frags, &fonts).min_content_w
        };
        let width = |text: &str| measure_text_width(text, &normal, &fonts).0;
        let assert_min = |frags: &[(&str, &ComputedStyle)], text: &str| {
            let (got, want) = (min(frags), width(text));
            assert!((got - want).abs() < 0.05, "{frags:?}: {got} != {want} ({text})", frags = frags.iter().map(|f| f.0).collect::<Vec<_>>());
        };

        assert_min(&[("a longest word", &normal)], "longest");
        assert_min(&[("all on one line", &nowrap)], "all on one line");
        // `nowrap` text stays in one piece across nested elements, and no further.
        assert_min(&[("x ", &normal), ("R$ ", &nowrap), ("12.516,65", &nowrap), (" yy", &normal)], "R$ 12.516,65");
        // Without a space or another opportunity, an element boundary is not a break.
        assert_min(&[("Total", &normal), (": 12", &normal)], "Total:");
        assert_min(&[("12,00", &nowrap), (".", &normal)], "12,00.");
        assert_min(&[("co-", &normal), ("operate", &normal)], "operate");
        assert_min(&[("long", &normal), ("\u{200B}", &normal), ("word", &normal)], "word");
        assert_min(&[("mmmm", &anywhere)], "m");
        // A broken soft hyphen paints a hyphen.
        assert_min(&[("hyphen\u{00AD}at", &normal)], "hyphen-");

        let mut badge = make_frag("two words", nowrap.clone());
        badge.inline_bg = Some(Color::RED);
        badge.inline_pad.left = 6.0;
        badge.inline_pad.right = 5.0;
        let prepared = prepare_inline(vec![badge], &fonts);
        assert!((prepared.min_content_w - width("two words") - 11.0).abs() < 0.05);
        assert!((prepared.max_content_w - prepared.min_content_w).abs() < 0.05);
    }
}
