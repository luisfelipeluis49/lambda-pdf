use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use base64::Engine;
use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo};
use taffy::prelude::*;

use crate::css::{
    AlignItems, BackgroundImage, BorderCollapse, BorderSide, BorderStyle, BreakValue,
    ComputedStyle, Display, EdgeSizes, FlexDirection, FlexWrap, GridLine, GridTrack,
    JustifyContent, Length, ListStyleType, Overflow, Position, StyleCache, StyledNode,
    TextAlign, VerticalAlign, WhiteSpace,
};
use crate::fonts::FontRegistry;
use crate::html::DomNodeKind;
use crate::inline::{
    apply_ellipsis_to_layout, is_css_space, layout_prepared_inline, measure_prepared_inline,
    prepare_inline, InlineFragment, InlineLayout, OuterPadding, PaddingLayer, PreparedInline,
};
use crate::paginate::{BreakCandidate, RepeatableTableHeader};
use crate::svg::{decode_svg_data_uri, looks_like_svg_bytes, parse_svg, ParsedSvg};

#[derive(Clone)]
pub struct DecodedImage {
    pub image: Image,
    pub natural_width: f32,
    pub natural_height: f32,
}

#[derive(Clone)]
pub enum FormControl {
    TextInput {
        text: String,
        is_placeholder: bool,
    },
    Checkbox {
        checked: bool,
    },
    Radio {
        checked: bool,
    },
    Button {
        label: String,
    },
    Select {
        selected_text: String,
    },
    Textarea {
        text: String,
        is_placeholder: bool,
    },
    Progress {
        value: f32,
        max: f32,
    },
    Meter {
        value: f32,
        min: f32,
        max: f32,
        low: Option<f32>,
        high: Option<f32>,
        optimum: Option<f32>,
    },
}

#[derive(Clone)]
pub enum BoxContent {
    Container,
    InlineText(InlineLayout),
    Image(DecodedImage),
    Svg(Arc<ParsedSvg>),
    Hr,
    FormControl(FormControl),
}

/// PDF `/Scope` of a table header cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderScope {
    Column,
    Row,
}

#[derive(Debug, Clone)]
pub struct StructureEntry {
    pub node_id: i32,
    pub pdf_type: &'static str,
    pub alt: Option<String>,
    pub lang: Option<String>,
    pub col_span: Option<i32>,
    pub row_span: Option<i32>,
    pub bbox: Option<[f32; 4]>,
    /// Cells a `TH` applies to.
    pub scope: Option<HeaderScope>,
    pub children: Vec<StructureEntry>,
}

#[derive(Clone)]
pub struct LaidOutBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub content_x: f32,
    pub content_y: f32,
    pub content_width: f32,
    pub content_height: f32,
    pub style: Arc<ComputedStyle>,
    /// Element name, or `#text`, `#anon`, `#other` (an element without special handling).
    pub tag: &'static str,
    pub anchor_id: Option<String>,
    pub href: Option<String>,
    pub struct_node_id: Option<i32>,
    pub list_marker: Option<String>,
    pub list_marker_struct_id: Option<i32>,
    pub content: BoxContent,
    pub background_media: Option<DecodedMedia>,
    pub children: Vec<LaidOutBox>,
    /// Marks a `<thead>` container box so the renderer can re-draw it on table continuation pages.
    pub table_header_id: Option<usize>,
    /// Marks a `<tfoot>` container box so the renderer can re-draw it on split table pages.
    pub table_footer_id: Option<usize>,
    /// Exact vertical bounds of this box's own visual output (including outset shadows, list markers, inline lines).
    pub self_min_y: f32,
    pub self_max_y: f32,
    /// Exact vertical bounds of this box + all descendants (respecting overflow clipping and transforms).
    pub paint_min_y: f32,
    pub paint_max_y: f32,
    /// Pre-sorted child paint order when children have non-monotonic `z_index` (empty = natural `0..len` order).
    pub paint_order: Vec<u32>,
}

pub struct LayoutOutput {
    pub root: LaidOutBox,
    pub fixed_boxes: Vec<LaidOutBox>,
    pub total_height: f32,
    pub break_candidates: Vec<BreakCandidate>,
    pub table_headers: Vec<RepeatableTableHeader>,
    pub structure_root: StructureEntry,
}

#[derive(Clone)]
pub enum DecodedMedia {
    Raster(DecodedImage),
    Svg(Arc<ParsedSvg>),
}

#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<(u64, u64, usize), Option<DecodedMedia>>,
    svg_entries: HashMap<(u64, u64, usize), Option<Arc<ParsedSvg>>>,
}

impl ImageCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn key_for(src: &str) -> (u64, u64, usize) {
        let mut h1 = DefaultHasher::new();
        src.hash(&mut h1);
        let mut h2 = DefaultHasher::new();
        let bytes = src.as_bytes();
        let prefix = &bytes[..bytes.len().min(64)];
        let suffix = &bytes[bytes.len().saturating_sub(64)..];
        prefix.hash(&mut h2);
        suffix.hash(&mut h2);
        (h1.finish(), h2.finish(), bytes.len())
    }

    fn decode_media(&mut self, src: &str, images: &HashMap<String, String>) -> Option<DecodedMedia> {
        let key = Self::key_for(src);
        if let Some(cached) = self.entries.get(&key) {
            return cached.clone();
        }

        let decoded: Option<DecodedMedia> = if let Some(svg_xml) = decode_svg_data_uri(src) {
            parse_svg(&svg_xml).map(|s| DecodedMedia::Svg(Arc::new(s)))
        } else if let Some(rest) = src.strip_prefix("data:") {
            rest.split_once(";base64,")
                .and_then(|(_, b64_part)| decode_base64_fast(b64_part))
                .and_then(|bytes| decode_image_bytes(&bytes).map(DecodedMedia::Raster))
        } else if let Some(b64) = images.get(src) {
            decode_base64_fast(b64).and_then(|bytes| {
                if looks_like_svg_bytes(&bytes) {
                    std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(parse_svg)
                        .map(|s| DecodedMedia::Svg(Arc::new(s)))
                } else {
                    decode_image_bytes(&bytes).map(DecodedMedia::Raster)
                }
            })
        } else {
            None
        };

        self.entries.insert(key, decoded.clone());
        decoded
    }

    fn decode_svg_xml(&mut self, xml: &str) -> Option<Arc<ParsedSvg>> {
        let key = Self::key_for(xml);
        if let Some(cached) = self.svg_entries.get(&key) {
            return cached.clone();
        }
        let parsed = parse_svg(xml).map(Arc::new);
        self.svg_entries.insert(key, parsed.clone());
        parsed
    }
}

fn decode_base64_fast(b64: &str) -> Option<Vec<u8>> {
    if !b64.bytes().any(|b| b.is_ascii_whitespace()) {
        base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .ok()
    } else {
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(clean.as_bytes())
            .ok()
    }
}

/// Hashes node addresses, which only need their bits spread out.
#[derive(Default)]
struct NodeHasher(u64);

impl std::hash::Hasher for NodeHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_usize(b as usize);
        }
    }

    fn write_usize(&mut self, n: usize) {
        self.0 = (self.0 ^ n as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(26);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// Map keyed by the address of a `StyledNode`, which does not move during layout.
type NodeMap<V> = HashMap<usize, V, std::hash::BuildHasherDefault<NodeHasher>>;

struct LayoutEngine<'a, 'c> {
    fonts: &'a FontRegistry,
    images: &'a HashMap<String, String>,
    image_cache: &'c mut ImageCache,
    want_structure: bool,
    page_content_w: f32,
    page_content_h: f32,
    next_struct_id: i32,
    next_table_id: usize,
    next_bidi_group: u32,
    break_candidates: Vec<BreakCandidate>,
    table_headers: Vec<RepeatableTableHeader>,
    fixed_boxes: Vec<LaidOutBox>,
    /// Set while `measure_cell_content` builds a throwaway tree: `position: fixed` is skipped and
    /// nested tables are measured instead of laid out.
    measuring: bool,
    /// Set while an element with a structure entry encloses the node being built, so that its
    /// content is tagged when painted.
    in_tagged: bool,
    /// Structure element whose inline content is being collected, and whether its own text needs
    /// `Span`s (see `has_tagged_inline`).
    span_text: (Option<i32>, bool),
    /// Set inside an `aria-hidden` element, whose untagged content stays an artifact.
    in_hidden: bool,
    /// Set for the next box built when its container stretches it (a grid or a flex column), so
    /// that a table without a width fills that container.
    stretch_next: bool,
    /// Inline contexts tokenized while measuring table cells, by node address, until the real
    /// layout takes them, so that no text is tokenized twice.
    prepared_cache: NodeMap<Box<PreparedInline>>,
    /// Content `(min, max)` widths of the cells of measured nested tables, by node address.
    cell_widths_cache: NodeMap<(f32, f32)>,
    styles: StyleCache,
}

impl<'a, 'c> LayoutEngine<'a, 'c> {
    fn new(
        fonts: &'a FontRegistry,
        images: &'a HashMap<String, String>,
        want_structure: bool,
        page_content_w: f32,
        page_content_h: f32,
        image_cache: &'c mut ImageCache,
    ) -> Self {
        Self {
            fonts,
            images,
            image_cache,
            want_structure,
            page_content_w: page_content_w.max(1.0),
            page_content_h: page_content_h.max(1.0),
            next_struct_id: 1,
            next_table_id: 1,
            next_bidi_group: 1,
            break_candidates: Vec::new(),
            table_headers: Vec::new(),
            fixed_boxes: Vec::new(),
            measuring: false,
            in_tagged: false,
            in_hidden: false,
            span_text: (None, false),
            stretch_next: false,
            prepared_cache: NodeMap::default(),
            cell_widths_cache: NodeMap::default(),
            styles: StyleCache::default(),
        }
    }

    /// Tokenizes the inline content collected from `node`, reusing the table measuring pass.
    fn prepare_inline(
        &mut self,
        node: &StyledNode,
        mut frags: Vec<InlineFragment>,
        text_indent: Length,
    ) -> Box<PreparedInline> {
        let key = std::ptr::from_ref(node) as usize;
        if !self.measuring && !self.prepared_cache.is_empty() {
            if let Some(cached) = self.prepared_cache.remove(&key) {
                match cached.with_fragments(frags) {
                    Ok(mut prepared) => {
                        prepared.set_text_indent(text_indent, self.fonts);
                        return Box::new(prepared);
                    }
                    Err(unused) => frags = unused,
                }
            }
        }
        let mut prepared = prepare_inline(frags, self.fonts);
        prepared.set_text_indent(text_indent, self.fonts);
        prepared.cache_key = key;
        Box::new(prepared)
    }

    fn alloc_struct_id(&mut self) -> i32 {
        let id = self.next_struct_id;
        self.next_struct_id += 1;
        id
    }

    /// Id of a `P` for content that no tagged element encloses, which PDF/UA forbids leaving
    /// untagged. `None` when the content already has an id, or should not be tagged.
    fn fallback_paragraph(&mut self, struct_id: Option<i32>) -> Option<i32> {
        (self.want_structure && !self.in_tagged && !self.in_hidden && !self.measuring && struct_id.is_none())
            .then(|| self.alloc_struct_id())
    }

    fn alloc_bidi_group(&mut self) -> u32 {
        let id = self.next_bidi_group;
        self.next_bidi_group = self.next_bidi_group.wrapping_add(1).max(1);
        id
    }

    fn decode_media(&mut self, src: &str) -> Option<DecodedMedia> {
        self.image_cache.decode_media(src, self.images)
    }

    fn decode_svg_xml(&mut self, xml: &str) -> Option<Arc<ParsedSvg>> {
        self.image_cache.decode_svg_xml(xml)
    }

    fn resolve_background_media(&mut self, style: &ComputedStyle) -> Option<DecodedMedia> {
        let BackgroundImage::Url(url) = style.background_image.as_ref()? else {
            return None;
        };
        self.image_cache.decode_media(url, self.images)
    }
}

const MAX_IMAGE_DIM: u32 = 8192;
const MAX_IMAGE_PIXELS: u64 = 25_000_000;
const MAX_IMAGE_RASTER_BYTES: usize = 64 * 1024 * 1024;

#[inline(never)]
pub(crate) fn parse_exif_orientation(exif: &[u8]) -> Option<u16> {
    let data = if exif.starts_with(b"Exif\0\0") {
        &exif[6..]
    } else {
        exif
    };
    if data.len() < 8 {
        return None;
    }
    let le = match &data[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let b: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
        Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
        Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    if read_u16(2)? != 42 {
        return None;
    }
    let ifd_off = read_u32(4)? as usize;
    let count = read_u16(ifd_off)? as usize;
    for i in 0..count.min(256) {
        let entry = ifd_off + 2 + i * 12;
        if read_u16(entry)? == 0x0112 {
            let orient = read_u16(entry + 8)?;
            if (1..=8).contains(&orient) {
                return Some(orient);
            }
        }
    }
    None
}

#[inline(never)]
fn apply_exif_orientation(rgba: &[u8], w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
    let (w, h) = (w as usize, h as usize);
    let swap = matches!(orientation, 5 | 6 | 7 | 8);
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                8 => (y, w - 1 - x),
                _ => (x, y),
            };
            let si = (y * w + x) * 4;
            let di = (ny * nw + nx) * 4;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    (out, nw as u32, nh as u32)
}

pub(crate) fn decode_image_bytes(bytes: &[u8]) -> Option<DecodedImage> {
    // 1. Try Skia's built-in encoded image decoders (PNG, JPEG, GIF) first:
    //    preserves compressed streams directly in PDF output.
    let data = Data::new_copy(bytes);
    if let Some(img) = Image::from_encoded(data) {
        let w = img.width();
        let h = img.height();
        if w > 0
            && h > 0
            && (w as u32) <= MAX_IMAGE_DIM
            && (h as u32) <= MAX_IMAGE_DIM
            && (w as u64).saturating_mul(h as u64) <= MAX_IMAGE_PIXELS
        {
            return Some(DecodedImage {
                image: img,
                natural_width: w as f32,
                natural_height: h as f32,
            });
        }
        return None;
    }

    // 2. Pure-Rust WebP decoder (`RIFF....WEBP`, VP8/VP8L/alpha + EXIF orientation) -> Skia RGBA raster.
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if let Ok(mut decoder) = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)) {
            let orientation = decoder
                .exif_metadata()
                .ok()
                .flatten()
                .and_then(|exif| parse_exif_orientation(&exif))
                .unwrap_or(1);
            let (w, h) = decoder.dimensions();
            let has_alpha = decoder.has_alpha();
            let pixels = (w as u64).saturating_mul(h as u64);
            if w > 0
                && h > 0
                && w <= MAX_IMAGE_DIM
                && h <= MAX_IMAGE_DIM
                && pixels <= MAX_IMAGE_PIXELS
            {
                let rgba_bytes = (pixels as usize).saturating_mul(4);
                if rgba_bytes <= MAX_IMAGE_RASTER_BYTES {
                    if let Some(buf_size) = decoder.output_buffer_size() {
                        if buf_size <= MAX_IMAGE_RASTER_BYTES {
                            let mut raw = vec![0u8; buf_size];
                            if decoder.read_image(&mut raw).is_ok() {
                                let mut rgba: Vec<u8> = if has_alpha {
                                    raw
                                } else {
                                    let mut out = Vec::with_capacity(rgba_bytes);
                                    for px in raw.chunks_exact(3) {
                                        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                                    }
                                    out
                                };
                                let (final_w, final_h) = if orientation != 1 {
                                    let (rot, nw, nh) =
                                        apply_exif_orientation(&rgba, w, h, orientation);
                                    rgba = rot;
                                    (nw, nh)
                                } else {
                                    (w, h)
                                };
                                let alpha_type = if has_alpha {
                                    AlphaType::Unpremul
                                } else {
                                    AlphaType::Opaque
                                };
                                let info = ImageInfo::new(
                                    (final_w as i32, final_h as i32),
                                    ColorType::RGBA8888,
                                    alpha_type,
                                    None,
                                );
                                let pixels_data = Data::new_copy(&rgba);
                                let row_bytes = (final_w as usize) * 4;
                                if let Some(img) = skia_safe::images::raster_from_data(
                                    &info,
                                    pixels_data,
                                    row_bytes,
                                ) {
                                    return Some(DecodedImage {
                                        image: img,
                                        natural_width: final_w as f32,
                                        natural_height: final_h as f32,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Computes the full document layout in CSS pixels for `available_width`.
pub fn compute_layout(
    root: &StyledNode,
    available_width: f32,
    fonts: &FontRegistry,
    images: &HashMap<String, String>,
    doc_lang: &str,
) -> LayoutOutput {
    let mut cache = ImageCache::new();
    compute_layout_with_cache(
        root,
        available_width,
        1056.0,
        fonts,
        images,
        doc_lang,
        true,
        &mut cache,
    )
}

/// Computes the full document layout using a caller-owned `ImageCache` and optional PDF structure tree.
#[allow(clippy::too_many_arguments)]
pub fn compute_layout_with_cache(
    root: &StyledNode,
    available_width: f32,
    page_content_height: f32,
    fonts: &FontRegistry,
    images: &HashMap<String, String>,
    doc_lang: &str,
    want_structure: bool,
    image_cache: &mut ImageCache,
) -> LayoutOutput {
    let avail_w = available_width.max(1.0);
    let page_h = page_content_height.max(1.0);
    let mut engine = LayoutEngine::new(fonts, images, want_structure, avail_w, page_h, image_cache);
    let mut structure_children = Vec::new();
    let laid_out = layout_subtree(
        root,
        Some(Arc::new(root_box_style(&root.style, avail_w))),
        avail_w,
        0.0,
        0.0,
        &mut engine,
        &mut structure_children,
        None,
    );

    if engine.fixed_boxes.len() > 1 {
        engine.fixed_boxes.sort_by_key(|b| b.style.z_index);
    }

    let total_height = compute_bounding_bottom(&laid_out).max(laid_out.height);
    let mut structure_root = StructureEntry {
        node_id: 0,
        pdf_type: "Document",
        alt: None,
        lang: if doc_lang.is_empty() {
            None
        } else {
            Some(doc_lang.to_string())
        },
        col_span: None,
        row_span: None,
        bbox: None,
        scope: None,
        children: structure_children,
    };
    if want_structure && structure_root.node_id == 0 {
        structure_root.node_id = engine.alloc_struct_id();
    }

    LayoutOutput {
        root: laid_out,
        fixed_boxes: engine.fixed_boxes,
        total_height,
        break_candidates: engine.break_candidates,
        table_headers: engine.table_headers,
        structure_root,
    }
}

fn compute_bounding_bottom(b: &LaidOutBox) -> f32 {
    let mut max_y = b.y + b.height;
    for child in &b.children {
        max_y = max_y.max(compute_bounding_bottom(child));
    }
    max_y
}

fn subtree_x_bounds(b: &LaidOutBox) -> (f32, f32) {
    let mut min_x = b.x.min(b.content_x);
    let mut max_x = (b.x + b.width).max(b.content_x + b.content_width);
    for ch in &b.children {
        let (cmin, cmax) = subtree_x_bounds(ch);
        min_x = min_x.min(cmin);
        max_x = max_x.max(cmax);
    }
    (min_x, max_x)
}

/// Baseline of a list marker: that of the first line of the item, which is in a child box when the
/// item holds paragraphs or a nested list.
pub fn list_marker_baseline(b: &LaidOutBox) -> f32 {
    fn first_line(b: &LaidOutBox) -> Option<f32> {
        match &b.content {
            BoxContent::InlineText(il) if !il.lines.is_empty() => {
                Some(b.content_y + il.lines[0].y + il.lines[0].baseline)
            }
            BoxContent::Image(_) | BoxContent::Svg(_) => None,
            _ => {
                let mut in_flow = b.children.iter().filter(|ch| {
                    !matches!(ch.style.position, Position::Absolute | Position::Fixed)
                });
                in_flow.next().and_then(first_line)
            }
        }
    }
    first_line(b).unwrap_or(b.content_y + b.style.font_size * 0.85)
}

/// Bottom-up pass that populates exact `self_min_y`/`self_max_y`, subtree `paint_min_y`/`paint_max_y`
/// (accounting for outset box-shadows, list markers, inline lines, overflow clipping, and CSS transforms),
/// and pre-sorted `paint_order` for boxes with non-monotonic child `z_index`.
pub fn finalize_paint_tree(b: &mut LaidOutBox) {
    // 1. Exact self vertical bounds.
    let mut smin = b.y.min(b.content_y);
    let mut smax = (b.y + b.height).max(b.content_y + b.content_height);

    for sh in &b.style.box_shadows {
        if !sh.inset {
            let blur_pad = if sh.blur > 0.1 {
                sh.blur * 1.5 + 2.0
            } else {
                0.0
            };
            let sh_top = b.y + sh.offset_y - sh.spread - blur_pad;
            let sh_h = (b.height + sh.spread * 2.0).max(0.0);
            let sh_bot = b.y + sh.offset_y - sh.spread + sh_h + blur_pad;
            smin = smin.min(sh_top);
            smax = smax.max(sh_bot);
        }
    }

    if b.list_marker.is_some() {
        let marker_y = list_marker_baseline(b);
        smin = smin.min(marker_y - b.style.font_size);
        smax = smax.max(marker_y + b.style.font_size);
    }

    if let BoxContent::InlineText(il) = &b.content {
        for line in &il.lines {
            let lt = b.content_y + line.y;
            let lb = lt + line.height;
            smin = smin.min(lt);
            smax = smax.max(lb);
            let bl = lt + line.baseline;
            for run in &line.runs {
                let sup_shift = if run.style.vertical_align == VerticalAlign::Super {
                    run.style.font_size * 0.35
                } else {
                    0.0
                };
                let sub_shift = if run.style.vertical_align == VerticalAlign::Sub {
                    run.style.font_size * 0.2
                } else {
                    0.0
                };
                let r_top = bl - run.ascent - run.inline_pad.top - sup_shift;
                let r_bot = bl + run.descent + run.inline_pad.bottom + sub_shift;
                smin = smin.min(r_top);
                smax = smax.max(r_bot);
            }
        }
    }

    b.self_min_y = smin;
    b.self_max_y = smax;

    // 2. Recurse into children and detect non-monotonic `z_index`.
    let mut cmin = f32::INFINITY;
    let mut cmax = f32::NEG_INFINITY;
    let mut need_sort = false;
    let mut prev_z = i32::MIN;
    for ch in &mut b.children {
        finalize_paint_tree(ch);
        cmin = cmin.min(ch.paint_min_y);
        cmax = cmax.max(ch.paint_max_y);
        if ch.style.z_index < prev_z {
            need_sort = true;
        }
        prev_z = ch.style.z_index;
    }

    if need_sort {
        let mut order: Vec<u32> = (0..b.children.len() as u32).collect();
        order.sort_by_key(|&i| b.children[i as usize].style.z_index);
        b.paint_order = order;
    } else {
        b.paint_order.clear();
    }

    // 3. Combine self bounds with child bounds; clip ONLY children when overflow != Visible
    //    (never clip own outset box-shadows!).
    let mut pmin = b.self_min_y;
    let mut pmax = b.self_max_y;
    if cmin <= cmax {
        if b.style.overflow_y != Overflow::Visible {
            cmin = cmin.max(b.y);
            cmax = cmax.min(b.y + b.height);
        }
        if cmin <= cmax {
            pmin = pmin.min(cmin);
            pmax = pmax.max(cmax);
        }
    }

    // 4. Transform subtree AABB into parent coordinate space when CSS `transform` is present.
    if let Some(t) = &b.style.transform {
        let (_tx, ty) = t.resolved_translate(b.width, b.height);
        let (x0, x1) = subtree_x_bounds(b);
        let cx = b.x + b.width * 0.5;
        let cy = b.y + b.height * 0.5;
        let (sin_r, cos_r) = t.rotate_deg.to_radians().sin_cos();
        let corners = [(x0, pmin), (x1, pmin), (x0, pmax), (x1, pmax)];
        let mut tmin = f32::INFINITY;
        let mut tmax = f32::NEG_INFINITY;
        for (px, py) in corners {
            let dx = (px - cx) * t.scale_x;
            let dy = (py - cy) * t.scale_y;
            let ny = cy + ty + dx * sin_r + dy * cos_r;
            tmin = tmin.min(ny);
            tmax = tmax.max(ny);
        }
        pmin = tmin;
        pmax = tmax;
    }

    b.paint_min_y = pmin;
    b.paint_max_y = pmax;
}

enum StyledRef<'a> {
    Node(&'a StyledNode),
    Override(&'a StyledNode, Arc<ComputedStyle>),
    Anon(Arc<ComputedStyle>),
}

impl<'a> StyledRef<'a> {
    #[inline]
    fn style(&self) -> &Arc<ComputedStyle> {
        match self {
            StyledRef::Node(sn) => &sn.style,
            StyledRef::Override(_, st) => st,
            StyledRef::Anon(st) => st,
        }
    }

    fn to_empty_box(&self, x: f32, y: f32, w: f32, h: f32) -> LaidOutBox {
        match self {
            StyledRef::Node(sn) => empty_box(sn, x, y, w, h),
            StyledRef::Override(sn, st) => {
                let mut b = empty_box(sn, x, y, w, h);
                b.style = Arc::clone(st);
                b
            }
            StyledRef::Anon(st) => LaidOutBox {
                x,
                y,
                width: w,
                height: h,
                content_x: x,
                content_y: y,
                content_width: w,
                content_height: h,
                style: Arc::clone(st),
                tag: "#anon",
                anchor_id: None,
                href: None,
                struct_node_id: None,
                list_marker: None,
                list_marker_struct_id: None,
                content: BoxContent::Container,
                background_media: None,
                children: Vec::new(),
                table_header_id: None,
                table_footer_id: None,
                self_min_y: y,
                self_max_y: y + h,
                paint_min_y: y,
                paint_max_y: y + h,
                paint_order: Vec::new(),
            },
        }
    }
}

enum TaffyNodePayload<'a> {
    Container {
        styled: StyledRef<'a>,
        struct_id: Option<i32>,
        list_marker: Option<String>,
        list_marker_struct_id: Option<i32>,
    },
    InlineLeaf {
        styled: StyledRef<'a>,
        prepared: Box<PreparedInline>,
        struct_id: Option<i32>,
        list_marker: Option<String>,
        list_marker_struct_id: Option<i32>,
    },
    ImageLeaf {
        styled: StyledRef<'a>,
        decoded: Option<DecodedImage>,
        struct_id: Option<i32>,
    },
    SvgLeaf {
        styled: StyledRef<'a>,
        svg: Option<Arc<ParsedSvg>>,
        struct_id: Option<i32>,
    },
    HrLeaf {
        styled: StyledRef<'a>,
        struct_id: Option<i32>,
    },
    FormControlLeaf {
        styled: StyledRef<'a>,
        control: FormControl,
        intrinsic_w: f32,
        intrinsic_h: f32,
        struct_id: Option<i32>,
    },
    PreLaidOutTable {
        table_box: Option<Box<LaidOutBox>>,
        bc_range: (usize, usize),
        th_range: (usize, usize),
    },
    /// Stand-in for a nested table while measuring the cell around it.
    MeasuredTable {
        min_w: f32,
        max_w: f32,
    },
}

fn is_pdf_heading_type(pdf_type: &str) -> bool {
    matches!(pdf_type, "H1" | "H2" | "H3" | "H4" | "H5" | "H6")
}

fn extract_heading_title(sn: &StyledNode) -> Option<String> {
    fn walk(node: &StyledNode, out: &mut String) {
        match &node.node.kind {
            DomNodeKind::Text(t) => {
                for word in t.split_whitespace() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(word);
                }
            }
            DomNodeKind::Element(_) => {
                for ch in &node.children {
                    walk(ch, out);
                }
            }
        }
    }
    let mut text = String::new();
    walk(sn, &mut text);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn extract_elem_lang(sn: &StyledNode) -> Option<String> {
    match &sn.node.kind {
        DomNodeKind::Element(el) => el
            .attr("lang")
            .or_else(|| el.attr("xml:lang"))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        _ => None,
    }
}

fn paragraph_entry(node_id: i32, children: Vec<StructureEntry>) -> StructureEntry {
    StructureEntry {
        node_id,
        pdf_type: "P",
        alt: None,
        lang: None,
        col_span: None,
        row_span: None,
        bbox: None,
        scope: None,
        children,
    }
}

/// Text for the `/Contents` of a link annotation, which PDF/UA requires: the accessible name.
fn link_description(sn: &StyledNode) -> Option<String> {
    fn image_alt(node: &StyledNode) -> Option<String> {
        match &node.node.kind {
            DomNodeKind::Element(el) if el.tag == "img" => {
                el.attr("alt").map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
            }
            DomNodeKind::Element(_) => node.children.iter().find_map(image_alt),
            DomNodeKind::Text(_) => None,
        }
    }
    let DomNodeKind::Element(el) = &sn.node.kind else {
        return None;
    };
    let attr = |name: &str| {
        el.attr(name).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
    };
    attr("aria-label")
        .or_else(|| extract_heading_title(sn))
        .or_else(|| image_alt(sn))
        .or_else(|| attr("title"))
        .or_else(|| attr("href"))
}

fn is_aria_hidden(sn: &StyledNode) -> bool {
    match &sn.node.kind {
        DomNodeKind::Element(el) => el.attr("aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")),
        DomNodeKind::Text(_) => false,
    }
}

fn is_decorative_element(sn: &StyledNode) -> bool {
    if is_aria_hidden(sn) {
        return true;
    }
    match &sn.node.kind {
        DomNodeKind::Element(el) => {
            if let Some(role) = el.attr("role") {
                let r = role.trim();
                if r.eq_ignore_ascii_case("presentation") || r.eq_ignore_ascii_case("none") {
                    return true;
                }
            }
            if el.tag == "img" {
                if let Some(alt) = el.attr("alt") {
                    if alt.is_empty() {
                        return true;
                    }
                }
            }
            false
        }
        _ => false,
    }
}

fn extract_svg_title(svg_xml: &str) -> Option<String> {
    let lower = svg_xml.to_ascii_lowercase();
    let start_tag = lower.find("<title")?;
    let after_tag = lower[start_tag..].find('>')? + start_tag + 1;
    let end_tag = lower[after_tag..].find("</title>")? + after_tag;
    let raw = svg_xml[after_tag..end_tag].trim();
    if raw.is_empty() {
        None
    } else {
        Some(raw.to_string())
    }
}

fn map_pdf_struct_type(tag: &str) -> Option<&'static str> {
    match tag {
        "h1" => Some("H1"),
        "h2" => Some("H2"),
        "h3" => Some("H3"),
        "h4" => Some("H4"),
        "h5" => Some("H5"),
        "h6" => Some("H6"),
        "p" => Some("P"),
        "section" | "article" => Some("Sect"),
        "ul" | "ol" => Some("L"),
        "li" => Some("LI"),
        "table" => Some("Table"),
        "tr" => Some("TR"),
        "th" => Some("TH"),
        "td" => Some("TD"),
        "img" | "svg" => Some("Figure"),
        "a" => Some("Link"),
        "blockquote" => Some("BlockQuote"),
        "code" | "pre" => Some("Code"),
        "div" | "main" | "header" | "footer" | "aside" | "nav" => Some("Div"),
        _ => None,
    }
}

fn is_replaced_inline_tag(tag: &str) -> bool {
    matches!(
        tag,
        "img" | "svg" | "picture" | "input" | "select" | "textarea" | "button" | "progress"
            | "meter"
    )
}

fn is_inline_node(sn: &StyledNode) -> bool {
    if matches!(sn.style.position, Position::Absolute | Position::Fixed) {
        return false;
    }
    match &sn.node.kind {
        DomNodeKind::Text(_) => true,
        DomNodeKind::Element(el) => {
            if is_replaced_inline_tag(&el.tag) || el.tag == "hr" || el.tag == "table" {
                return false;
            }
            if el.tag == "br" {
                return true;
            }
            matches!(sn.style.display, Display::Inline)
        }
    }
}

fn is_pure_inline_subtree(sn: &StyledNode) -> bool {
    if !is_inline_node(sn) {
        return false;
    }
    for ch in &sn.children {
        if ch.style.display == Display::None {
            continue;
        }
        if !is_pure_inline_subtree(ch) {
            return false;
        }
    }
    true
}

fn is_inline_level_flow(sn: &StyledNode) -> bool {
    if matches!(sn.style.position, Position::Absolute | Position::Fixed) {
        return false;
    }
    if matches!(sn.style.display, Display::InlineBlock | Display::InlineFlex) {
        return true;
    }
    if let DomNodeKind::Element(el) = &sn.node.kind {
        if is_replaced_inline_tag(&el.tag)
            && matches!(sn.style.display, Display::Inline | Display::InlineBlock)
        {
            return true;
        }
    }
    is_pure_inline_subtree(sn)
}

fn has_only_inline_children(sn: &StyledNode) -> bool {
    if sn.children.is_empty() {
        return false;
    }
    let mut saw_non_empty = false;
    for ch in &sn.children {
        if ch.style.display == Display::None {
            continue;
        }
        if !is_pure_inline_subtree(ch) {
            return false;
        }
        match &ch.node.kind {
            DomNodeKind::Text(t)
                if t.chars().all(is_css_space) && ch.style.white_space == WhiteSpace::Normal => {}
            _ => saw_non_empty = true,
        }
    }
    saw_non_empty
}

fn collect_inline_fragment(
    sn: &StyledNode,
    inherited_href: Option<&str>,
    inherited_anchor: Option<&str>,
    inherited_struct_id: Option<i32>,
    out: &mut Vec<InlineFragment>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
) {
    if sn.style.display == Display::None {
        return;
    }
    if sn.style.position == Position::Fixed {
        layout_fixed_box(sn, None, engine, struct_children);
        return;
    }
    match &sn.node.kind {
        DomNodeKind::Text(text) => {
            let mut struct_id = inherited_struct_id;
            if engine.span_text == (struct_id, true) && !text.chars().all(is_css_space) {
                let id = engine.alloc_struct_id();
                struct_children.push(StructureEntry {
                    pdf_type: "Span",
                    ..paragraph_entry(id, Vec::new())
                });
                struct_id = Some(id);
            }
            out.push(InlineFragment {
                text: text.clone(),
                style: Arc::clone(&sn.style),
                href: inherited_href.map(Arc::from),
                anchor_id: inherited_anchor.map(Arc::from),
                is_hard_break: false,
                struct_node_id: struct_id,
                inline_bg: None,
                inline_pad: EdgeSizes {
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                },
                outer_pad: None,
                inline_radius: 0.0,
                bidi_group: 0,
            });
        }
        DomNodeKind::Element(el) => {
            if el.tag == "br" || el.tag == "wbr" {
                let is_hard_break = el.tag == "br";
                out.push(InlineFragment {
                    text: if is_hard_break { "" } else { "\u{200B}" }.to_string(),
                    style: Arc::clone(&sn.style),
                    href: inherited_href.map(Arc::from),
                    anchor_id: inherited_anchor.map(Arc::from),
                    is_hard_break,
                    struct_node_id: inherited_struct_id,
                    inline_bg: None,
                    inline_pad: EdgeSizes {
                        top: 0.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: 0.0,
                    },
                    outer_pad: None,
                    inline_radius: 0.0,
                    bidi_group: 0,
                });
                return;
            }
            let href = if el.tag == "a" {
                el.attr("href").or(inherited_href)
            } else {
                inherited_href
            };
            let anchor = el.id.as_deref().or(inherited_anchor);
            let mut my_struct_id = inherited_struct_id;
            let inline_lang = extract_elem_lang(sn);
            // Elements inside this one become its children, so a link keeps the `Code` it wraps.
            let mut own_entry = None;
            if engine.want_structure && is_tagged_inline(sn) {
                let pdf_type = map_pdf_struct_type(&el.tag).unwrap_or("Span");
                let id = engine.alloc_struct_id();
                own_entry = Some(StructureEntry {
                    node_id: id,
                    pdf_type,
                    alt: if el.tag == "a" { link_description(sn) } else { None },
                    lang: inline_lang,
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: None,
                    children: Vec::new(),
                });
                my_struct_id = Some(id);
            }
            let inline_bg = sn.style.background_color;
            let inline_pad = EdgeSizes {
                top: sn.style.padding.top.resolve_px(0.0).unwrap_or(0.0).max(0.0),
                right: sn.style.padding.right.resolve_px(0.0).unwrap_or(0.0).max(0.0),
                bottom: sn.style.padding.bottom.resolve_px(0.0).unwrap_or(0.0).max(0.0),
                left: sn.style.padding.left.resolve_px(0.0).unwrap_or(0.0).max(0.0),
            };
            let inline_radius = match sn.style.border_radius[0] {
                Length::Px(v) => v,
                _ => 0.0,
            };

            let is_bidi_isolate = el.tag == "bdi"
                || el.attr("dir").is_some()
                || matches!(
                    sn.style.unicode_bidi,
                    crate::css::UnicodeBidi::Isolate | crate::css::UnicodeBidi::Plaintext
                );
            let bidi_group = if is_bidi_isolate {
                engine.alloc_bidi_group()
            } else {
                0
            };

            let start_idx = out.len();
            let mut own_children = Vec::new();
            collect_inline_fragments(
                &sn.children,
                href,
                anchor,
                my_struct_id,
                out,
                engine,
                if own_entry.is_some() { &mut own_children } else { struct_children },
            );
            if let Some(mut entry) = own_entry {
                entry.children = own_children;
                struct_children.push(entry);
            }
            let frags = &mut out[start_idx..];
            if inline_bg.is_some() || bidi_group != 0 {
                for frag in frags.iter_mut() {
                    if inline_bg.is_some() && frag.inline_bg.is_none() {
                        frag.inline_bg = inline_bg;
                        frag.inline_pad.top = inline_pad.top;
                        frag.inline_pad.bottom = inline_pad.bottom;
                        frag.inline_radius = inline_radius;
                    }
                    // The padding of an element without a background shows the next one around it.
                    if let Some(outer) = frag.outer_pad.as_mut() {
                        for layer in outer.layers.iter_mut().filter(|l| l.bg.is_none()) {
                            layer.bg = inline_bg;
                        }
                    }
                    if bidi_group != 0 && frag.bidi_group == 0 {
                        frag.bidi_group = bidi_group;
                    }
                }
            }
            // The padding goes before the first and after the last text of the element.
            if inline_pad.left > 0.0 || inline_pad.right > 0.0 {
                let first = frags.iter().position(InlineFragment::has_words);
                let last = frags.iter().rposition(InlineFragment::has_words);
                if let (Some(first), Some(last)) = (first, last) {
                    let (left, right) = if sn.style.direction == crate::css::Direction::Rtl {
                        (last, first)
                    } else {
                        (first, last)
                    };
                    add_edge_padding(&mut frags[left], inline_pad.left, 0.0, inline_bg);
                    add_edge_padding(&mut frags[right], 0.0, inline_pad.right, inline_bg);
                }
            }
        }
    }
}

/// Adds the left / right padding of an element whose background is `bg` to one of its fragments.
/// A fragment with the background of a descendant does not paint it over that padding.
fn add_edge_padding(
    frag: &mut InlineFragment,
    left: f32,
    right: f32,
    bg: Option<skia_safe::Color>,
) {
    frag.inline_pad.left += left;
    frag.inline_pad.right += right;
    if frag.inline_bg != bg || frag.outer_pad.is_some() {
        let outer = frag.outer_pad.get_or_insert_with(Box::<OuterPadding>::default);
        outer.push(PaddingLayer { left, right, bg });
    }
}

/// Inline elements with a structure entry of their own.
fn is_tagged_inline(sn: &StyledNode) -> bool {
    match &sn.node.kind {
        DomNodeKind::Element(el) => {
            el.tag == "a" || el.tag == "code" || (el.tag == "span" && extract_elem_lang(sn).is_some())
        }
        DomNodeKind::Text(_) => false,
    }
}

/// Whether text is mixed with elements such as links. Skia lists the child elements of a
/// structure element before its own text, so such text needs elements too to be read in order.
fn has_tagged_inline(nodes: &[StyledNode]) -> bool {
    nodes.iter().any(|sn| is_tagged_inline(sn) || has_tagged_inline(&sn.children))
}

fn collect_inline_fragments(
    nodes: &[StyledNode],
    inherited_href: Option<&str>,
    inherited_anchor: Option<&str>,
    inherited_struct_id: Option<i32>,
    out: &mut Vec<InlineFragment>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
) {
    let outer = engine.span_text;
    if engine.want_structure && inherited_struct_id.is_some() && outer.0 != inherited_struct_id {
        engine.span_text = (inherited_struct_id, has_tagged_inline(nodes));
    }
    for sn in nodes {
        collect_inline_fragment(
            sn,
            inherited_href,
            inherited_anchor,
            inherited_struct_id,
            out,
            engine,
            struct_children,
        );
    }
    engine.span_text = outer;
}

/// Like `collect_inline_fragments`, for a run of inline children. `beside_blocks` tells that their
/// structure element also has block children.
fn collect_inline_fragments_refs(
    nodes: &[&StyledNode],
    inherited_href: Option<&str>,
    inherited_anchor: Option<&str>,
    inherited_struct_id: Option<i32>,
    beside_blocks: bool,
    out: &mut Vec<InlineFragment>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
) {
    let outer = engine.span_text;
    if engine.want_structure && inherited_struct_id.is_some() {
        let mixed = beside_blocks
            || nodes.iter().any(|&sn| is_tagged_inline(sn) || has_tagged_inline(&sn.children));
        engine.span_text = (inherited_struct_id, mixed);
    }
    for &sn in nodes {
        collect_inline_fragment(
            sn,
            inherited_href,
            inherited_anchor,
            inherited_struct_id,
            out,
            engine,
            struct_children,
        );
    }
    engine.span_text = outer;
}

/// An infinite `basis` means the containing width is not known yet (table cell measuring), where
/// percentages behave as `auto` for sizes and as zero for margins and padding.
fn definite_px(px: f32, pct: f32, basis: f32) -> Option<f32> {
    if pct == 0.0 {
        Some(px)
    } else if basis.is_finite() {
        Some(basis * (pct / 100.0) + px)
    } else {
        None
    }
}

fn to_taffy_dimension(len: Length, basis: f32) -> Dimension {
    match len {
        Length::Auto => auto(),
        Length::Px(v) => length(v),
        Length::Percent(p) => percent(p / 100.0),
        Length::Calc { px, pct } => match definite_px(px, pct, basis) {
            Some(v) => length(v.max(0.0)),
            None => auto(),
        },
    }
}

fn to_taffy_lpa(len: Length, basis: f32) -> LengthPercentageAuto {
    match len {
        Length::Auto => auto(),
        Length::Px(v) => length(v),
        Length::Percent(p) => percent(p / 100.0),
        Length::Calc { px, pct } => length(definite_px(px, pct, basis).unwrap_or(px)),
    }
}

/// Sum of two lengths, counting `auto` as 0.
fn add_lengths(a: Length, b: Length) -> Length {
    let parts = |l: Length| match l {
        Length::Auto => (0.0, 0.0),
        Length::Px(px) => (px, 0.0),
        Length::Percent(pct) => (0.0, pct),
        Length::Calc { px, pct } => (px, pct),
    };
    let ((a_px, a_pct), (b_px, b_pct)) = (parts(a), parts(b));
    match (a_px + b_px, a_pct + b_pct) {
        (px, 0.0) => Length::Px(px),
        (0.0, pct) => Length::Percent(pct),
        (px, pct) => Length::Calc { px, pct },
    }
}

fn to_taffy_lp(len: Length, basis: f32) -> LengthPercentage {
    match len {
        Length::Auto => length(0.0_f32),
        Length::Px(v) => length(v.max(0.0)),
        Length::Percent(p) => percent((p / 100.0).max(0.0)),
        Length::Calc { px, pct } => length(definite_px(px, pct, basis).unwrap_or(px).max(0.0)),
    }
}

fn to_taffy_track(t: &GridTrack) -> TrackSizingFunction {
    match t {
        GridTrack::Px(v) => length(*v),
        GridTrack::Percent(p) => percent(*p / 100.0),
        GridTrack::Fr(v) => fr(*v),
        GridTrack::Auto => auto(),
        GridTrack::MinMax(min_t, max_t) => {
            let min_f = match min_t.as_ref() {
                GridTrack::Px(v) => length(*v),
                GridTrack::Percent(p) => percent(*p / 100.0),
                _ => auto(),
            };
            let max_f = match max_t.as_ref() {
                GridTrack::Px(v) => length(*v),
                GridTrack::Percent(p) => percent(*p / 100.0),
                GridTrack::Fr(v) => fr(*v),
                _ => auto(),
            };
            minmax(min_f, max_f)
        }
        GridTrack::RepeatAuto { .. } => auto(),
    }
}

fn to_taffy_grid_template(tracks: &[GridTrack]) -> Vec<GridTemplateComponent<String>> {
    tracks
        .iter()
        .map(|t| match t {
            GridTrack::RepeatAuto { fit, tracks: inner } => {
                GridTemplateComponent::Repeat(taffy::GridTemplateRepetition {
                    count: if *fit {
                        taffy::RepetitionCount::AutoFit
                    } else {
                        taffy::RepetitionCount::AutoFill
                    },
                    tracks: inner.iter().map(to_taffy_track).collect(),
                    line_names: Vec::new(),
                })
            }
            other => GridTemplateComponent::Single(to_taffy_track(other)),
        })
        .collect()
}

fn to_taffy_grid_line(gl: GridLine) -> GridPlacement {
    match gl {
        GridLine::Auto => GridPlacement::Auto,
        GridLine::Line(n) => line(n),
        GridLine::Span(n) => span(n),
    }
}

fn map_overflow(o: Overflow) -> taffy::Overflow {
    match o {
        Overflow::Visible => taffy::Overflow::Visible,
        Overflow::Hidden | Overflow::Scroll => taffy::Overflow::Hidden,
        Overflow::Clip => taffy::Overflow::Clip,
    }
}

fn computed_to_taffy_style(s: &ComputedStyle, is_root: bool, avail_w: f32, avail_h: f32) -> Style {
    let display = match s.display {
        Display::None => taffy::Display::None,
        Display::Flex | Display::InlineFlex => taffy::Display::Flex,
        Display::Grid => taffy::Display::Grid,
        _ => taffy::Display::Block,
    };

    let position = match s.position {
        Position::Absolute | Position::Fixed => taffy::Position::Absolute,
        Position::Static | Position::Relative => taffy::Position::Relative,
    };

    let box_sizing = match s.box_sizing {
        crate::css::BoxSizing::BorderBox => taffy::BoxSizing::BorderBox,
        crate::css::BoxSizing::ContentBox => taffy::BoxSizing::ContentBox,
    };

    let flex_direction = match s.flex_direction {
        FlexDirection::Row => taffy::FlexDirection::Row,
        FlexDirection::RowReverse => taffy::FlexDirection::RowReverse,
        FlexDirection::Column => taffy::FlexDirection::Column,
        FlexDirection::ColumnReverse => taffy::FlexDirection::ColumnReverse,
    };

    let flex_wrap = match s.flex_wrap {
        FlexWrap::NoWrap => taffy::FlexWrap::NoWrap,
        FlexWrap::Wrap => taffy::FlexWrap::Wrap,
        FlexWrap::WrapReverse => taffy::FlexWrap::WrapReverse,
    };

    let map_align = |a: AlignItems| -> taffy::AlignItems {
        match a {
            AlignItems::Stretch => taffy::AlignItems::Stretch,
            AlignItems::FlexStart => taffy::AlignItems::FlexStart,
            AlignItems::FlexEnd => taffy::AlignItems::FlexEnd,
            AlignItems::Center => taffy::AlignItems::Center,
            AlignItems::Baseline => taffy::AlignItems::Baseline,
        }
    };

    let justify_content = Some(match s.justify_content {
        JustifyContent::FlexStart => taffy::JustifyContent::FlexStart,
        JustifyContent::FlexEnd => taffy::JustifyContent::FlexEnd,
        JustifyContent::Center => taffy::JustifyContent::Center,
        JustifyContent::SpaceBetween => taffy::JustifyContent::SpaceBetween,
        JustifyContent::SpaceAround => taffy::JustifyContent::SpaceAround,
        JustifyContent::SpaceEvenly => taffy::JustifyContent::SpaceEvenly,
    });

    let grid_template_columns = to_taffy_grid_template(&s.grid_template_columns);
    let grid_template_rows = to_taffy_grid_template(&s.grid_template_rows);

    let grid_column = Line {
        start: to_taffy_grid_line(s.grid_column_start),
        end: to_taffy_grid_line(s.grid_column_end),
    };
    let grid_row = Line {
        start: to_taffy_grid_line(s.grid_row_start),
        end: to_taffy_grid_line(s.grid_row_end),
    };

    let inset = if s.position == Position::Static {
        Rect::auto()
    } else {
        Rect {
            top: to_taffy_lpa(s.top, avail_h),
            right: to_taffy_lpa(s.right, avail_w),
            bottom: to_taffy_lpa(s.bottom, avail_h),
            left: to_taffy_lpa(s.left, avail_w),
        }
    };

    Style {
        display,
        position,
        box_sizing,
        overflow: taffy::Point {
            x: map_overflow(s.overflow_x),
            y: map_overflow(s.overflow_y),
        },
        aspect_ratio: s.aspect_ratio,
        size: Size {
            width: if is_root && matches!(s.width, Length::Auto) {
                percent(1.0_f32)
            } else {
                to_taffy_dimension(s.width, avail_w)
            },
            height: to_taffy_dimension(s.height, avail_h),
        },
        min_size: Size {
            width: to_taffy_dimension(s.min_width, avail_w),
            height: to_taffy_dimension(s.min_height, avail_h),
        },
        max_size: Size {
            width: to_taffy_dimension(s.max_width, avail_w),
            height: to_taffy_dimension(s.max_height, avail_h),
        },
        margin: Rect {
            top: to_taffy_lpa(s.margin.top, avail_w),
            right: to_taffy_lpa(s.margin.right, avail_w),
            bottom: to_taffy_lpa(s.margin.bottom, avail_w),
            left: to_taffy_lpa(s.margin.left, avail_w),
        },
        padding: Rect {
            top: to_taffy_lp(s.padding.top, avail_w),
            right: to_taffy_lp(s.padding.right, avail_w),
            bottom: to_taffy_lp(s.padding.bottom, avail_w),
            left: to_taffy_lp(s.padding.left, avail_w),
        },
        border: Rect {
            top: length(s.border_top.width),
            right: length(s.border_right.width),
            bottom: length(s.border_bottom.width),
            left: length(s.border_left.width),
        },
        inset,
        flex_direction,
        flex_wrap,
        justify_content,
        align_items: Some(map_align(s.align_items)),
        align_self: s.align_self.map(map_align),
        flex_grow: s.flex_grow,
        flex_shrink: s.flex_shrink,
        flex_basis: to_taffy_dimension(s.flex_basis, avail_w),
        gap: Size {
            width: length(s.column_gap),
            height: length(s.row_gap),
        },
        grid_template_columns,
        grid_template_rows,
        grid_column,
        grid_row,
        ..Style::default()
    }
}

fn format_list_marker(style_type: ListStyleType, index: usize) -> Option<String> {
    match style_type {
        ListStyleType::None => None,
        ListStyleType::Disc => Some("•".to_string()),
        ListStyleType::Circle => Some("◦".to_string()),
        ListStyleType::Square => Some("▪".to_string()),
        ListStyleType::Decimal => Some(format!("{index}.")),
        ListStyleType::LowerAlpha => Some(format!("{}.", to_alpha(index, false))),
        ListStyleType::UpperAlpha => Some(format!("{}.", to_alpha(index, true))),
        ListStyleType::LowerRoman => Some(format!("{}.", to_roman(index).to_lowercase())),
        ListStyleType::UpperRoman => Some(format!("{}.", to_roman(index))),
    }
}

fn to_alpha(mut n: usize, upper: bool) -> String {
    if n == 0 {
        return String::new();
    }
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        let base = if upper { b'A' } else { b'a' };
        chars.push((base + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.reverse();
    chars.into_iter().collect()
}

fn to_roman(mut n: usize) -> String {
    let table = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (val, sym) in table {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

fn is_supported_image_mime(mime: &str) -> bool {
    let m = mime.trim().split(';').next().unwrap_or("").trim();
    m.is_empty()
        || m.eq_ignore_ascii_case("image/webp")
        || m.eq_ignore_ascii_case("image/png")
        || m.eq_ignore_ascii_case("image/jpeg")
        || m.eq_ignore_ascii_case("image/jpg")
        || m.eq_ignore_ascii_case("image/gif")
        || m.eq_ignore_ascii_case("image/svg+xml")
}

/// Picks the best candidate URL from an HTML `srcset` attribute (highest width/density descriptor).
pub(crate) fn select_srcset_candidate(srcset: &str) -> Option<&str> {
    let trimmed = srcset.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Single data: URI without descriptor (contains a comma in `data:...,payload`).
    if trimmed.starts_with("data:") && !trimmed.contains(' ') {
        return Some(trimmed);
    }
    let mut best: Option<(&str, f32)> = None;
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let url_start = i;
        let is_data = trimmed[i..].starts_with("data:");
        let mut saw_data_comma = false;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            if bytes[i] == b',' {
                if is_data && !saw_data_comma {
                    saw_data_comma = true;
                } else {
                    break;
                }
            }
            i += 1;
        }
        let url = &trimmed[url_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let desc_start = i;
        while i < bytes.len() && bytes[i] != b',' {
            i += 1;
        }
        let desc = trimmed[desc_start..i].trim();
        let score = if let Some(w) = desc.strip_suffix('w').or_else(|| desc.strip_suffix('W')) {
            w.trim().parse::<f32>().unwrap_or(1.0)
        } else if let Some(x) = desc.strip_suffix('x').or_else(|| desc.strip_suffix('X')) {
            x.trim().parse::<f32>().unwrap_or(1.0) * 1000.0
        } else {
            1.0
        };
        if !url.is_empty() && best.map_or(true, |(_, bs)| score > bs) {
            best = Some((url, score));
        }
    }
    best.map(|(u, _)| u)
}

#[inline(never)]
fn build_form_control(
    sn: &StyledNode,
    eff_style: &ComputedStyle,
    fonts: &FontRegistry,
) -> Option<(FormControl, f32, f32)> {
    let DomNodeKind::Element(el) = &sn.node.kind else {
        return None;
    };
    let fs = eff_style.font_size.max(8.0);
    let pad_h = eff_style.padding.left.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + eff_style.padding.right.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + eff_style.border_left.width
        + eff_style.border_right.width;
    let pad_v = eff_style.padding.top.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + eff_style.padding.bottom.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + eff_style.border_top.width
        + eff_style.border_bottom.width;

    match el.tag.as_str() {
        "input" => {
            let ty = el.attr("type").unwrap_or("text").trim().to_ascii_lowercase();
            match ty.as_str() {
                "hidden" => None,
                "checkbox" => Some((
                    FormControl::Checkbox {
                        checked: el.attr("checked").is_some(),
                    },
                    13.0,
                    13.0,
                )),
                "radio" => Some((
                    FormControl::Radio {
                        checked: el.attr("checked").is_some(),
                    },
                    13.0,
                    13.0,
                )),
                "button" | "submit" | "reset" => {
                    let label = el
                        .attr("value")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| match ty.as_str() {
                            "submit" => "Submit".to_string(),
                            "reset" => "Reset".to_string(),
                            _ => String::new(),
                        });
                    let (tw, _, _) = crate::inline::measure_text_width(&label, eff_style, fonts);
                    Some((
                        FormControl::Button { label },
                        (tw + pad_h + 4.0).max(32.0),
                        (fs * 1.35 + pad_v).max(20.0),
                    ))
                }
                _ => {
                    let raw_val = el.attr("value").unwrap_or("");
                    let (text, is_placeholder) = if !raw_val.is_empty() {
                        if ty == "password" {
                            ("•".repeat(raw_val.chars().count()), false)
                        } else {
                            (raw_val.to_string(), false)
                        }
                    } else if let Some(ph) = el.attr("placeholder") {
                        (ph.to_string(), true)
                    } else {
                        (String::new(), false)
                    };
                    let chars = el
                        .attr("size")
                        .and_then(|s| s.trim().parse::<f32>().ok())
                        .filter(|&n| n > 0.0)
                        .unwrap_or(20.0);
                    let w = (chars * fs * 0.56 + pad_h).max(40.0);
                    let h = (fs * 1.4 + pad_v).max(20.0);
                    Some((FormControl::TextInput { text, is_placeholder }, w, h))
                }
            }
        }
        "select" => {
            let mut first_opt: Option<String> = None;
            let mut selected_opt: Option<String> = None;
            let mut max_w: f32 = 48.0;
            fn scan_options(
                nodes: &[StyledNode],
                eff_style: &ComputedStyle,
                fonts: &FontRegistry,
                first_opt: &mut Option<String>,
                selected_opt: &mut Option<String>,
                max_w: &mut f32,
            ) {
                for ch in nodes {
                    if let DomNodeKind::Element(cel) = &ch.node.kind {
                        if cel.tag == "option" {
                            let mut txt = String::new();
                            gather_plain_text(ch, &mut txt);
                            let txt = txt.trim_matches(is_css_space).to_string();
                            let (tw, _, _) =
                                crate::inline::measure_text_width(&txt, eff_style, fonts);
                            *max_w = (*max_w).max(tw);
                            if first_opt.is_none() {
                                *first_opt = Some(txt.clone());
                            }
                            if cel.attr("selected").is_some() && selected_opt.is_none() {
                                *selected_opt = Some(txt);
                            }
                        } else if cel.tag == "optgroup" {
                            scan_options(
                                &ch.children,
                                eff_style,
                                fonts,
                                first_opt,
                                selected_opt,
                                max_w,
                            );
                        }
                    }
                }
            }
            scan_options(
                &sn.children,
                eff_style,
                fonts,
                &mut first_opt,
                &mut selected_opt,
                &mut max_w,
            );
            let selected_text = selected_opt.or(first_opt).unwrap_or_default();
            let w = (max_w + pad_h + 22.0).max(80.0);
            let h = (fs * 1.4 + pad_v).max(22.0);
            Some((FormControl::Select { selected_text }, w, h))
        }
        "textarea" => {
            let mut raw = String::new();
            gather_plain_text(sn, &mut raw);
            let (text, is_placeholder) = if !raw.chars().all(is_css_space) {
                (raw, false)
            } else if let Some(ph) = el.attr("placeholder") {
                (ph.to_string(), true)
            } else {
                (String::new(), false)
            };
            let cols = el
                .attr("cols")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|&n| n > 0.0)
                .unwrap_or(20.0);
            let rows = el
                .attr("rows")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|&n| n > 0.0)
                .unwrap_or(2.0);
            let w = (cols * fs * 0.56 + pad_h).max(60.0);
            let h = (rows * eff_style.line_height.max(fs * 1.25) + pad_v).max(32.0);
            Some((FormControl::Textarea { text, is_placeholder }, w, h))
        }
        "progress" => {
            let max = el
                .attr("max")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|&v| v.is_finite() && v > 0.0)
                .unwrap_or(1.0);
            let value = el
                .attr("value")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
                .clamp(0.0, max);
            Some((FormControl::Progress { value, max }, 160.0, 14.0))
        }
        "meter" => {
            let min = el
                .attr("min")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            let max = el
                .attr("max")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|&v| v.is_finite() && v > min)
                .unwrap_or((min + 1.0).max(1.0));
            let value = el
                .attr("value")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(min)
                .clamp(min, max);
            let low = el
                .attr("low")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite());
            let high = el
                .attr("high")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite());
            let optimum = el
                .attr("optimum")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite());
            Some((
                FormControl::Meter {
                    value,
                    min,
                    max,
                    low,
                    high,
                    optimum,
                },
                160.0,
                14.0,
            ))
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_taffy_tree<'a>(
    sn: &'a StyledNode,
    style_override: Option<Arc<ComputedStyle>>,
    is_root: bool,
    is_fixed_root: bool,
    available_width: f32,
    cb_avail_w: f32,
    cb_abs: &mut Vec<NodeId>,
    list_index: Option<usize>,
    taffy: &mut TaffyTree<usize>,
    payloads: &mut Vec<TaffyNodePayload<'a>>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_out: &mut Vec<StructureEntry>,
) -> Option<NodeId> {
    // `build_taffy_tree_inner` sets `in_tagged` and `in_hidden` for the subtree of an element.
    let (in_tagged, in_hidden) = (engine.in_tagged, engine.in_hidden);
    let nid = build_taffy_tree_inner(
        sn,
        style_override,
        is_root,
        is_fixed_root,
        available_width,
        cb_avail_w,
        cb_abs,
        list_index,
        taffy,
        payloads,
        engine,
        struct_out,
    );
    engine.in_tagged = in_tagged;
    engine.in_hidden = in_hidden;
    nid
}

#[allow(clippy::too_many_arguments)]
fn build_taffy_tree_inner<'a>(
    sn: &'a StyledNode,
    style_override: Option<Arc<ComputedStyle>>,
    is_root: bool,
    is_fixed_root: bool,
    available_width: f32,
    cb_avail_w: f32,
    cb_abs: &mut Vec<NodeId>,
    list_index: Option<usize>,
    taffy: &mut TaffyTree<usize>,
    payloads: &mut Vec<TaffyNodePayload<'a>>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_out: &mut Vec<StructureEntry>,
) -> Option<NodeId> {
    let eff_style: &ComputedStyle = match &style_override {
        Some(st) => st.as_ref(),
        None => sn.style.as_ref(),
    };
    let stretched = std::mem::take(&mut engine.stretch_next);

    if eff_style.display == Display::None {
        return None;
    }

    // Out-of-flow `position: fixed` elements are laid out against the page viewport
    // and repeated on every paginated page (excluded from normal flow & pagination).
    if !is_root && !is_fixed_root && eff_style.position == Position::Fixed {
        layout_fixed_box(sn, style_override, engine, struct_out);
        return None;
    }

    // Out-of-flow `position: absolute` elements resolve against the nearest non-static
    // containing block (`cb_abs` / `cb_avail_w`) rather than getting trapped in static wrappers!
    let hoist_to_cb = !is_root && !is_fixed_root && eff_style.position == Position::Absolute;
    let eff_avail_w = if hoist_to_cb {
        cb_avail_w
    } else {
        available_width
    };
    let mut local_abs: Vec<NodeId> = Vec::new();
    let establishes_cb =
        is_root || is_fixed_root || eff_style.position != Position::Static || eff_style.transform.is_some();

    let finish_node = |nid_opt: Option<NodeId>, cb_abs: &mut Vec<NodeId>| -> Option<NodeId> {
        if hoist_to_cb {
            if let Some(nid) = nid_opt {
                cb_abs.push(nid);
            }
            None
        } else {
            nid_opt
        }
    };

    let tag = match &sn.node.kind {
        DomNodeKind::Element(el) => el.tag.as_str(),
        DomNodeKind::Text(_) => "#text",
    };

    // Determine optional list marker.
    let list_marker = if eff_style.display == Display::ListItem {
        let idx = list_index.unwrap_or(1);
        format_list_marker(eff_style.list_style_type, idx)
    } else {
        None
    };

    // Semantic PDF structure node.
    let mut my_struct_children: Vec<StructureEntry> = Vec::new();
    let elem_lang = extract_elem_lang(sn);
    let is_decorative = is_decorative_element(sn);
    let my_struct_id = if engine.want_structure && !is_root && !is_decorative {
        map_pdf_struct_type(tag).map(|_| engine.alloc_struct_id())
    } else {
        None
    };
    let (lbl_struct_id, lbody_struct_id) = if tag == "li" && my_struct_id.is_some() {
        let lbl = if list_marker.is_some() {
            Some(engine.alloc_struct_id())
        } else {
            None
        };
        (lbl, Some(engine.alloc_struct_id()))
    } else {
        (None, None)
    };
    let content_struct_id = lbody_struct_id.or(my_struct_id);
    if my_struct_id.is_some() {
        engine.in_tagged = true;
    }
    if is_aria_hidden(sn) {
        engine.in_hidden = true;
    }

    // 1. HTML Table: delegate to dedicated table layout engine!
    if tag == "table" || eff_style.display == Display::Table {
        if engine.measuring {
            let (min_w, max_w) = measure_nested_table(sn, engine);
            let mut tstyle =
                computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
            tstyle.size = Size::auto();
            tstyle.padding = Rect::zero();
            tstyle.border = Rect::zero();
            let pid = payloads.len();
            payloads.push(TaffyNodePayload::MeasuredTable { min_w, max_w });
            return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
        }
        let bc_start = engine.break_candidates.len();
        let th_start = engine.table_headers.len();
        let table_box = layout_table(
            sn,
            eff_avail_w,
            stretched,
            engine,
            &mut my_struct_children,
            my_struct_id,
        );
        let bc_end = engine.break_candidates.len();
        let th_end = engine.table_headers.len();
        let tw = table_box.width;
        let th = table_box.height;
        let mut tstyle =
            computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
        tstyle.size = Size {
            width: length(tw),
            height: length(th),
        };
        tstyle.padding = Rect::zero();
        tstyle.border = Rect::zero();

        let pid = payloads.len();
        payloads.push(TaffyNodePayload::PreLaidOutTable {
            table_box: Some(Box::new(table_box)),
            bc_range: (bc_start, bc_end),
            th_range: (th_start, th_end),
        });
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Table",
                alt: None,
                lang: elem_lang,
                col_span: None,
                row_span: None,
                bbox: None,
                scope: None,
                children: my_struct_children,
            });
        } else {
            struct_out.extend(my_struct_children);
        }
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    let make_styled_ref = |override_opt: Option<Arc<ComputedStyle>>| -> StyledRef<'a> {
        match override_opt {
            Some(st) => StyledRef::Override(sn, st),
            None => StyledRef::Node(sn),
        }
    };

    // 2a. `<picture>` element: resolve supported `<source srcset>` or child `<img srcset/src>`.
    if tag == "picture" {
        let img_child = sn.children.iter().find(|c| {
            matches!(&c.node.kind, DomNodeKind::Element(e) if e.tag == "img")
        });
        let mut media: Option<DecodedMedia> = None;
        for ch in &sn.children {
            if let DomNodeKind::Element(el) = &ch.node.kind {
                if el.tag == "source" {
                    let mime = el.attr("type").unwrap_or("");
                    if !is_supported_image_mime(mime) {
                        continue;
                    }
                    if let Some(srcset) = el.attr("srcset") {
                        if let Some(cand) = select_srcset_candidate(srcset) {
                            if let Some(decoded) = engine.decode_media(cand) {
                                media = Some(decoded);
                                break;
                            }
                        }
                    }
                }
            }
        }
        let target_sn = img_child.unwrap_or(sn);
        if media.is_none() {
            if let DomNodeKind::Element(el) = &target_sn.node.kind {
                if let Some(srcset) = el.attr("srcset") {
                    if let Some(cand) = select_srcset_candidate(srcset) {
                        media = engine.decode_media(cand);
                    }
                }
                if media.is_none() {
                    if let Some(src) = el.attr("src") {
                        if !src.is_empty() {
                            media = engine.decode_media(src);
                        }
                    }
                }
            }
        }
        let pic_decorative = is_decorative || is_decorative_element(target_sn);
        let pic_struct_id = if engine.want_structure {
            if pic_decorative {
                Some(skia_safe::pdf::node_id::OTHER_ARTIFACT)
            } else {
                let sid = engine.alloc_struct_id();
                let alt = match &target_sn.node.kind {
                    DomNodeKind::Element(el) => el.attr("alt").map(|s| s.to_string()),
                    _ => None,
                };
                struct_out.push(StructureEntry {
                    node_id: sid,
                    pdf_type: "Figure",
                    alt,
                    lang: extract_elem_lang(target_sn).or(elem_lang),
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: None,
                    children: Vec::new(),
                });
                Some(sid)
            }
        } else {
            None
        };
        let target_style = &target_sn.style;
        let tstyle = as_replaced(computed_to_taffy_style(
            target_style,
            is_root,
            eff_avail_w,
            engine.page_content_h,
        ));
        let pid = payloads.len();
        match media {
            Some(DecodedMedia::Svg(svg)) => {
                payloads.push(TaffyNodePayload::SvgLeaf {
                    styled: StyledRef::Node(target_sn),
                    svg: Some(svg),
                    struct_id: pic_struct_id,
                });
            }
            Some(DecodedMedia::Raster(decoded)) => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: StyledRef::Node(target_sn),
                    decoded: Some(decoded),
                    struct_id: pic_struct_id,
                });
            }
            None => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: StyledRef::Node(target_sn),
                    decoded: None,
                    struct_id: pic_struct_id,
                });
            }
        }
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 2. Image element (`<img>`) — supports raster images, `srcset`, AND vector SVG.
    if tag == "img" {
        let (src, srcset, alt) = match &sn.node.kind {
            DomNodeKind::Element(el) => (
                el.attr("src").unwrap_or(""),
                el.attr("srcset"),
                if my_struct_id.is_some() {
                    el.attr("alt").map(|s| s.to_string())
                } else {
                    None
                },
            ),
            _ => ("", None, None),
        };
        let mut media = srcset
            .and_then(select_srcset_candidate)
            .and_then(|cand| engine.decode_media(cand));
        if media.is_none() && !src.is_empty() {
            media = engine.decode_media(src);
        }
        let leaf_struct_id = if is_decorative && engine.want_structure {
            Some(skia_safe::pdf::node_id::OTHER_ARTIFACT)
        } else {
            my_struct_id
        };
        let tstyle = as_replaced(computed_to_taffy_style(
            eff_style,
            is_root,
            eff_avail_w,
            engine.page_content_h,
        ));
        let pid = payloads.len();
        match media {
            Some(DecodedMedia::Svg(svg)) => {
                payloads.push(TaffyNodePayload::SvgLeaf {
                    styled: make_styled_ref(style_override),
                    svg: Some(svg),
                    struct_id: leaf_struct_id,
                });
            }
            Some(DecodedMedia::Raster(decoded)) => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: make_styled_ref(style_override),
                    decoded: Some(decoded),
                    struct_id: leaf_struct_id,
                });
            }
            None => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: make_styled_ref(style_override),
                    decoded: None,
                    struct_id: leaf_struct_id,
                });
            }
        }
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Figure",
                alt,
                lang: elem_lang,
                col_span: None,
                row_span: None,
                bbox: None,
                scope: None,
                children: Vec::new(),
            });
        }
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 2b. Inline vector `<svg>` element
    if tag == "svg" {
        let svg_xml = match &sn.node.kind {
            DomNodeKind::Element(el) => el.svg_xml.as_deref(),
            _ => None,
        };
        let alt = if my_struct_id.is_some() {
            match &sn.node.kind {
                DomNodeKind::Element(el) => el
                    .attr("aria-label")
                    .or_else(|| el.attr("title"))
                    .map(|s| s.to_string())
                    .or_else(|| svg_xml.and_then(extract_svg_title)),
                _ => None,
            }
        } else {
            None
        };
        let leaf_struct_id = if is_decorative && engine.want_structure {
            Some(skia_safe::pdf::node_id::OTHER_ARTIFACT)
        } else {
            my_struct_id
        };
        let parsed_svg = svg_xml.and_then(|xml| engine.decode_svg_xml(xml));
        let tstyle = as_replaced(computed_to_taffy_style(
            eff_style,
            is_root,
            eff_avail_w,
            engine.page_content_h,
        ));
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::SvgLeaf {
            styled: make_styled_ref(style_override),
            svg: parsed_svg,
            struct_id: leaf_struct_id,
        });
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Figure",
                alt,
                lang: elem_lang,
                col_span: None,
                row_span: None,
                bbox: None,
                scope: None,
                children: Vec::new(),
            });
        }
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 2c. Replaced HTML Form Controls (`<input>`, `<select>`, `<textarea>`, `<progress>`, `<meter>`)
    if matches!(tag, "input" | "select" | "textarea" | "progress" | "meter") {
        let Some((control, iw, ih)) = build_form_control(sn, eff_style, engine.fonts) else {
            return None;
        };
        let p_id = engine.fallback_paragraph(my_struct_id);
        if let Some(id) = p_id {
            struct_out.push(paragraph_entry(id, Vec::new()));
        }
        let tstyle =
            computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::FormControlLeaf {
            styled: make_styled_ref(style_override),
            control,
            intrinsic_w: iw,
            intrinsic_h: ih,
            struct_id: my_struct_id.or(p_id),
        });
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 3. Horizontal rule (`<hr>`) — layout artifact in tagged/PDF-UA documents.
    if tag == "hr" {
        let mut tstyle =
            computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
        if matches!(eff_style.height, Length::Auto) {
            let has_border = eff_style.border_top.width > 0.0
                || eff_style.border_bottom.width > 0.0
                || eff_style.border_left.width > 0.0
                || eff_style.border_right.width > 0.0;
            tstyle.size.height = length(if has_border { 0.0_f32 } else { 1.0_f32 });
        }
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::HrLeaf {
            styled: make_styled_ref(style_override),
            struct_id: if engine.want_structure {
                Some(skia_safe::pdf::node_id::LAYOUT_ARTIFACT)
            } else {
                None
            },
        });
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 4. Bare text node wrapped directly as an inline leaf.
    if matches!(&sn.node.kind, DomNodeKind::Text(_)) {
        let mut frags = Vec::new();
        collect_inline_fragment(
            sn,
            None,
            None,
            content_struct_id,
            &mut frags,
            engine,
            &mut my_struct_children,
        );
        if frags.is_empty() {
            return None;
        }
        let p_id = engine.fallback_paragraph(content_struct_id);
        if let Some(id) = p_id {
            for frag in &mut frags {
                frag.struct_node_id = Some(id);
            }
            struct_out.push(paragraph_entry(id, Vec::new()));
        }
        let content_struct_id = content_struct_id.or(p_id);
        let prepared = engine.prepare_inline(sn, frags, eff_style.text_indent);
        let tstyle =
            computed_to_taffy_style(eff_style, false, eff_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: make_styled_ref(style_override),
            prepared,
            struct_id: content_struct_id,
            list_marker: None,
            list_marker_struct_id: None,
        });
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 5. Block container with ONLY inline children -> single Taffy leaf with rich IFC!
    if !matches!(eff_style.display, Display::Flex | Display::InlineFlex | Display::Grid)
        && has_only_inline_children(sn)
    {
        let mut frags = Vec::new();
        let my_href = match &sn.node.kind {
            DomNodeKind::Element(el) if el.tag == "a" => el.attr("href"),
            _ => None,
        };
        let my_anchor = match &sn.node.kind {
            DomNodeKind::Element(el) => el.id.as_deref(),
            _ => None,
        };
        let p_id = engine.fallback_paragraph(content_struct_id);
        let content_struct_id = content_struct_id.or(p_id);
        collect_inline_fragments(
            &sn.children,
            my_href,
            my_anchor,
            content_struct_id,
            &mut frags,
            engine,
            &mut my_struct_children,
        );
        let prepared = engine.prepare_inline(sn, frags, eff_style.text_indent);
        let tstyle =
            computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: make_styled_ref(style_override),
            prepared,
            struct_id: content_struct_id,
            list_marker,
            list_marker_struct_id: lbl_struct_id,
        });
        if let Some(sid) = my_struct_id {
            if let Some(pdf_type) = map_pdf_struct_type(tag) {
                let alt = if is_pdf_heading_type(pdf_type) {
                    extract_heading_title(sn)
                } else if pdf_type == "Link" {
                    link_description(sn)
                } else {
                    None
                };
                if let Some(lbody_id) = lbody_struct_id {
                    let mut li_children = Vec::new();
                    if let Some(lbl_id) = lbl_struct_id {
                        li_children.push(StructureEntry {
                            node_id: lbl_id,
                            pdf_type: "Lbl",
                            alt: None,
                            lang: None,
                            col_span: None,
                            row_span: None,
                            bbox: None,
                            scope: None,
                            children: Vec::new(),
                        });
                    }
                    li_children.push(StructureEntry {
                        node_id: lbody_id,
                        pdf_type: "LBody",
                        alt: None,
                        lang: None,
                        col_span: None,
                        row_span: None,
                        bbox: None,
                        scope: None,
                        children: my_struct_children,
                    });
                    struct_out.push(StructureEntry {
                        node_id: sid,
                        pdf_type: "LI",
                        alt,
                        lang: elem_lang,
                        col_span: None,
                        row_span: None,
                        bbox: None,
                        scope: None,
                        children: li_children,
                    });
                } else {
                    struct_out.push(StructureEntry {
                        node_id: sid,
                        pdf_type,
                        alt,
                        lang: elem_lang,
                        col_span: None,
                        row_span: None,
                        bbox: None,
                        scope: None,
                        children: my_struct_children,
                    });
                }
            }
        } else if let Some(id) = p_id {
            struct_out.push(paragraph_entry(id, my_struct_children));
        } else {
            struct_out.extend(my_struct_children);
        }
        return finish_node(taffy.new_leaf_with_context(tstyle, pid).ok(), cb_abs);
    }

    // 6. General container (block / flex / grid): group consecutive inline runs into anonymous blocks.
    let mut child_ids: Vec<NodeId> = Vec::new();
    // `<ol reversed>` counts down from its number of items, and `<li value>` sets the count.
    let ol_reversed = matches!(&sn.node.kind,
        DomNodeKind::Element(el) if el.tag == "ol" && el.attr("reversed").is_some());
    let mut ol_counter: i64 = match &sn.node.kind {
        DomNodeKind::Element(el) if el.tag == "ol" => {
            el.attr("start").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or_else(|| {
                if ol_reversed {
                    sn.children.iter().filter(|c| c.style.display == Display::ListItem).count() as i64
                } else {
                    1
                }
            })
        }
        _ => 1,
    };

    let child_avail_w = resolve_inner_width(eff_style, eff_avail_w);
    let next_cb_avail_w = if establishes_cb {
        child_avail_w
    } else {
        cb_avail_w
    };
    let child_abs_target: &mut Vec<NodeId> = if establishes_cb {
        &mut local_abs
    } else {
        cb_abs
    };
    let mut pending_inline: Vec<&'a StyledNode> = Vec::new();

    let make_anon_inline_leaf = |nodes: &[&'a StyledNode],
                                 taffy: &mut TaffyTree<usize>,
                                 payloads: &mut Vec<TaffyNodePayload<'a>>,
                                 engine: &mut LayoutEngine<'_, '_>,
                                 struct_children: &mut Vec<StructureEntry>,
                                 parent_style: &ComputedStyle,
                                 text_indent: Length,
                                 shrink_in_flex: bool|
     -> Option<NodeId> {
        let has_meaningful = nodes.iter().any(|n| match &n.node.kind {
            DomNodeKind::Text(t) => {
                !t.chars().all(is_css_space)
                    || matches!(n.style.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap)
            }
            DomNodeKind::Element(_) => true,
        });
        if !has_meaningful {
            return None;
        }
        let mut frags = Vec::new();
        let p_id = engine.fallback_paragraph(content_struct_id);
        let mut p_children = Vec::new();
        collect_inline_fragments_refs(
            nodes,
            None,
            None,
            content_struct_id.or(p_id),
            p_id.is_none(),
            &mut frags,
            engine,
            if p_id.is_some() { &mut p_children } else { struct_children },
        );
        if let Some(id) = p_id {
            struct_children.push(paragraph_entry(id, p_children));
        }
        if frags.is_empty() {
            return None;
        }

        let mut anon_style = parent_style.clone();
        anon_style.display = Display::Block;
        anon_style.position = Position::Static;
        anon_style.width = Length::Auto;
        anon_style.height = Length::Auto;
        anon_style.min_width = if shrink_in_flex {
            Length::Px(0.0)
        } else {
            Length::Auto
        };
        anon_style.min_height = Length::Auto;
        anon_style.max_width = Length::Auto;
        anon_style.max_height = Length::Auto;
        anon_style.margin = crate::css::EdgeLengths {
            top: Length::Px(0.0),
            right: Length::Px(0.0),
            bottom: Length::Px(0.0),
            left: Length::Px(0.0),
        };
        anon_style.padding = crate::css::EdgeLengths::default();
        anon_style.border_top.width = 0.0;
        anon_style.border_right.width = 0.0;
        anon_style.border_bottom.width = 0.0;
        anon_style.border_left.width = 0.0;
        anon_style.background_color = None;
        anon_style.background_image = None;
        anon_style.content = None;
        anon_style.box_shadows.clear();
        anon_style.transform = None;
        anon_style.text_indent = text_indent;
        anon_style.flex_shrink = if shrink_in_flex { 1.0 } else { 0.0 };

        let prepared = engine.prepare_inline(nodes[0], frags, text_indent);
        let tstyle = computed_to_taffy_style(&anon_style, false, child_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: StyledRef::Anon(engine.styles.share(anon_style)),
            prepared,
            struct_id: content_struct_id.or(p_id),
            list_marker: None,
            list_marker_struct_id: None,
        });
        taffy.new_leaf_with_context(tstyle, pid).ok()
    };

    let flush_inline = |pending: &mut Vec<&'a StyledNode>,
                        taffy: &mut TaffyTree<usize>,
                        payloads: &mut Vec<TaffyNodePayload<'a>>,
                        engine: &mut LayoutEngine<'_, '_>,
                        struct_children: &mut Vec<StructureEntry>,
                        child_ids: &mut Vec<NodeId>,
                        parent_style: &ComputedStyle,
                        abs_target: &mut Vec<NodeId>| {
        if pending.is_empty() {
            return;
        }
        // Only the container's first formatted line is indented, not text after a nested block.
        let text_indent = if child_ids.is_empty() {
            parent_style.text_indent
        } else {
            Length::Px(0.0)
        };
        let has_inline_box = pending.iter().any(|n| !is_pure_inline_subtree(n));
        if !has_inline_box {
            if let Some(nid) = make_anon_inline_leaf(
                pending,
                taffy,
                payloads,
                engine,
                struct_children,
                parent_style,
                text_indent,
                false,
            ) {
                child_ids.push(nid);
            }
            pending.clear();
            return;
        }

        // Group consecutive inline text + inline-level boxes (`<img>`, `<svg>`, `inline-block`,
        // form controls, `::before`/`::after` badges) inside an anonymous wrapping flex-row!
        let mut row_children: Vec<NodeId> = Vec::new();
        // Only the first item of the row is indented: a text leaf indents its own first line
        // (percentages resolved here, since the leaf shrinks to fit), a box gets a margin below.
        // Rows keep DOM order in RTL, so there the indent needs a single item to be on the right.
        let is_rtl = parent_style.direction == crate::css::Direction::Rtl;
        let leaf_indent = if is_rtl {
            Length::Px(0.0)
        } else {
            // The width is not known yet while measuring table cells.
            let basis = if child_avail_w.is_finite() { child_avail_w } else { 0.0 };
            Length::Px(text_indent.resolve_px(basis).unwrap_or(0.0))
        };
        let mut first_box: Option<&'a StyledNode> = None;
        let mut sub_inline: Vec<&'a StyledNode> = Vec::new();
        for &node in pending.iter() {
            if !is_pure_inline_subtree(node) {
                if !sub_inline.is_empty() {
                    if let Some(nid) = make_anon_inline_leaf(
                        &sub_inline,
                        taffy,
                        payloads,
                        engine,
                        struct_children,
                        parent_style,
                        if row_children.is_empty() { leaf_indent } else { Length::Px(0.0) },
                        true,
                    ) {
                        row_children.push(nid);
                    }
                    sub_inline.clear();
                }
                if let Some(nid) = build_taffy_tree(
                    node,
                    with_percent_heights_of(&node.style, parent_style, child_avail_w).map(Arc::new),
                    false,
                    false,
                    child_avail_w,
                    next_cb_avail_w,
                    abs_target,
                    None,
                    taffy,
                    payloads,
                    engine,
                    struct_children,
                ) {
                    if taffy.get_node_context(nid).is_some() {
                        if row_children.is_empty() {
                            first_box = Some(node);
                        }
                        row_children.push(nid);
                    }
                }
            } else {
                sub_inline.push(node);
            }
        }
        if !sub_inline.is_empty() {
            if let Some(nid) = make_anon_inline_leaf(
                &sub_inline,
                taffy,
                payloads,
                engine,
                struct_children,
                parent_style,
                if row_children.is_empty() { leaf_indent } else { Length::Px(0.0) },
                true,
            ) {
                row_children.push(nid);
            }
        }
        pending.clear();

        if row_children.is_empty() {
            return;
        }
        if let Some(node) = first_box {
            if text_indent != Length::Px(0.0) && (!is_rtl || row_children.len() == 1) {
                indent_inline_box(
                    taffy,
                    row_children[0],
                    &node.style,
                    text_indent,
                    is_rtl,
                    child_avail_w,
                );
            }
        }

        let mut row_style = parent_style.clone();
        row_style.display = Display::Flex;
        row_style.position = Position::Static;
        row_style.flex_direction = FlexDirection::Row;
        // A `nowrap` line of text and boxes is one unbreakable piece of a table column.
        let one_line = engine.measuring
            && matches!(parent_style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
        row_style.flex_wrap = if one_line { FlexWrap::NoWrap } else { FlexWrap::Wrap };
        row_style.align_items = AlignItems::Center;
        row_style.justify_content = match parent_style.text_align.resolve(parent_style.direction) {
            TextAlign::Center => JustifyContent::Center,
            TextAlign::Right => JustifyContent::FlexEnd,
            _ => JustifyContent::FlexStart,
        };
        row_style.width = Length::Auto;
        row_style.height = Length::Auto;
        row_style.min_width = Length::Auto;
        row_style.min_height = Length::Auto;
        row_style.max_width = Length::Auto;
        row_style.max_height = Length::Auto;
        row_style.margin = crate::css::EdgeLengths::default();
        row_style.padding = crate::css::EdgeLengths::default();
        row_style.border_top.width = 0.0;
        row_style.border_right.width = 0.0;
        row_style.border_bottom.width = 0.0;
        row_style.border_left.width = 0.0;
        row_style.background_color = None;
        row_style.background_image = None;
        row_style.content = None;
        row_style.box_shadows.clear();
        row_style.transform = None;
        row_style.row_gap = 0.0;
        row_style.column_gap = 0.0;

        let tstyle = computed_to_taffy_style(&row_style, false, child_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::Container {
            styled: StyledRef::Anon(engine.styles.share(row_style)),
            struct_id: content_struct_id,
            list_marker: None,
            list_marker_struct_id: None,
        });
        if let Ok(nid) = taffy.new_with_children(tstyle, &row_children) {
            let _ = taffy.set_node_context(nid, Some(pid));
            child_ids.push(nid);
        }
    };

    let is_flex_or_grid = matches!(
        eff_style.display,
        Display::Flex | Display::InlineFlex | Display::Grid
    );

    for ch in &sn.children {
        if ch.style.display == Display::None {
            continue;
        }
        if !is_flex_or_grid && is_inline_level_flow(ch) {
            pending_inline.push(ch);
            continue;
        }
        flush_inline(
            &mut pending_inline,
            taffy,
            payloads,
            engine,
            &mut my_struct_children,
            &mut child_ids,
            eff_style,
            child_abs_target,
        );
        // Skip pure whitespace text nodes directly inside flex/grid containers.
        if let DomNodeKind::Text(t) = &ch.node.kind {
            if t.chars().all(is_css_space) {
                continue;
            }
        }

        let item_idx = if ch.style.display == Display::ListItem {
            let value = match &ch.node.kind {
                DomNodeKind::Element(el) => el.attr("value").and_then(|v| v.trim().parse().ok()),
                DomNodeKind::Text(_) => None,
            };
            let cur = value.unwrap_or(ol_counter);
            ol_counter = if ol_reversed { cur - 1 } else { cur + 1 };
            Some(cur.max(0) as usize)
        } else {
            None
        };

        // An inline wrapper around a box (`<a><img></a>`) is laid out like a block here, but it
        // starts an indented line only when it comes first in this container.
        let wrapper_style = if !is_flex_or_grid && ch.style.display == Display::Inline {
            let line_indent = if child_ids.is_empty() {
                eff_style.text_indent
            } else {
                Length::Px(0.0)
            };
            with_text_indent(&ch.style, line_indent)
        } else if !is_flex_or_grid && ch.style.width == Length::Auto && is_replaced(ch) {
            with_percent_heights_of(&ch.style, eff_style, child_avail_w).map(Arc::new)
        } else {
            None
        };
        engine.stretch_next = eff_style.display == Display::Grid
            || (matches!(eff_style.display, Display::Flex | Display::InlineFlex)
                && matches!(
                    eff_style.flex_direction,
                    FlexDirection::Column | FlexDirection::ColumnReverse
                ));

        if let Some(nid) = build_taffy_tree(
            ch,
            wrapper_style,
            false,
            false,
            child_avail_w,
            next_cb_avail_w,
            child_abs_target,
            item_idx,
            taffy,
            payloads,
            engine,
            &mut my_struct_children,
        ) {
            if taffy.get_node_context(nid).is_some() {
                child_ids.push(nid);
            }
        }
    }

    flush_inline(
        &mut pending_inline,
        taffy,
        payloads,
        engine,
        &mut my_struct_children,
        &mut child_ids,
        eff_style,
        child_abs_target,
    );

    // Attach any `position: absolute` descendants that hoisted up to this containing block.
    if establishes_cb && !local_abs.is_empty() {
        child_ids.extend(local_abs);
    }

    let tstyle =
        computed_to_taffy_style(eff_style, is_root, eff_avail_w, engine.page_content_h);
    let pid = payloads.len();
    payloads.push(TaffyNodePayload::Container {
        styled: make_styled_ref(style_override),
        struct_id: content_struct_id,
        list_marker,
        list_marker_struct_id: lbl_struct_id,
    });

    if let Some(sid) = my_struct_id {
        if let Some(pdf_type) = map_pdf_struct_type(tag) {
            let alt = if is_pdf_heading_type(pdf_type) {
                extract_heading_title(sn)
            } else if pdf_type == "Link" {
                link_description(sn)
            } else {
                None
            };
            if let Some(lbody_id) = lbody_struct_id {
                let mut li_children = Vec::new();
                if let Some(lbl_id) = lbl_struct_id {
                    li_children.push(StructureEntry {
                        node_id: lbl_id,
                        pdf_type: "Lbl",
                        alt: None,
                        lang: None,
                        col_span: None,
                        row_span: None,
                        bbox: None,
                        scope: None,
                        children: Vec::new(),
                    });
                }
                li_children.push(StructureEntry {
                    node_id: lbody_id,
                    pdf_type: "LBody",
                    alt: None,
                    lang: None,
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: None,
                    children: my_struct_children,
                });
                struct_out.push(StructureEntry {
                    node_id: sid,
                    pdf_type: "LI",
                    alt,
                    lang: elem_lang,
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: None,
                    children: li_children,
                });
            } else {
                struct_out.push(StructureEntry {
                    node_id: sid,
                    pdf_type,
                    alt,
                    lang: elem_lang,
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: None,
                    children: my_struct_children,
                });
            }
        }
    } else {
        struct_out.extend(my_struct_children);
    }

    let nid = taffy.new_with_children(tstyle, &child_ids).ok()?;
    let _ = taffy.set_node_context(nid, Some(pid));
    finish_node(Some(nid), cb_abs)
}

/// Copy of `s` with another `text-indent`, or `None` when it already has that value.
#[inline(never)]
fn with_text_indent(s: &ComputedStyle, text_indent: Length) -> Option<Arc<ComputedStyle>> {
    (s.text_indent != text_indent).then(|| {
        let mut style = s.clone();
        style.text_indent = text_indent;
        Arc::new(style)
    })
}

/// Moves the inline box that starts an indented line by `text_indent`, through its margin.
/// Kept out of line so the recursive `build_taffy_tree` frame stays small.
#[inline(never)]
fn indent_inline_box(
    taffy: &mut TaffyTree<usize>,
    nid: NodeId,
    s: &ComputedStyle,
    text_indent: Length,
    is_rtl: bool,
    basis: f32,
) {
    let Ok(mut style) = taffy.style(nid).cloned() else {
        return;
    };
    if is_rtl {
        style.margin.right = to_taffy_lpa(add_lengths(s.margin.right, text_indent), basis);
    } else {
        style.margin.left = to_taffy_lpa(add_lengths(s.margin.left, text_indent), basis);
    }
    let _ = taffy.set_style(nid, style);
}

fn resolve_inner_width(s: &ComputedStyle, parent_w: f32) -> f32 {
    if parent_w.is_infinite() && !matches!(s.width, Length::Px(_)) {
        return parent_w;
    }
    let pl = s.padding.left.resolve_px(parent_w).unwrap_or(0.0).max(0.0);
    let pr = s.padding.right.resolve_px(parent_w).unwrap_or(0.0).max(0.0);
    let frame = pl + pr + s.border_left.width + s.border_right.width;
    // A specified width is the content width unless `box-sizing: border-box`.
    let outer_of = |v: f32| match s.box_sizing {
        crate::css::BoxSizing::ContentBox => v.max(0.0) + frame,
        crate::css::BoxSizing::BorderBox => v.max(0.0),
    };
    let mut outer = match s.width {
        // An auto width fills what the element's own margins leave of the parent.
        Length::Auto => {
            parent_w
                - s.margin.left.resolve_px(parent_w).unwrap_or(0.0)
                - s.margin.right.resolve_px(parent_w).unwrap_or(0.0)
        }
        w => outer_of(w.resolve_px(parent_w).unwrap_or(0.0)),
    };
    if let Some(max) = s.max_width.resolve_px(parent_w) {
        outer = outer.min(outer_of(max));
    }
    if let Some(min) = s.min_width.resolve_px(parent_w) {
        outer = outer.max(outer_of(min));
    }
    (outer - frame).max(1.0)
}

/// Taffy stretches a block child without a width across its container, which images and SVGs
/// do not do. Such a child gets no container height for percentages, so `build_taffy_tree`
/// resolves its percentage heights beforehand (`with_percent_heights_of`).
fn as_replaced(mut style: Style) -> Style {
    style.item_is_table = style.size.width.is_auto();
    style
}

fn is_replaced(sn: &StyledNode) -> bool {
    matches!(&sn.node.kind, DomNodeKind::Element(e) if matches!(e.tag.as_str(), "img" | "svg" | "picture"))
}

/// A box on a line (`<img style="max-height: 100%">`) sits in an anonymous row of auto height, so
/// its percentage heights are resolved here against a container with a height in pixels.
fn with_percent_heights_of(
    style: &ComputedStyle,
    container: &ComputedStyle,
    container_w: f32,
) -> Option<ComputedStyle> {
    let Length::Px(h) = container.height else {
        return None;
    };
    let relative = |l: Length| matches!(l, Length::Percent(_) | Length::Calc { .. });
    if !relative(style.height) && !relative(style.min_height) && !relative(style.max_height) {
        return None;
    }
    let content_h = match container.box_sizing {
        crate::css::BoxSizing::ContentBox => h,
        crate::css::BoxSizing::BorderBox => {
            let pad = |l: Length| l.resolve_px(container_w).unwrap_or(0.0).max(0.0);
            h - pad(container.padding.top)
                - pad(container.padding.bottom)
                - container.border_top.width
                - container.border_bottom.width
        }
    }
    .max(0.0);
    let mut st = style.clone();
    for l in [&mut st.height, &mut st.min_height, &mut st.max_height] {
        if relative(*l) {
            *l = Length::Px(l.resolve_px(content_h).unwrap_or(0.0).max(0.0));
        }
    }
    Some(st)
}

/// Style of the document root, laid out at the full `page_w`. Taffy places a root at its origin
/// and gives an auto-width root the whole width, so its margins become padding here, and its
/// width and `max-width` are resolved against the page. The bottom margin is left out, so that it
/// cannot add a page of its own.
fn root_box_style(s: &ComputedStyle, page_w: f32) -> ComputedStyle {
    let px = |l: Length| l.resolve_px(page_w).unwrap_or(0.0);
    let (pad_l, pad_r) = (px(s.padding.left).max(0.0), px(s.padding.right).max(0.0));
    let frame = pad_l + pad_r + s.border_left.width + s.border_right.width;
    let content_box = s.box_sizing == crate::css::BoxSizing::ContentBox;
    let outer_of = |v: f32| if content_box { v.max(0.0) + frame } else { v.max(0.0) };
    let (ml, mr) = (px(s.margin.left), px(s.margin.right));
    let mut w = match s.width {
        Length::Auto => page_w - ml - mr,
        l => outer_of(px(l)),
    };
    if let Some(max) = s.max_width.resolve_px(page_w) {
        w = w.min(outer_of(max));
    }
    if let Some(min) = s.min_width.resolve_px(page_w) {
        w = w.max(outer_of(min));
    }
    let w = w.max(frame);
    let spare = page_w - ml - mr - w;
    let left = ml
        + match (s.margin.left, s.margin.right) {
            (Length::Auto, Length::Auto) => spare / 2.0,
            (Length::Auto, _) => spare,
            _ => 0.0,
        }
        .max(0.0);
    let full_w = page_w.max(left + w);

    let mut st = s.clone();
    st.padding.left = Length::Px(left + pad_l);
    st.padding.right = Length::Px(full_w - left - w + pad_r);
    st.padding.top = Length::Px(px(s.margin.top) + px(s.padding.top).max(0.0));
    st.padding.bottom = Length::Px(px(s.padding.bottom).max(0.0));
    st.margin = crate::css::EdgeLengths {
        top: Length::Px(0.0),
        right: Length::Px(0.0),
        bottom: Length::Px(0.0),
        left: Length::Px(0.0),
    };
    let new_frame = full_w - w + frame;
    st.width = Length::Px(if content_box { full_w - new_frame } else { full_w });
    st.min_width = Length::Auto;
    st.max_width = Length::Auto;
    st
}

fn measure_taffy_payload(
    payload: &TaffyNodePayload<'_>,
    known_dimensions: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    fonts: &FontRegistry,
) -> Size<f32> {
    match payload {
        TaffyNodePayload::InlineLeaf {
            styled, prepared, ..
        } => {
            let st = styled.style();
            let allow_wrap = !matches!(
                st.white_space,
                crate::css::WhiteSpace::NoWrap | crate::css::WhiteSpace::Pre
            );
            let max_w = match (known_dimensions.width, available_space.width) {
                (Some(w), _) => Some(w),
                (None, AvailableSpace::Definite(w)) => Some(w),
                (None, AvailableSpace::MinContent) => Some(prepared.min_content_w),
                (None, AvailableSpace::MaxContent) => None,
            };
            // `available_space` is the content box here; intrinsic sizing ignores percentages.
            let indent = prepared.resolve_text_indent(match available_space.width {
                AvailableSpace::Definite(w) => w,
                _ => 0.0,
            });
            let (w, h) = measure_prepared_inline(prepared, max_w, indent, allow_wrap, fonts);
            Size {
                width: known_dimensions.width.unwrap_or(w.ceil()),
                height: known_dimensions.height.unwrap_or(h.ceil()),
            }
        }
        TaffyNodePayload::ImageLeaf {
            decoded, styled, ..
        } => {
            let (nat_w, nat_h) = decoded
                .as_ref()
                .map(|d| (d.natural_width, d.natural_height))
                .unwrap_or((0.0, 0.0));
            measure_replaced_size(nat_w, nat_h, known_dimensions, available_space, styled.style())
        }
        TaffyNodePayload::SvgLeaf { svg, styled, .. } => {
            let (nat_w, nat_h) = svg
                .as_ref()
                .map(|s| s.intrinsic_size())
                .unwrap_or((0.0, 0.0));
            measure_replaced_size(nat_w, nat_h, known_dimensions, available_space, styled.style())
        }
        TaffyNodePayload::HrLeaf { .. } => Size {
            width: known_dimensions.width.unwrap_or(match available_space.width {
                AvailableSpace::Definite(w) => w,
                _ => 100.0,
            }),
            height: known_dimensions.height.unwrap_or(0.0),
        },
        TaffyNodePayload::FormControlLeaf {
            intrinsic_w,
            intrinsic_h,
            ..
        } => Size {
            width: known_dimensions.width.unwrap_or(*intrinsic_w),
            height: known_dimensions.height.unwrap_or(*intrinsic_h),
        },
        TaffyNodePayload::PreLaidOutTable { table_box, .. } => {
            let tb = table_box.as_ref().unwrap();
            Size {
                width: known_dimensions.width.unwrap_or(tb.width),
                height: known_dimensions.height.unwrap_or(tb.height),
            }
        }
        TaffyNodePayload::MeasuredTable { min_w, max_w } => Size {
            width: known_dimensions.width.unwrap_or(match available_space.width {
                AvailableSpace::Definite(w) => w.min(*max_w).max(*min_w),
                AvailableSpace::MinContent => *min_w,
                AvailableSpace::MaxContent => *max_w,
            }),
            height: 0.0,
        },
        TaffyNodePayload::Container { .. } => Size::ZERO,
    }
}

/// Lays out a `position: fixed` box against the page content viewport `(0, 0, page_content_w, page_content_h)`
/// and appends it to `engine.fixed_boxes`, without polluting normal document break candidates or table headers.
#[inline(never)]
fn layout_fixed_box(
    sn: &StyledNode,
    style_override: Option<Arc<ComputedStyle>>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_out: &mut Vec<StructureEntry>,
) {
    if engine.measuring {
        return;
    }
    let bc_saved = engine.break_candidates.len();
    let th_saved = engine.table_headers.len();
    let vp_w = engine.page_content_w;
    let vp_h = engine.page_content_h;

    let mut taffy: TaffyTree<usize> = TaffyTree::new();
    let mut payloads: Vec<TaffyNodePayload<'_>> = Vec::new();

    let mut dummy_abs: Vec<NodeId> = Vec::new();
    // Fixed boxes are painted apart from the elements around them.
    let in_tagged = std::mem::replace(&mut engine.in_tagged, false);
    let fixed_root = build_taffy_tree(
        sn,
        style_override,
        false,
        true,
        vp_w,
        vp_w,
        &mut dummy_abs,
        None,
        &mut taffy,
        &mut payloads,
        engine,
        struct_out,
    );
    engine.in_tagged = in_tagged;
    if let Some(fixed_nid) = fixed_root {
        let vp_style = Style {
            display: taffy::Display::Block,
            size: Size {
                width: length(vp_w),
                height: length(vp_h),
            },
            ..Style::default()
        };
        if let Ok(vp_nid) = taffy.new_with_children(vp_style, &[fixed_nid]) {
            let fonts = engine.fonts;
            let _ = taffy.compute_layout_with_measure(
                vp_nid,
                Size {
                    width: AvailableSpace::Definite(vp_w),
                    height: AvailableSpace::Definite(vp_h),
                },
                |known_dimensions, available_space, _node_id, node_context, _style| {
                    let Some(&mut pid) = node_context else {
                        return Size::ZERO;
                    };
                    measure_taffy_payload(&payloads[pid], known_dimensions, available_space, fonts)
                },
            );

            let fixed_box =
                extract_laid_out_box(fixed_nid, 0.0, 0.0, &taffy, &mut payloads, engine, None);
            engine.fixed_boxes.push(fixed_box);
        }
    }

    // Fixed boxes never participate in document pagination flow.
    engine.break_candidates.truncate(bc_saved);
    engine.table_headers.truncate(th_saved);
}

/// Runs Taffy over a built tree. Laying out and measuring share this one function because every
/// distinct measure closure would compile another copy of Taffy into the Wasm binary.
#[inline(never)]
fn compute_taffy_layout(
    taffy: &mut TaffyTree<usize>,
    root: NodeId,
    available_width: AvailableSpace,
    payloads: &[TaffyNodePayload<'_>],
    fonts: &FontRegistry,
    intrinsic: bool,
) {
    let _ = taffy.compute_layout_with_measure(
        root,
        Size {
            width: available_width,
            height: AvailableSpace::MaxContent,
        },
        |known_dimensions, available_space, _node_id, node_context, _style| {
            let Some(&mut pid) = node_context else {
                return Size::ZERO;
            };
            if intrinsic {
                measure_intrinsic_payload(&payloads[pid], known_dimensions, available_space, fonts)
            } else {
                measure_taffy_payload(&payloads[pid], known_dimensions, available_space, fonts)
            }
        },
    );
}

/// Number of Taffy nodes `build_taffy_tree` is expected to make for `sn`: one per box, plus one
/// for each run of text next to boxes. Tables lay out their cells separately.
fn count_layout_nodes(sn: &StyledNode) -> usize {
    if sn.style.display == Display::None {
        return 0;
    }
    let is_table = sn.style.display == Display::Table
        || matches!(&sn.node.kind, DomNodeKind::Element(e) if e.tag == "table");
    if is_table {
        return 1;
    }
    let mut boxes = 0;
    let mut text_runs = 0;
    let mut in_text_run = false;
    for ch in &sn.children {
        if is_pure_inline_subtree(ch) {
            let collapsed = matches!(&ch.node.kind, DomNodeKind::Text(t) if t.chars().all(is_css_space));
            if !in_text_run && !collapsed {
                text_runs += 1;
                in_text_run = true;
            }
        } else {
            boxes += count_layout_nodes(ch);
            in_text_run = false;
        }
    }
    // Text alone is part of its block's own node.
    1 + if boxes == 0 { 0 } else { boxes + text_runs }
}

#[allow(clippy::too_many_arguments)]
fn layout_subtree(
    root: &StyledNode,
    root_style_override: Option<Arc<ComputedStyle>>,
    available_width: f32,
    origin_x: f32,
    origin_y: f32,
    engine: &mut LayoutEngine<'_, '_>,
    struct_out: &mut Vec<StructureEntry>,
    table_id: Option<usize>,
) -> LaidOutBox {
    // A Taffy node takes about 1 KB, so storage that doubles while it grows would set the memory
    // peak of the whole render.
    let node_estimate = count_layout_nodes(root);
    let mut taffy: TaffyTree<usize> = TaffyTree::with_capacity(node_estimate);
    let mut payloads: Vec<TaffyNodePayload<'_>> = Vec::with_capacity(node_estimate);

    let mut dummy_abs: Vec<NodeId> = Vec::new();
    let Some(root_nid) = build_taffy_tree(
        root,
        root_style_override,
        true,
        false,
        available_width,
        available_width,
        &mut dummy_abs,
        None,
        &mut taffy,
        &mut payloads,
        engine,
        struct_out,
    ) else {
        return empty_box(root, origin_x, origin_y, available_width, 0.0);
    };

    let available = AvailableSpace::Definite(available_width);
    compute_taffy_layout(&mut taffy, root_nid, available, &payloads, engine.fonts, false);

    extract_laid_out_box(
        root_nid,
        origin_x,
        origin_y,
        &taffy,
        &mut payloads,
        engine,
        table_id,
    )
}

fn measure_replaced_size(
    nat_w: f32,
    nat_h: f32,
    known_dimensions: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    style: &ComputedStyle,
) -> Size<f32> {
    // While laying out, Taffy gives a specified size only as the available space.
    let definite = |space: AvailableSpace| match space {
        AvailableSpace::Definite(v) => Some(v),
        _ => None,
    };
    let specified_w = (style.width != Length::Auto).then(|| definite(available_space.width));
    let specified_h =
        matches!(style.height, Length::Px(_)).then(|| definite(available_space.height));
    let known_dimensions = Size {
        width: known_dimensions.width.or(specified_w.flatten()),
        height: known_dimensions.height.or(specified_h.flatten()),
    };
    match (known_dimensions.width, known_dimensions.height) {
        (Some(w), Some(h)) => Size { width: w, height: h },
        (Some(w), None) if nat_w > 0.0 => Size {
            width: w,
            height: w * (nat_h / nat_w),
        },
        (None, Some(h)) if nat_h > 0.0 => Size {
            width: h * (nat_w / nat_h),
            height: h,
        },
        _ => {
            let avail_w = match available_space.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            };
            if nat_w > 0.0
                && nat_h > 0.0
                && style.width == Length::Auto
                && style.height == Length::Auto
            {
                // Taffy limits each axis on its own, which would distort the image.
                let width_limit = |l: Length| match (l, avail_w) {
                    (Length::Px(v), _) => Some(v),
                    (l, Some(basis)) => l.resolve_px(basis),
                    _ => None,
                };
                let height_limit = |l: Length| match l {
                    Length::Px(v) => Some(v),
                    _ => None,
                };
                let max_w = width_limit(style.max_width)
                    .into_iter()
                    .chain(avail_w)
                    .fold(f32::INFINITY, f32::min);
                let (width, height) = constrain_replaced(
                    (nat_w, nat_h),
                    (width_limit(style.min_width).unwrap_or(0.0), max_w),
                    (
                        height_limit(style.min_height).unwrap_or(0.0),
                        height_limit(style.max_height).unwrap_or(f32::INFINITY),
                    ),
                );
                return Size { width, height };
            }
            let max_w = match avail_w {
                Some(w) if nat_w > w && nat_w > 0.0 => w,
                _ => nat_w,
            };
            let h = if nat_w > 0.0 {
                max_w * (nat_h / nat_w)
            } else {
                nat_h
            };
            Size {
                width: max_w,
                height: h,
            }
        }
    }
}

/// Size of a replaced element with an automatic width and height within its minimum and maximum
/// width and height, keeping its aspect ratio where it can (CSS 2.1, section 10.4).
fn constrain_replaced((w, h): (f32, f32), (min_w, max_w): (f32, f32), (min_h, max_h): (f32, f32)) -> (f32, f32) {
    let max_w = max_w.max(min_w);
    let max_h = max_h.max(min_h);
    if w > max_w && h > max_h {
        if max_w / w <= max_h / h {
            (max_w, min_h.max(max_w * h / w))
        } else {
            (min_w.max(max_h * w / h), max_h)
        }
    } else if w < min_w && h < min_h {
        if min_w / w <= min_h / h {
            (max_w.min(min_h * w / h), min_h)
        } else {
            (min_w, max_h.min(min_w * h / w))
        }
    } else if w < min_w && h > max_h {
        (min_w, max_h)
    } else if w > max_w && h < min_h {
        (max_w, min_h)
    } else if w > max_w {
        (max_w, min_h.max(max_w * h / w))
    } else if w < min_w {
        (min_w, max_h.min(min_w * h / w))
    } else if h > max_h {
        (min_w.max(max_h * w / h), max_h)
    } else if h < min_h {
        (max_w.min(min_h * w / h), min_h)
    } else {
        (w, h)
    }
}

/// Boxes live until the document is painted, so they do not own a copy of their element name.
fn static_tag(tag: &str) -> &'static str {
    const TAGS: [&str; 38] = [
        "p", "td", "th", "tr", "div", "span", "li", "a", "table", "thead", "tbody", "tfoot",
        "caption", "ul", "ol", "img", "svg", "hr", "body", "h1", "h2", "h3", "h4", "h5", "h6",
        "section", "article", "header", "footer", "main", "pre", "blockquote", "input", "button",
        "select", "textarea", "progress", "meter",
    ];
    TAGS.iter().find(|t| **t == tag).copied().unwrap_or("#other")
}

fn empty_box(sn: &StyledNode, x: f32, y: f32, w: f32, h: f32) -> LaidOutBox {
    LaidOutBox {
        x,
        y,
        width: w,
        height: h,
        content_x: x,
        content_y: y,
        content_width: w,
        content_height: h,
        style: Arc::clone(&sn.style),
        tag: match &sn.node.kind {
            DomNodeKind::Element(e) => static_tag(&e.tag),
            DomNodeKind::Text(_) => "#text",
        },
        anchor_id: match &sn.node.kind {
            DomNodeKind::Element(e) => e.id.clone(),
            _ => None,
        },
        href: match &sn.node.kind {
            DomNodeKind::Element(e) => e.attr("href").map(|s| s.to_string()),
            _ => None,
        },
        struct_node_id: None,
        list_marker: None,
        list_marker_struct_id: None,
        content: BoxContent::Container,
        background_media: None,
        children: Vec::new(),
        table_header_id: None,
        table_footer_id: None,
        self_min_y: y,
        self_max_y: y + h,
        paint_min_y: y,
        paint_max_y: y + h,
        paint_order: Vec::new(),
    }
}

fn translate_box(b: &mut LaidOutBox, dx: f32, dy: f32) {
    b.x += dx;
    b.y += dy;
    b.content_x += dx;
    b.content_y += dy;
    for ch in &mut b.children {
        translate_box(ch, dx, dy);
    }
}

fn extract_laid_out_box(
    nid: NodeId,
    parent_x: f32,
    parent_y: f32,
    taffy: &TaffyTree<usize>,
    payloads: &mut [TaffyNodePayload<'_>],
    engine: &mut LayoutEngine<'_, '_>,
    table_id: Option<usize>,
) -> LaidOutBox {
    let layout = taffy.layout(nid).unwrap();
    let abs_x = parent_x + layout.location.x;
    let abs_y = parent_y + layout.location.y;
    let w = layout.size.width;
    let h = layout.size.height;

    let pad_l = layout.padding.left + layout.border.left;
    let pad_t = layout.padding.top + layout.border.top;
    let pad_r = layout.padding.right + layout.border.right;
    let pad_b = layout.padding.bottom + layout.border.bottom;
    let content_x = abs_x + pad_l;
    let content_y = abs_y + pad_t;
    let content_w = (w - pad_l - pad_r).max(0.0);
    let content_h = (h - pad_t - pad_b).max(0.0);

    let pid = *taffy.get_node_context(nid).unwrap();

    match &mut payloads[pid] {
        TaffyNodePayload::PreLaidOutTable {
            table_box,
            bc_range: (bc_start, bc_end),
            th_range: (th_start, th_end),
        } => {
            let mut tb = *table_box.take().unwrap();
            let dx = abs_x - tb.x;
            let dy = abs_y - tb.y;
            if dx.abs() > 0.0 || dy.abs() > 0.0 {
                translate_box(&mut tb, dx, dy);
                for th in &mut engine.table_headers[*th_start..*th_end] {
                    th.table_top += dy;
                    th.table_bottom += dy;
                    th.thead_top += dy;
                    th.tfoot_top += dy;
                }
                for bc in &mut engine.break_candidates[*bc_start..*bc_end] {
                    bc.y_top += dy;
                    bc.y_bottom += dy;
                }
            }
            tb
        }
        TaffyNodePayload::MeasuredTable { .. } => {
            unreachable!("measuring trees are never laid out")
        }
        TaffyNodePayload::InlineLeaf {
            styled,
            prepared,
            struct_id,
            list_marker,
            list_marker_struct_id,
        } => {
            let st = styled.style();
            let mut inline_layout = layout_prepared_inline(
                prepared,
                Some(content_w.max(1.0)),
                st.text_align,
                st.direction,
                st.unicode_bidi,
                st.white_space,
                engine.fonts,
            );
            prepared.release();
            if st.text_overflow_ellipsis
                && st.overflow_x != Overflow::Visible
                && matches!(st.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
            {
                apply_ellipsis_to_layout(&mut inline_layout, content_w.max(1.0), engine.fonts);
            }

            // Emit forced break / break-after: avoid / keep-together on block itself.
            if st.break_before != BreakValue::Auto
                || st.break_after != BreakValue::Auto
                || st.break_inside == BreakValue::Avoid
            {
                engine.break_candidates.push(BreakCandidate {
                    y_top: abs_y,
                    y_bottom: abs_y + h,
                    break_before: st.break_before,
                    break_after: st.break_after,
                    keep_together: st.break_inside == BreakValue::Avoid,
                    table_id,
                });
            }
            // Emit atomic break candidates for EVERY individual wrapped line so no line is ever sliced!
            for line in &inline_layout.lines {
                engine.break_candidates.push(BreakCandidate {
                    y_top: content_y + line.y,
                    y_bottom: content_y + line.y + line.height,
                    break_before: BreakValue::Auto,
                    break_after: BreakValue::Auto,
                    keep_together: true,
                    table_id,
                });
            }
            // Honor CSS `orphans` and `widows` (default 2) on multi-line paragraphs.
            let line_count = inline_layout.lines.len();
            if line_count >= 2 {
                let orphans = (st.orphans as usize).max(1);
                let widows = (st.widows as usize).max(1);
                if orphans > 1 {
                    let n = orphans.min(line_count);
                    let top = content_y + inline_layout.lines[0].y;
                    let bot = content_y
                        + inline_layout.lines[n - 1].y
                        + inline_layout.lines[n - 1].height;
                    engine.break_candidates.push(BreakCandidate {
                        y_top: top,
                        y_bottom: bot,
                        break_before: BreakValue::Auto,
                        break_after: BreakValue::Auto,
                        keep_together: true,
                        table_id,
                    });
                }
                if widows > 1 {
                    let n = widows.min(line_count);
                    let start = line_count - n;
                    let top = content_y + inline_layout.lines[start].y;
                    let bot = content_y
                        + inline_layout.lines[line_count - 1].y
                        + inline_layout.lines[line_count - 1].height;
                    engine.break_candidates.push(BreakCandidate {
                        y_top: top,
                        y_bottom: bot,
                        break_before: BreakValue::Auto,
                        break_after: BreakValue::Auto,
                        keep_together: true,
                        table_id,
                    });
                }
            }

            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.list_marker = list_marker.take();
            b.list_marker_struct_id = *list_marker_struct_id;
            b.background_media = engine.resolve_background_media(&b.style);
            b.content = BoxContent::InlineText(inline_layout);
            b
        }
        TaffyNodePayload::ImageLeaf {
            styled,
            decoded,
            struct_id,
        } => {
            let st = styled.style();
            engine.break_candidates.push(BreakCandidate {
                y_top: abs_y,
                y_bottom: abs_y + h,
                break_before: st.break_before,
                break_after: st.break_after,
                keep_together: true,
                table_id,
            });
            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.background_media = engine.resolve_background_media(&b.style);
            if let Some(d) = decoded.take() {
                b.content = BoxContent::Image(d);
            }
            b
        }
        TaffyNodePayload::SvgLeaf {
            styled,
            svg,
            struct_id,
        } => {
            let st = styled.style();
            engine.break_candidates.push(BreakCandidate {
                y_top: abs_y,
                y_bottom: abs_y + h,
                break_before: st.break_before,
                break_after: st.break_after,
                keep_together: true,
                table_id,
            });
            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.background_media = engine.resolve_background_media(&b.style);
            if let Some(s) = svg.take() {
                b.content = BoxContent::Svg(s);
            }
            b
        }
        TaffyNodePayload::HrLeaf { styled, struct_id } => {
            let st = styled.style();
            engine.break_candidates.push(BreakCandidate {
                y_top: abs_y,
                y_bottom: abs_y + h,
                break_before: st.break_before,
                break_after: st.break_after,
                keep_together: true,
                table_id,
            });
            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.content = BoxContent::Hr;
            b
        }
        TaffyNodePayload::FormControlLeaf {
            styled,
            control,
            struct_id,
            ..
        } => {
            let st = styled.style();
            engine.break_candidates.push(BreakCandidate {
                y_top: abs_y,
                y_bottom: abs_y + h,
                break_before: st.break_before,
                break_after: st.break_after,
                keep_together: true,
                table_id,
            });
            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.background_media = engine.resolve_background_media(&b.style);
            b.content = BoxContent::FormControl(control.clone());
            b
        }
        TaffyNodePayload::Container {
            styled,
            struct_id,
            list_marker,
            list_marker_struct_id,
        } => {
            let st = styled.style();
            if st.break_before != BreakValue::Auto
                || st.break_after != BreakValue::Auto
                || st.break_inside == BreakValue::Avoid
            {
                engine.break_candidates.push(BreakCandidate {
                    y_top: abs_y,
                    y_bottom: abs_y + h,
                    break_before: st.break_before,
                    break_after: st.break_after,
                    keep_together: st.break_inside == BreakValue::Avoid,
                    table_id,
                });
            }

            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.list_marker = list_marker.take();
            b.list_marker_struct_id = *list_marker_struct_id;
            b.background_media = engine.resolve_background_media(&b.style);

            let taffy_children = taffy.children(nid).unwrap_or_default();
            let mut children = Vec::with_capacity(taffy_children.len());
            for child_nid in taffy_children {
                children.push(extract_laid_out_box(
                    child_nid,
                    abs_x,
                    abs_y,
                    taffy,
                    payloads,
                    engine,
                    table_id,
                ));
            }
            b.children = children;
            b
        }
    }
}

/// Checks whether a table cell has no visible block/replaced children (either empty or inline-only).
fn cell_is_empty_or_inline_only(sn: &StyledNode) -> Option<bool> {
    // Returns Some(false) for empty cell, Some(true) for inline-only cell, None if block/replaced children exist.
    let mut saw_non_empty = false;
    for ch in &sn.children {
        if ch.style.display == Display::None {
            continue;
        }
        if !is_pure_inline_subtree(ch) {
            return None;
        }
        match &ch.node.kind {
            DomNodeKind::Text(t)
                if t.chars().all(is_css_space) && ch.style.white_space == WhiteSpace::Normal => {}
            _ => saw_non_empty = true,
        }
    }
    Some(saw_non_empty)
}

/// `cell_is_empty_or_inline_only` for cells simple enough to be laid out without Taffy.
fn fast_cell_content(cell: &StyledNode) -> Option<bool> {
    let cs = &cell.style;
    let eligible = !matches!(cs.display, Display::Flex | Display::InlineFlex | Display::Grid)
        && matches!(cs.height, Length::Auto | Length::Px(_))
        && matches!(cs.min_height, Length::Auto | Length::Px(_))
        && matches!(cs.max_height, Length::Auto | Length::Px(_))
        && matches!(cs.min_width, Length::Auto)
        && matches!(cs.max_width, Length::Auto);
    if eligible {
        cell_is_empty_or_inline_only(cell)
    } else {
        None
    }
}

/// Tokenizes the inline content of a table cell, or takes what the measuring pass prepared.
fn prepare_cell_inline(
    cell: &StyledNode,
    cell_struct_id: Option<i32>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
) -> Box<PreparedInline> {
    let is_text_only =
        cell.children.iter().all(|ch| matches!(ch.node.kind, DomNodeKind::Text(_)));
    if is_text_only && !engine.measuring {
        let key = std::ptr::from_ref(cell) as usize;
        if let Some(mut prepared) = engine.prepared_cache.remove(&key) {
            prepared.set_struct_node_id(cell_struct_id);
            return prepared;
        }
    }
    let (href, anchor) = match &cell.node.kind {
        DomNodeKind::Element(el) => (
            if el.tag == "a" { el.attr("href") } else { None },
            el.id.as_deref(),
        ),
        _ => (None, None),
    };
    let mut frags = Vec::new();
    collect_inline_fragments(
        &cell.children,
        href,
        anchor,
        cell_struct_id,
        &mut frags,
        engine,
        struct_children,
    );
    engine.prepare_inline(cell, frags, cell.style.text_indent)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableSectionKind {
    Thead,
    Tbody,
    Tfoot,
}

struct TableRowMeta<'a> {
    row: &'a StyledNode,
    section_kind: TableSectionKind,
    section_node: Option<&'a StyledNode>,
    is_section_first: bool,
    is_section_last: bool,
}

#[derive(Clone, Copy)]
struct TableColSpec {
    width: Length,
    bg: Option<skia_safe::Color>,
}

struct PlacedCell<'a> {
    cell: &'a StyledNode,
    col_idx: usize,
    colspan: usize,
    rowspan: usize,
}

fn is_header_cell(pc: &PlacedCell<'_>) -> bool {
    matches!(&pc.cell.node.kind, DomNodeKind::Element(e) if e.tag == "th")
}

/// The cells a `<th>` applies to: its `scope` attribute, or else what its position suggests.
/// `None` for a `<td>`. `heads_columns` tells that its whole row is made of column headers, and
/// `after_corner` that it follows a `<td>` in the first row, as in a table with an empty corner.
fn header_scope(
    pc: &PlacedCell<'_>,
    heads_columns: bool,
    after_corner: bool,
) -> Option<HeaderScope> {
    let DomNodeKind::Element(e) = &pc.cell.node.kind else {
        return None;
    };
    if e.tag != "th" {
        return None;
    }
    let declared = e.attr("scope").map_or("", str::trim);
    let is = |names: [&str; 2]| names.iter().any(|n| declared.eq_ignore_ascii_case(n));
    if is(["col", "colgroup"]) {
        Some(HeaderScope::Column)
    } else if is(["row", "rowgroup"]) || !(heads_columns || after_corner) {
        Some(HeaderScope::Row)
    } else {
        Some(HeaderScope::Column)
    }
}

struct LaidCell {
    cbox: LaidOutBox,
    rowspan: usize,
    bc_range: (usize, usize),
    pad_v: f32,
}

fn collect_table_cols<'a>(table_node: &'a StyledNode) -> (Option<&'a StyledNode>, Vec<TableColSpec>) {
    let mut caption: Option<&'a StyledNode> = None;
    let mut cols: Vec<TableColSpec> = Vec::new();
    let parse_span = |sn: &StyledNode| -> usize {
        if let DomNodeKind::Element(e) = &sn.node.kind {
            if let Some(v) = e.attr("span") {
                if let Ok(n) = v.trim().parse::<usize>() {
                    return n.clamp(1, 1000);
                }
            }
        }
        1
    };
    for child in &table_node.children {
        if child.style.display == Display::None {
            continue;
        }
        let tag = match &child.node.kind {
            DomNodeKind::Element(e) => e.tag.as_str(),
            _ => continue,
        };
        if caption.is_none() && (tag == "caption" || child.style.display == Display::TableCaption) {
            caption = Some(child);
        } else if tag == "colgroup" || child.style.display == Display::TableColumnGroup {
            let mut had_col_child = false;
            for sub in &child.children {
                if sub.style.display == Display::None {
                    continue;
                }
                let is_col = matches!(&sub.node.kind, DomNodeKind::Element(e) if e.tag == "col")
                    || sub.style.display == Display::TableColumn;
                if is_col {
                    had_col_child = true;
                    let sp = parse_span(sub);
                    let spec = TableColSpec {
                        width: if matches!(sub.style.width, Length::Auto) {
                            child.style.width
                        } else {
                            sub.style.width
                        },
                        bg: sub.style.background_color.or(child.style.background_color),
                    };
                    for _ in 0..sp {
                        if cols.len() >= 1000 {
                            break;
                        }
                        cols.push(spec);
                    }
                }
            }
            if !had_col_child {
                let sp = parse_span(child);
                let spec = TableColSpec {
                    width: child.style.width,
                    bg: child.style.background_color,
                };
                for _ in 0..sp {
                    if cols.len() >= 1000 {
                        break;
                    }
                    cols.push(spec);
                }
            }
        } else if tag == "col" || child.style.display == Display::TableColumn {
            let sp = parse_span(child);
            let spec = TableColSpec {
                width: child.style.width,
                bg: child.style.background_color,
            };
            for _ in 0..sp {
                if cols.len() >= 1000 {
                    break;
                }
                cols.push(spec);
            }
        }
    }
    (caption, cols)
}

/// Builds the column-occupancy grid for a table's sections (`thead`, `tbody`, `tfoot`),
/// clamping `rowspan` (including `rowspan="0"` and oversized values) safely to each section's
/// remaining row count. Supports both HTML tags and CSS `display: table-*` elements.
fn build_table_grid<'a>(
    table_node: &'a StyledNode,
) -> (Vec<TableRowMeta<'a>>, Vec<Vec<PlacedCell<'a>>>, usize) {
    let mut thead_sections: Vec<(Option<&'a StyledNode>, Vec<&'a StyledNode>)> = Vec::new();
    let mut body_sections: Vec<(Option<&'a StyledNode>, Vec<&'a StyledNode>)> = Vec::new();
    let mut tfoot_sections: Vec<(Option<&'a StyledNode>, Vec<&'a StyledNode>)> = Vec::new();
    let mut loose_trs: Vec<&'a StyledNode> = Vec::new();

    for child in &table_node.children {
        if child.style.display == Display::None {
            continue;
        }
        let tag = match &child.node.kind {
            DomNodeKind::Element(e) => e.tag.as_str(),
            _ => continue,
        };
        if tag == "thead" || child.style.display == Display::TableHeaderGroup {
            if !loose_trs.is_empty() {
                body_sections.push((None, std::mem::take(&mut loose_trs)));
            }
            let mut rows = Vec::new();
            collect_tr_children(child, &mut rows);
            if !rows.is_empty() {
                thead_sections.push((Some(child), rows));
            }
        } else if tag == "tbody" || child.style.display == Display::TableRowGroup {
            if !loose_trs.is_empty() {
                body_sections.push((None, std::mem::take(&mut loose_trs)));
            }
            let mut rows = Vec::new();
            collect_tr_children(child, &mut rows);
            if !rows.is_empty() {
                body_sections.push((Some(child), rows));
            }
        } else if tag == "tfoot" || child.style.display == Display::TableFooterGroup {
            if !loose_trs.is_empty() {
                body_sections.push((None, std::mem::take(&mut loose_trs)));
            }
            let mut rows = Vec::new();
            collect_tr_children(child, &mut rows);
            if !rows.is_empty() {
                tfoot_sections.push((Some(child), rows));
            }
        } else if tag == "tr" || child.style.display == Display::TableRow {
            loose_trs.push(child);
        }
    }
    if !loose_trs.is_empty() {
        body_sections.push((None, loose_trs));
    }

    let ordered_sections = thead_sections
        .into_iter()
        .map(|(sec, rows)| (sec, rows, TableSectionKind::Thead))
        .chain(
            body_sections
                .into_iter()
                .map(|(sec, rows)| (sec, rows, TableSectionKind::Tbody)),
        )
        .chain(
            tfoot_sections
                .into_iter()
                .map(|(sec, rows)| (sec, rows, TableSectionKind::Tfoot)),
        );

    let mut all_rows: Vec<TableRowMeta<'a>> = Vec::new();
    let mut placed_rows: Vec<Vec<PlacedCell<'a>>> = Vec::new();
    let mut num_cols: usize = 0;

    for (section_node, section_rows, section_kind) in ordered_sections {
        let section_len = section_rows.len();
        let mut occupied: Vec<usize> = Vec::new();

        for (local_r, row_node) in section_rows.into_iter().enumerate() {
            let remaining_rows = (section_len - local_r).max(1);
            let mut col_idx = 0usize;
            let mut row_cells = Vec::new();

            for cell in &row_node.children {
                if !is_table_cell(cell) {
                    continue;
                }
                while col_idx < occupied.len() && occupied[col_idx] > 0 {
                    col_idx += 1;
                }
                if col_idx >= 1000 {
                    break;
                }
                let colspan = cell_colspan(cell);
                let span_end = col_idx.saturating_add(colspan).min(1000);
                let eff_colspan = span_end.saturating_sub(col_idx).max(1);
                let rowspan = cell_rowspan(cell).min(remaining_rows).max(1);

                if occupied.len() < span_end {
                    occupied.resize(span_end, 0);
                }
                for slot in &mut occupied[col_idx..span_end] {
                    *slot = (*slot).max(rowspan);
                }
                num_cols = num_cols.max(span_end);

                row_cells.push(PlacedCell {
                    cell,
                    col_idx,
                    colspan: eff_colspan,
                    rowspan,
                });
                col_idx = span_end;
            }

            if let Some(last_occ) = occupied.iter().rposition(|&v| v > 0) {
                num_cols = num_cols.max(last_occ + 1);
            }
            for slot in &mut occupied {
                *slot = slot.saturating_sub(1);
            }

            all_rows.push(TableRowMeta {
                row: row_node,
                section_kind,
                section_node,
                is_section_first: local_r == 0,
                is_section_last: local_r + 1 == section_len,
            });
            placed_rows.push(row_cells);
        }
    }

    (all_rows, placed_rows, num_cols)
}

#[inline]
fn stronger_border(a: BorderSide, b: BorderSide) -> BorderSide {
    let a_vis = a.width > 0.0 && a.style != BorderStyle::None;
    let b_vis = b.width > 0.0 && b.style != BorderStyle::None;
    match (a_vis, b_vis) {
        (false, false) => a,
        (true, false) => a,
        (false, true) => b,
        (true, true) => {
            if b.width > a.width + 0.01 {
                b
            } else {
                a
            }
        }
    }
}

/// Resolves single shared collapsed borders for `border-collapse: collapse`,
/// propagating section/row borders and eliminating doubled inner cell seams.
#[inline(never)]
fn resolve_collapsed_cell_borders(
    all_rows: &[TableRowMeta<'_>],
    placed_rows: &[Vec<PlacedCell<'_>>],
    num_cols: usize,
) -> Vec<Vec<[BorderSide; 4]>> {
    let num_rows = all_rows.len();
    let mut borders: Vec<Vec<[BorderSide; 4]>> = Vec::with_capacity(num_rows);
    // Map each grid slot `(r, c)` -> `(owner_r, owner_ci)` for neighbor lookup.
    let mut grid: Vec<Vec<Option<(usize, usize)>>> = vec![vec![None; num_cols]; num_rows];

    for (r, row_cells) in placed_rows.iter().enumerate() {
        let rm = &all_rows[r];
        let mut rb = Vec::with_capacity(row_cells.len());
        for (ci, pc) in row_cells.iter().enumerate() {
            let cs = &pc.cell.style;
            let mut b = [cs.border_top, cs.border_right, cs.border_bottom, cs.border_left];
            // Propagate `<tr>` borders.
            b[0] = stronger_border(b[0], rm.row.style.border_top);
            b[2] = stronger_border(b[2], rm.row.style.border_bottom);
            if pc.col_idx == 0 {
                b[3] = stronger_border(b[3], rm.row.style.border_left);
            }
            if pc.col_idx + pc.colspan >= num_cols {
                b[1] = stronger_border(b[1], rm.row.style.border_right);
            }
            // Propagate `<thead>`/`<tbody>`/`<tfoot>` borders onto section boundary edges.
            if let Some(sec) = rm.section_node {
                if rm.is_section_first {
                    b[0] = stronger_border(b[0], sec.style.border_top);
                }
                if rm.is_section_last {
                    b[2] = stronger_border(b[2], sec.style.border_bottom);
                }
                if pc.col_idx == 0 {
                    b[3] = stronger_border(b[3], sec.style.border_left);
                }
                if pc.col_idx + pc.colspan >= num_cols {
                    b[1] = stronger_border(b[1], sec.style.border_right);
                }
            }
            rb.push(b);

            let r_end = (r + pc.rowspan).min(num_rows);
            let c_end = (pc.col_idx + pc.colspan).min(num_cols);
            for gr in &mut grid[r..r_end] {
                for slot in &mut gr[pc.col_idx..c_end] {
                    *slot = Some((r, ci));
                }
            }
        }
        borders.push(rb);
    }

    // Deduplicate shared interior seams: left cell owns vertical seam (`right`),
    // upper cell owns horizontal seam (`bottom`), suppressing duplicate neighbor edge!
    for r in 0..num_rows {
        for ci in 0..placed_rows[r].len() {
            let pc = &placed_rows[r][ci];
            // Check left neighbor across our left edge.
            if pc.col_idx > 0 {
                let mut left_has_border = false;
                let r_end = (r + pc.rowspan).min(num_rows);
                for gr in r..r_end {
                    if let Some((lr, lci)) = grid[gr][pc.col_idx - 1] {
                        let my_left = borders[r][ci][3];
                        let nb_right = borders[lr][lci][1];
                        if nb_right.width > 0.0 && nb_right.style != BorderStyle::None {
                            borders[lr][lci][1] = stronger_border(nb_right, my_left);
                            left_has_border = true;
                        } else if my_left.width > 0.0 && my_left.style != BorderStyle::None {
                            borders[lr][lci][1] = my_left;
                            left_has_border = true;
                        }
                    }
                }
                if left_has_border {
                    borders[r][ci][3] = BorderSide::default();
                }
            }
            // Check top neighbor across our top edge.
            if r > 0 {
                let mut top_has_border = false;
                let c_end = (pc.col_idx + pc.colspan).min(num_cols);
                for gc in pc.col_idx..c_end {
                    if let Some((tr, tci)) = grid[r - 1][gc] {
                        let my_top = borders[r][ci][0];
                        let nb_bottom = borders[tr][tci][2];
                        if nb_bottom.width > 0.0 && nb_bottom.style != BorderStyle::None {
                            borders[tr][tci][2] = stronger_border(nb_bottom, my_top);
                            top_has_border = true;
                        } else if my_top.width > 0.0 && my_top.style != BorderStyle::None {
                            borders[tr][tci][2] = my_top;
                            top_has_border = true;
                        }
                    }
                }
                if top_has_border {
                    borders[r][ci][0] = BorderSide::default();
                }
            }
        }
    }

    borders
}

/// Minimum and maximum width of a table column (CSS 2.1 section 17.5.2.2).
#[derive(Clone, Copy, Default)]
struct ColumnWidths {
    /// Narrowest width at which no cell's content sticks out.
    min: f32,
    /// Width the column asks for: its specified width, or else its content without wrapping.
    max: f32,
    /// Share of the spare width.
    weight: f32,
    has_width: bool,
}

/// Minimum and maximum width of the cells that span `colspan` columns from `col_idx`.
struct SpanMin {
    colspan: usize,
    col_idx: usize,
    min: f32,
    max: f32,
}

#[inline]
fn wraps(white_space: WhiteSpace) -> bool {
    !matches!(white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
}

#[inline]
fn has_percentage(len: Length) -> bool {
    matches!(len, Length::Percent(_)) || matches!(len, Length::Calc { pct, .. } if pct != 0.0)
}

/// Images and form controls sized relative to their container can shrink with it, so they do not
/// hold a column open (CSS Sizing 3, section 5.2.2).
fn is_compressible(style: &ComputedStyle) -> bool {
    has_percentage(style.width)
        || (matches!(style.width, Length::Auto) && has_percentage(style.max_width))
}

fn measure_intrinsic_payload(
    payload: &TaffyNodePayload<'_>,
    known_dimensions: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    fonts: &FontRegistry,
) -> Size<f32> {
    let mut size = measure_taffy_payload(payload, known_dimensions, available_space, fonts);
    if known_dimensions.width.is_some() {
        return size;
    }
    let min_content = available_space.width == AvailableSpace::MinContent;
    match payload {
        TaffyNodePayload::InlineLeaf { styled, prepared, .. } if min_content => {
            if wraps(styled.style().white_space) {
                size.width = prepared.min_content_w.ceil();
            }
        }
        TaffyNodePayload::HrLeaf { .. } => size.width = 0.0,
        TaffyNodePayload::ImageLeaf { styled, .. }
        | TaffyNodePayload::SvgLeaf { styled, .. }
        | TaffyNodePayload::FormControlLeaf { styled, .. }
            if min_content && is_compressible(styled.style()) =>
        {
            size.width = 0.0;
        }
        _ => {}
    }
    size
}

/// Returns the `(min, max)` content width of a table cell, without its padding and borders.
#[inline(never)]
fn measure_cell_content(cell: &StyledNode, engine: &mut LayoutEngine<'_, '_>) -> (f32, f32) {
    let key = std::ptr::from_ref(cell) as usize;
    let fast_content = fast_cell_content(cell);
    if fast_content == Some(false) {
        return (0.0, 0.0);
    }
    if let Some(&widths) = engine.cell_widths_cache.get(&key) {
        return widths;
    }

    // Structure ids are allocated as in the real layout, since they keep badges apart, and then
    // handed out again.
    let saved = (engine.measuring, engine.next_struct_id);
    engine.measuring = true;
    let widths = if fast_content.is_some() {
        let prepared = prepare_cell_inline(cell, None, engine, &mut Vec::new());
        let max = prepared.max_content_w;
        let min = if wraps(cell.style.white_space) {
            prepared.min_content_w
        } else {
            max
        };
        engine.prepared_cache.insert(key, prepared);
        (min, max)
    } else {
        measure_block_cell_content(cell, engine)
    };
    (engine.measuring, engine.next_struct_id) = saved;
    if engine.measuring {
        // This table is measured once more when it is laid out.
        engine.cell_widths_cache.insert(key, widths);
    }
    widths
}

/// Measures a cell with block, flex, grid, image or nested table content through Taffy.
fn measure_block_cell_content(
    cell: &StyledNode,
    engine: &mut LayoutEngine<'_, '_>,
) -> (f32, f32) {
    let mut style = (*cell.style).clone();
    if !matches!(style.display, Display::Flex | Display::InlineFlex | Display::Grid) {
        style.display = Display::Block;
    }
    style.position = Position::Static;
    style.width = Length::Auto;
    style.min_width = Length::Auto;
    style.max_width = Length::Auto;
    style.margin = crate::css::EdgeLengths::default();
    style.padding = crate::css::EdgeLengths::default();
    for side in [
        &mut style.border_top,
        &mut style.border_right,
        &mut style.border_bottom,
        &mut style.border_left,
    ] {
        side.width = 0.0;
    }

    let mut taffy: TaffyTree<usize> = TaffyTree::new();
    taffy.disable_rounding();
    let mut payloads: Vec<TaffyNodePayload<'_>> = Vec::new();
    let Some(root) = build_taffy_tree(
        cell,
        Some(Arc::new(style)),
        false,
        false,
        f32::INFINITY,
        f32::INFINITY,
        &mut Vec::new(),
        None,
        &mut taffy,
        &mut payloads,
        engine,
        &mut Vec::new(),
    ) else {
        return (0.0, 0.0);
    };

    let fonts = engine.fonts;
    let mut width_at = |available: AvailableSpace| -> f32 {
        compute_taffy_layout(&mut taffy, root, available, &payloads, fonts, true);
        let w = taffy.layout(root).map_or(0.0, |l| l.size.width);
        // The real layout rounds box edges to whole pixels and can lose up to one.
        if w > 0.0 {
            w + 1.0
        } else {
            0.0
        }
    };
    let min = width_at(AvailableSpace::MinContent);
    let max = width_at(AvailableSpace::MaxContent).max(min);

    for payload in payloads {
        if let TaffyNodePayload::InlineLeaf { prepared, .. } = payload {
            engine.prepared_cache.insert(prepared.cache_key, prepared);
        }
    }
    (min, max)
}

/// Returns the `(min, max)` width of a table cell including its padding and borders.
fn measure_cell(
    cell: &StyledNode,
    borders_w: f32,
    engine: &mut LayoutEngine<'_, '_>,
) -> (f32, f32) {
    let (min, max) = measure_cell_content(cell, engine);
    let cs = &cell.style;
    let mut frame_w = borders_w;
    let mut pad_pct = 0.0f32;
    for pad in [cs.padding.left, cs.padding.right] {
        match pad {
            Length::Auto => {}
            Length::Px(px) => frame_w += px.max(0.0),
            Length::Percent(pct) => pad_pct += pct.max(0.0),
            Length::Calc { px, pct } => {
                frame_w += px;
                pad_pct += pct;
            }
        }
    }
    let frame_w = frame_w.max(0.0);
    // Percentage padding resolves against the width of the cell itself.
    let content_share = 1.0 - (pad_pct / 100.0).clamp(0.0, 0.9);
    let mut min = (min + frame_w) / content_share;
    let mut max = (max + frame_w) / content_share;
    if let Length::Px(limit) = cs.max_width {
        let limit = limit.max(frame_w);
        min = min.min(limit);
        max = max.min(limit);
    }
    if let Length::Px(floor) = cs.min_width {
        min = min.max(floor);
        max = max.max(floor);
    }
    (min, max.max(min))
}

/// Fills in the content minimum and maximum of every column from its single-column cells, and
/// returns the minimums of the spanning cells, narrowest spans first.
#[inline(never)]
fn measure_table_columns(
    columns: &mut [ColumnWidths],
    placed_rows: &[Vec<PlacedCell<'_>>],
    collapsed_borders: Option<&[Vec<[BorderSide; 4]>]>,
    engine: &mut LayoutEngine<'_, '_>,
) -> Vec<SpanMin> {
    engine.prepared_cache.reserve(placed_rows.iter().map(Vec::len).sum());
    let mut spans: Vec<SpanMin> = Vec::new();
    for (r, row_cells) in placed_rows.iter().enumerate() {
        for (ci, pc) in row_cells.iter().enumerate() {
            let borders_w = match collapsed_borders {
                Some(borders) => borders[r][ci][1].width + borders[r][ci][3].width,
                None => pc.cell.style.border_right.width + pc.cell.style.border_left.width,
            };
            let (min, max) = measure_cell(pc.cell, borders_w, engine);
            let colspan = pc.colspan.min(columns.len().saturating_sub(pc.col_idx));
            if colspan == 1 {
                let col = &mut columns[pc.col_idx];
                col.min = col.min.max(min);
                col.max = col.max.max(max);
            } else if colspan > 1 {
                spans.push(SpanMin {
                    colspan,
                    col_idx: pc.col_idx,
                    min,
                    max,
                });
            }
        }
    }
    // Keep only the widest cell of each distinct span.
    spans.sort_by(|a, b| {
        (a.colspan, a.col_idx)
            .cmp(&(b.colspan, b.col_idx))
            .then(b.min.total_cmp(&a.min))
    });
    spans.dedup_by(|s, kept| {
        let same = (s.colspan, s.col_idx) == (kept.colspan, kept.col_idx);
        if same {
            kept.max = kept.max.max(s.max);
        }
        same
    });
    spans
}

/// Raises column minimums until every spanning cell fits: first up to the column maximums, then
/// past them, in columns without a specified width when the span has any.
fn distribute_span_minimums(columns: &mut [ColumnWidths], spans: &[SpanMin], spacing: f32) {
    for span in spans {
        let cols = &mut columns[span.col_idx..span.col_idx + span.colspan];
        let spanned: f32 = cols.iter().map(|c| c.min).sum();
        let missing = span.min - spacing * (span.colspan - 1) as f32 - spanned;
        if missing <= 0.0 {
            continue;
        }
        let headroom: f32 = cols.iter().map(|c| c.max - c.min).sum();
        if missing <= headroom {
            let ratio = missing / headroom;
            for c in cols {
                c.min += (c.max - c.min) * ratio;
            }
            continue;
        }
        let any_auto = cols.iter().any(|c| !c.has_width);
        let takes_more = |c: &ColumnWidths| !any_auto || !c.has_width;
        let weights: f32 = cols.iter().filter(|c| takes_more(c)).map(|c| c.weight).sum();
        for c in cols {
            if takes_more(c) {
                c.max += (missing - headroom) * (c.weight / weights);
            }
            c.min = c.max;
        }
    }
}

/// Shares `available` between the columns of an automatic layout table. Columns with a specified
/// width get it first, and shrink towards their minimum only when the others need the room.
fn share_table_width(columns: &[ColumnWidths], available: f32) -> Vec<f32> {
    let sum = |has_width: bool, width: fn(&ColumnWidths) -> f32| -> f32 {
        columns.iter().filter(|c| c.has_width == has_width).map(width).sum()
    };
    let auto_min = sum(false, |c| c.min);
    let auto_max = sum(false, |c| c.max);
    let auto_available = available - sum(true, |c| c.max);

    // Position of a group of columns between its minimums (0) and its maximums (1).
    let fraction = |available: f32, min: f32, max: f32| -> f32 {
        if max > min {
            ((available - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let lerp = |c: &ColumnWidths, f: f32| c.min + (c.max - c.min) * f;

    if auto_available >= auto_max {
        let spare = auto_available - auto_max;
        let weights = sum(false, |c| c.weight).max(1.0);
        columns
            .iter()
            .map(|c| if c.has_width { c.max } else { c.max + spare * (c.weight / weights) })
            .collect()
    } else if auto_available >= auto_min {
        let f = fraction(auto_available, auto_min, auto_max);
        columns.iter().map(|c| if c.has_width { c.max } else { lerp(c, f) }).collect()
    } else {
        let f = fraction(available - auto_min, sum(true, |c| c.min), sum(true, |c| c.max));
        columns.iter().map(|c| if c.has_width { lerp(c, f) } else { c.min }).collect()
    }
}

/// Applies the column minimums and maximums of automatic table layout to `col_widths`, which holds
/// the plain proportional shares. Shares that already suit every cell are left as they are, unless
/// `shrink_to` lets the table take only the width its content asks for, but no less than the
/// width it holds.
/// Returns by how much the table grows past `available`, or a negative amount when it shrinks.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn fit_columns_to_content(
    col_widths: &mut Vec<f32>,
    explicit_px: &[Option<f32>],
    intrinsic_max: &[f32],
    placed_rows: &[Vec<PlacedCell<'_>>],
    collapsed_borders: Option<&[Vec<[BorderSide; 4]>]>,
    available: f32,
    spacing: f32,
    shrink_to: Option<f32>,
    engine: &mut LayoutEngine<'_, '_>,
) -> f32 {
    const EPS: f32 = 0.01;
    let mut columns: Vec<ColumnWidths> = explicit_px
        .iter()
        .zip(intrinsic_max)
        .map(|(explicit, est)| ColumnWidths {
            weight: est.clamp(30.0, available.max(30.0)),
            has_width: explicit.is_some(),
            ..ColumnWidths::default()
        })
        .collect();
    let spans = measure_table_columns(&mut columns, placed_rows, collapsed_borders, engine);
    for (c, explicit) in columns.iter_mut().zip(explicit_px) {
        // One long paragraph asks for no more than the whole table.
        c.max = explicit.unwrap_or(c.max.min(available)).max(c.min);
    }

    if let Some(floor) = shrink_to {
        // Spanning cells ask for room across their columns, in proportion to what they ask.
        for span in &spans {
            let cols = &mut columns[span.col_idx..span.col_idx + span.colspan];
            let spanned: f32 = cols.iter().map(|c| c.max).sum();
            let missing = span.max - spacing * (span.colspan - 1) as f32 - spanned;
            if missing > 0.0 {
                let n = cols.len() as f32;
                for c in cols {
                    c.max += if spanned > 0.0 { missing * c.max / spanned } else { missing / n };
                }
            }
        }
        distribute_span_minimums(&mut columns, &spans, spacing);
        for c in &mut columns {
            c.max = c.max.max(c.min);
        }
        let wanted: f32 = columns.iter().map(|c| c.max).sum();
        let target = wanted.max(floor);
        if target < available {
            *col_widths = if target > wanted {
                share_table_width(&columns, target)
            } else {
                columns.iter().map(|c| c.max).collect()
            };
            return target - available;
        }
    }

    let columns_fit = columns
        .iter()
        .zip(col_widths.iter())
        .all(|(c, w)| w + EPS >= if c.has_width { c.min } else { c.max });
    if columns_fit {
        let mut end_x = vec![0.0f32; columns.len() + 1];
        for (i, w) in col_widths.iter().enumerate() {
            end_x[i + 1] = end_x[i] + w;
        }
        let spans_fit = spans.iter().all(|s| {
            let spanned = end_x[s.col_idx + s.colspan] - end_x[s.col_idx];
            spanned + spacing * (s.colspan - 1) as f32 + EPS >= s.min
        });
        if spans_fit {
            return 0.0;
        }
    }

    distribute_span_minimums(&mut columns, &spans, spacing);
    *col_widths = share_table_width(&columns, available);
    (columns.iter().map(|c| c.min).sum::<f32>() - available).max(0.0)
}

/// Returns the `(min, max)` outer width of a table inside a cell that is being measured.
#[inline(never)]
fn measure_nested_table(table_node: &StyledNode, engine: &mut LayoutEngine<'_, '_>) -> (f32, f32) {
    let ts = &table_node.style;
    let (_, col_specs) = collect_table_cols(table_node);
    let (all_rows, placed_rows, grid_cols) = build_table_grid(table_node);
    let num_cols = grid_cols.max(col_specs.len());
    if all_rows.is_empty() || num_cols == 0 {
        return (0.0, 0.0);
    }
    let is_collapse = ts.border_collapse == BorderCollapse::Collapse;
    let spacing = if is_collapse { 0.0 } else { ts.border_spacing };
    let collapsed_borders =
        is_collapse.then(|| resolve_collapsed_cell_borders(&all_rows, &placed_rows, num_cols));

    let mut columns = vec![ColumnWidths::default(); num_cols];
    let mut spans =
        measure_table_columns(&mut columns, &placed_rows, collapsed_borders.as_deref(), engine);
    if ts.table_layout_fixed {
        // Fixed layout ignores content and fits whatever width it gets.
        spans.clear();
        for c in &mut columns {
            c.min = 0.0;
        }
    }
    // Percentage widths depend on the table width, which is not known here.
    let mut specify = |col_idx: usize, width: Length| {
        if let Length::Px(px) = width {
            if px > 0.0 {
                let col = &mut columns[col_idx];
                col.max = if col.has_width { col.max.max(px) } else { px };
                col.has_width = true;
            }
        }
    };
    for (i, spec) in col_specs.iter().enumerate() {
        specify(i, spec.width);
    }
    for pc in placed_rows.iter().flatten().filter(|pc| pc.colspan == 1) {
        specify(pc.col_idx, pc.cell.style.width);
    }
    for c in &mut columns {
        c.max = c.max.max(c.min);
        c.weight = c.max.max(30.0);
    }
    distribute_span_minimums(&mut columns, &spans, spacing);

    let frame_w = ts.padding.left.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + ts.padding.right.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + ts.border_left.width
        + ts.border_right.width
        + spacing * (num_cols + 1) as f32;
    let min = frame_w + columns.iter().map(|c| c.min).sum::<f32>();
    let max = match ts.width {
        // `layout_table` shrinks a table with a specified width to the room it gets.
        Length::Px(px) => px.max(min),
        _ => frame_w + columns.iter().map(|c| c.max).sum::<f32>(),
    };
    (min, max)
}

/// Dedicated HTML Table layout (`<table>`, `<caption>`, `<colgroup>`, `<col>`, `<thead>`,
/// `<tbody>`, `<tfoot>`, `<tr>`, `<th>`, `<td>`, and CSS `display: table-*`).
/// Supports `colspan`, `rowspan`, `table-layout: fixed`, collapsed shared borders,
/// `vertical-align`, row-level atomic pagination, and repeatable `<thead>` + `<tfoot>`!
#[inline(never)]
fn layout_table(
    table_node: &StyledNode,
    available_width: f32,
    stretched: bool,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
    table_struct_id: Option<i32>,
) -> LaidOutBox {
    let tid = engine.next_table_id;
    engine.next_table_id += 1;

    let ts = &table_node.style;
    let mut table_w = match ts.width {
        Length::Px(v) => v.min(available_width).max(1.0),
        Length::Percent(p) => (available_width * p / 100.0).max(1.0),
        Length::Calc { px, pct } => (available_width * (pct / 100.0) + px).max(1.0),
        Length::Auto => (available_width
            - ts.margin.left.resolve_px(available_width).unwrap_or(0.0)
            - ts.margin.right.resolve_px(available_width).unwrap_or(0.0))
        .max(1.0),
    };

    let is_collapse = table_node.style.border_collapse == BorderCollapse::Collapse;
    let spacing = if is_collapse {
        0.0
    } else {
        table_node.style.border_spacing
    };

    let (caption_node, col_specs) = collect_table_cols(table_node);
    let (all_rows, placed_rows, grid_cols) = build_table_grid(table_node);
    let num_cols = grid_cols.max(col_specs.len());
    if all_rows.is_empty() || num_cols == 0 {
        return empty_box(table_node, 0.0, 0.0, table_w, 0.0);
    }

    let tbl_pad_l = table_node
        .style
        .padding
        .left
        .resolve_px(available_width)
        .unwrap_or(0.0)
        .max(0.0);
    let tbl_pad_r = table_node
        .style
        .padding
        .right
        .resolve_px(available_width)
        .unwrap_or(0.0)
        .max(0.0);
    let tbl_pad_t = table_node
        .style
        .padding
        .top
        .resolve_px(available_width)
        .unwrap_or(0.0)
        .max(0.0);
    let tbl_pad_b = table_node
        .style
        .padding
        .bottom
        .resolve_px(available_width)
        .unwrap_or(0.0)
        .max(0.0);

    let mut inner_table_w = (table_w
        - tbl_pad_l
        - tbl_pad_r
        - table_node.style.border_left.width
        - table_node.style.border_right.width
        - spacing * ((num_cols + 1) as f32))
        .max(1.0);

    // Pass 1: seed explicit column widths from `<colgroup>`/`<col>` and cells.
    let mut explicit_px: Vec<Option<f32>> = vec![None; num_cols];
    for (ci, spec) in col_specs.iter().enumerate().take(num_cols) {
        if let Some(px) = spec.width.resolve_px(inner_table_w) {
            if px > 0.0 {
                explicit_px[ci] = Some(px);
            }
        }
    }

    let fixed_layout = table_node.style.table_layout_fixed;
    let rows_to_scan = if fixed_layout {
        &placed_rows[..1.min(placed_rows.len())]
    } else {
        &placed_rows[..]
    };
    for row_cells in rows_to_scan {
        for pc in row_cells {
            if pc.colspan == 1 && pc.col_idx < num_cols {
                if fixed_layout && explicit_px[pc.col_idx].is_some() {
                    continue;
                }
                if let Some(px) = pc.cell.style.width.resolve_px(inner_table_w) {
                    if px > 0.0 {
                        explicit_px[pc.col_idx] =
                            Some(explicit_px[pc.col_idx].map_or(px, |p| p.max(px)));
                    }
                }
            }
        }
    }

    // Pass 2: estimate intrinsic text widths ONLY for `Length::Auto` columns in auto layout.
    let mut intrinsic_max: Vec<f32> = vec![24.0; num_cols];
    if !fixed_layout && explicit_px.iter().any(|w| w.is_none()) {
        let mut text_scratch = String::with_capacity(64);
        for row_cells in &placed_rows {
            for pc in row_cells {
                if pc.colspan == 1 && pc.col_idx < num_cols && explicit_px[pc.col_idx].is_none() {
                    text_scratch.clear();
                    let est = estimate_cell_max_width(pc.cell, engine.fonts, &mut text_scratch);
                    intrinsic_max[pc.col_idx] = intrinsic_max[pc.col_idx].max(est);
                }
            }
        }
    }

    // Resolve final column widths.
    let mut col_widths = vec![0.0f32; num_cols];
    let mut used_explicit = 0.0f32;
    let mut auto_count = 0usize;
    let mut auto_weight_sum = 0.0f32;
    for i in 0..num_cols {
        if let Some(w) = explicit_px[i] {
            col_widths[i] = w;
            used_explicit += w;
        } else {
            auto_count += 1;
            auto_weight_sum += intrinsic_max[i].clamp(30.0, inner_table_w.max(30.0));
        }
    }

    let remaining = (inner_table_w - used_explicit).max(0.0);
    if fixed_layout && auto_count > 0 {
        let eq_w = (remaining / (auto_count as f32)).max(1.0);
        for i in 0..num_cols {
            if explicit_px[i].is_none() {
                col_widths[i] = eq_w;
            }
        }
    } else if auto_weight_sum > 0.0 {
        for i in 0..num_cols {
            if explicit_px[i].is_none() {
                let weight = intrinsic_max[i].clamp(30.0, inner_table_w.max(30.0));
                col_widths[i] = (remaining * (weight / auto_weight_sum)).max(20.0);
            }
        }
    }
    // Scale down proportionally if total exceeds inner_table_w.
    let total_col_w: f32 = col_widths.iter().sum();
    if total_col_w > inner_table_w + 0.5 && total_col_w > 0.0 {
        let ratio = inner_table_w / total_col_w;
        for w in &mut col_widths {
            *w *= ratio;
        }
    }

    let collapsed_borders = if is_collapse {
        Some(resolve_collapsed_cell_borders(&all_rows, &placed_rows, num_cols))
    } else {
        None
    };

    if !fixed_layout {
        // A table without a width is as wide as its content asks, up to its container. Columns
        // with percentage widths need a table width to resolve against, so they keep it.
        let has_pct = |w: Length| matches!(w, Length::Percent(_) | Length::Calc { .. });
        let shrink_to = (ts.width == Length::Auto
            && !stretched
            && !col_specs.iter().any(|c| has_pct(c.width))
            && !placed_rows.iter().flatten().any(|pc| has_pct(pc.cell.style.width)))
        .then(|| {
            let min_w = ts.min_width.resolve_px(available_width).unwrap_or(0.0);
            min_w - (table_w - inner_table_w)
        });
        // No column may be narrower than what its cells cannot wrap. When even that does not fit,
        // the table grows past its container, as in browsers.
        let overflow = fit_columns_to_content(
            &mut col_widths,
            &explicit_px,
            &intrinsic_max,
            &placed_rows,
            collapsed_borders.as_deref(),
            inner_table_w,
            spacing,
            shrink_to,
            engine,
        );
        table_w += overflow;
        inner_table_w += overflow;
    }

    // Optional `<caption>` laid out above table rows.
    let caption_box: Option<LaidOutBox> = caption_node.map(|cap| {
        let mut cap_style = (*cap.style).clone();
        cap_style.display = Display::Block;
        cap_style.width = Length::Px(table_w);
        cap_style.box_sizing = crate::css::BoxSizing::BorderBox;
        layout_subtree(
            cap,
            Some(Arc::new(cap_style)),
            table_w.max(1.0),
            0.0,
            0.0,
            engine,
            struct_children,
            Some(tid),
        )
    });
    let caption_h = caption_box.as_ref().map_or(0.0, |c| c.height);

    let start_x = table_node.style.border_left.width + tbl_pad_l + spacing;
    let mut col_x: Vec<f32> = Vec::with_capacity(num_cols);
    let mut cx = start_x;
    for &w in &col_widths {
        col_x.push(cx);
        cx += w + spacing;
    }

    let num_rows = all_rows.len();
    let mut row_heights: Vec<f32> = vec![0.0; num_rows];
    let mut row_struct_ids: Vec<Option<i32>> = Vec::with_capacity(num_rows);
    let mut laid_rows: Vec<Vec<LaidCell>> = Vec::with_capacity(num_rows);
    let mut span_constraints: Vec<(usize, usize, f32)> = Vec::new();

    // Pass 3: measure and lay out all cells at provisional `y = 0.0`, recording intrinsic heights.
    for r in 0..num_rows {
        // A `role="presentation"` table has no table structure, only its content.
        let row_struct_id = if engine.want_structure && table_struct_id.is_some() {
            Some(engine.alloc_struct_id())
        } else {
            None
        };
        row_struct_ids.push(row_struct_id);
        let mut row_struct_children = Vec::new();
        let mut row_laid_cells: Vec<LaidCell> = Vec::with_capacity(placed_rows[r].len());
        let rm = &all_rows[r];
        let row_or_sec_bg = rm
            .row
            .style
            .background_color
            .or_else(|| rm.section_node.and_then(|s| s.style.background_color));

        let heads_columns = all_rows[r].section_kind == TableSectionKind::Thead
            || placed_rows[r].iter().all(is_header_cell);
        let mut after_corner = false;
        for (ci, pc) in placed_rows[r].iter().enumerate() {
            after_corner |= r == 0 && !is_header_cell(pc);
            let cell = pc.cell;
            let span_end = (pc.col_idx + pc.colspan).min(num_cols);
            let cell_x = col_x[pc.col_idx];
            let cell_w: f32 = col_widths[pc.col_idx..span_end].iter().sum::<f32>()
                + spacing * ((span_end.saturating_sub(pc.col_idx).saturating_sub(1)) as f32);

            let cell_struct_id = if engine.want_structure && table_struct_id.is_some() {
                Some(engine.alloc_struct_id())
            } else {
                None
            };
            // Inline content of a cell of an untagged table, which no layout pass tags.
            let mut cell_paragraph = None;
            let mut cell_struct_children = Vec::new();
            let bc_start = engine.break_candidates.len();

            // Resolve effective cell borders (collapsed dedup) & `<col>` background fallback.
            let col_bg = col_specs.get(pc.col_idx).and_then(|s| s.bg);
            let eff_bg = cell.style.background_color.or_else(|| {
                if row_or_sec_bg.is_none() {
                    col_bg
                } else {
                    None
                }
            });
            let c_borders = collapsed_borders
                .as_ref()
                .map(|cb| cb[r][ci])
                .unwrap_or([
                    cell.style.border_top,
                    cell.style.border_right,
                    cell.style.border_bottom,
                    cell.style.border_left,
                ]);

            let cs = &cell.style;
            let c_pad_l = cs.padding.left.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_r = cs.padding.right.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_t = cs.padding.top.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_b = cs.padding.bottom.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let pad_v = c_pad_t + c_borders[0].width + c_pad_b + c_borders[2].width;

            let mut cbox = if let Some(has_inline) = fast_cell_content(cell) {
                let w = cell_w.max(1.0);
                let pad_l = c_pad_l + c_borders[3].width;
                let pad_t = c_pad_t + c_borders[0].width;
                let pad_r = c_pad_r + c_borders[1].width;
                let pad_b = c_pad_b + c_borders[2].width;
                let content_x = cell_x + pad_l;
                let content_y = pad_t;
                let content_w = (w - pad_l - pad_r).max(0.0);

                let (inline_h, box_content) = if has_inline {
                    cell_paragraph = engine.fallback_paragraph(cell_struct_id);
                    let prepared = prepare_cell_inline(
                        cell,
                        cell_struct_id.or(cell_paragraph),
                        engine,
                        &mut cell_struct_children,
                    );
                    let mut inline_layout = layout_prepared_inline(
                        &prepared,
                        Some(content_w.max(1.0)),
                        cs.text_align,
                        cs.direction,
                        cs.unicode_bidi,
                        cs.white_space,
                        engine.fonts,
                    );
                    if cs.text_overflow_ellipsis
                        && cs.overflow_x != Overflow::Visible
                        && matches!(cs.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
                    {
                        apply_ellipsis_to_layout(&mut inline_layout, content_w.max(1.0), engine.fonts);
                    }
                    let ih = inline_layout.height;
                    (ih, BoxContent::InlineText(inline_layout))
                } else {
                    (0.0, BoxContent::Container)
                };

                let mut total_h = match cs.height {
                    Length::Px(px) => px.max(pad_t + pad_b),
                    _ => pad_t + pad_b + inline_h,
                };
                if let Length::Px(min_h) = cs.min_height {
                    total_h = total_h.max(min_h);
                }
                if let Length::Px(max_h) = cs.max_height {
                    total_h = total_h.min(max_h).max(pad_t + pad_b);
                }
                let content_h = (total_h - pad_t - pad_b).max(0.0);

                if cs.break_before != BreakValue::Auto
                    || cs.break_after != BreakValue::Auto
                    || cs.break_inside == BreakValue::Avoid
                {
                    engine.break_candidates.push(BreakCandidate {
                        y_top: 0.0,
                        y_bottom: total_h,
                        break_before: cs.break_before,
                        break_after: cs.break_after,
                        keep_together: cs.break_inside == BreakValue::Avoid,
                        table_id: Some(tid),
                    });
                }
                if let BoxContent::InlineText(ref il) = box_content {
                    for line in &il.lines {
                        engine.break_candidates.push(BreakCandidate {
                            y_top: content_y + line.y,
                            y_bottom: content_y + line.y + line.height,
                            break_before: BreakValue::Auto,
                            break_after: BreakValue::Auto,
                            keep_together: true,
                            table_id: Some(tid),
                        });
                    }
                }

                let mut b = empty_box(cell, cell_x, 0.0, w, total_h);
                if collapsed_borders.is_some() || eff_bg != cell.style.background_color {
                    let mut st = (*b.style).clone();
                    st.border_top = c_borders[0];
                    st.border_right = c_borders[1];
                    st.border_bottom = c_borders[2];
                    st.border_left = c_borders[3];
                    st.background_color = eff_bg;
                    b.style = engine.styles.share(st);
                }
                b.content_x = content_x;
                b.content_y = content_y;
                b.content_width = content_w;
                b.content_height = content_h;
                b.background_media = engine.resolve_background_media(&b.style);
                b.content = box_content;
                b
            } else {
                // Full Taffy layout path for block/flex/grid/image/nested-table cells.
                // Preserve `Display::Flex | InlineFlex | Grid` on `<td>`/`<th>`!
                let mut cell_style = (**cs).clone();
                if !matches!(
                    cell_style.display,
                    Display::Flex | Display::InlineFlex | Display::Grid
                ) {
                    cell_style.display = Display::Block;
                }
                cell_style.border_top = c_borders[0];
                cell_style.border_right = c_borders[1];
                cell_style.border_bottom = c_borders[2];
                cell_style.border_left = c_borders[3];
                cell_style.background_color = eff_bg;
                cell_style.width = Length::Px(cell_w);
                cell_style.box_sizing = crate::css::BoxSizing::BorderBox;
                cell_style.margin = crate::css::EdgeLengths {
                    top: Length::Px(0.0),
                    right: Length::Px(0.0),
                    bottom: Length::Px(0.0),
                    left: Length::Px(0.0),
                };

                let cell_style = engine.styles.share(cell_style);
                let in_tagged = engine.in_tagged;
                engine.in_tagged |= cell_struct_id.is_some();
                let cbox = layout_subtree(
                    cell,
                    Some(cell_style),
                    cell_w.max(1.0),
                    cell_x,
                    0.0,
                    engine,
                    &mut cell_struct_children,
                    Some(tid),
                );
                engine.in_tagged = in_tagged;
                cbox
            };

            let bc_end = engine.break_candidates.len();
            cbox.struct_node_id = cell_struct_id.or(cell_paragraph);

            if pc.rowspan == 1 {
                row_heights[r] = row_heights[r].max(cbox.height);
            } else {
                span_constraints.push((r, pc.rowspan, cbox.height));
            }

            if let Some(cid) = cell_struct_id {
                let cell_pdf_type = match &cell.node.kind {
                    DomNodeKind::Element(e) if e.tag == "th" => "TH",
                    _ => "TD",
                };
                row_struct_children.push(StructureEntry {
                    node_id: cid,
                    pdf_type: cell_pdf_type,
                    alt: None,
                    lang: extract_elem_lang(cell),
                    col_span: (pc.colspan > 1).then_some(pc.colspan as i32),
                    row_span: (pc.rowspan > 1).then_some(pc.rowspan as i32),
                    bbox: None,
                    scope: header_scope(pc, heads_columns, after_corner),
                    children: cell_struct_children,
                });
            } else if let Some(id) = cell_paragraph {
                row_struct_children.push(paragraph_entry(id, cell_struct_children));
            } else {
                row_struct_children.extend(cell_struct_children);
            }

            row_laid_cells.push(LaidCell {
                cbox,
                rowspan: pc.rowspan,
                bc_range: (bc_start, bc_end),
                pad_v,
            });
        }

        if let Some(rid) = row_struct_id {
            struct_children.push(StructureEntry {
                node_id: rid,
                pdf_type: "TR",
                alt: None,
                lang: None,
                col_span: None,
                row_span: None,
                bbox: None,
                scope: None,
                children: row_struct_children,
            });
        } else {
            struct_children.extend(row_struct_children);
        }
        laid_rows.push(row_laid_cells);
    }

    // Pass 4: satisfy `rowspan > 1` height constraints by extending the last spanned row
    // whenever a spanning cell's intrinsic height exceeds the sum of its spanned rows.
    if !span_constraints.is_empty() {
        span_constraints.sort_by_key(|&(_, rowspan, _)| rowspan);
        for (start_r, rowspan, needed_h) in span_constraints {
            let end_r = (start_r + rowspan).min(num_rows);
            if end_r <= start_r {
                continue;
            }
            let spanned_h: f32 = row_heights[start_r..end_r].iter().sum::<f32>()
                + spacing * ((end_r - start_r).saturating_sub(1) as f32);
            if needed_h > spanned_h {
                row_heights[end_r - 1] += needed_h - spanned_h;
            }
        }
    }

    // Pass 5: compute final row Y coordinates and position/stretch every cell across its spanned rows.
    let mut cursor_y = caption_h + table_node.style.border_top.width + tbl_pad_t + spacing;
    let thead_start_y = cursor_y;
    let mut thead_end_y = cursor_y;
    let mut tfoot_start_y: Option<f32> = None;
    let mut tfoot_end_y = cursor_y;
    let mut row_ys: Vec<f32> = Vec::with_capacity(num_rows);
    for &rh in &row_heights {
        row_ys.push(cursor_y);
        cursor_y += rh + spacing;
    }

    let mut table_children: Vec<LaidOutBox> = Vec::with_capacity(num_rows + 2);
    if let Some(cap) = caption_box {
        table_children.push(cap);
    }
    let mut thead_boxes: Vec<LaidOutBox> = Vec::new();
    let mut tfoot_boxes: Vec<LaidOutBox> = Vec::new();
    let mut thead_spanning_cells: Vec<LaidOutBox> = Vec::new();
    let mut body_spanning_cells: Vec<LaidOutBox> = Vec::new();
    let mut tfoot_spanning_cells: Vec<LaidOutBox> = Vec::new();

    for (r, (rm, row_laid)) in all_rows.into_iter().zip(laid_rows.into_iter()).enumerate() {
        let row_y = row_ys[r];
        let row_h = row_heights[r];
        let mut cell_boxes: Vec<LaidOutBox> = Vec::with_capacity(row_laid.len());

        for mut lc in row_laid {
            let end_r = (r + lc.rowspan).min(num_rows);
            let target_h = if lc.rowspan == 1 {
                row_h
            } else {
                row_heights[r..end_r].iter().sum::<f32>()
                    + spacing * ((end_r - r).saturating_sub(1) as f32)
            };

            // Position cell at `row_y`.
            translate_box(&mut lc.cbox, 0.0, row_y);

            // Apply vertical alignment and stretch box height to `target_h`.
            let extra = (target_h - lc.cbox.height).max(0.0);
            let shift_y = if extra > 0.1 {
                match lc.cbox.style.vertical_align {
                    VerticalAlign::Middle => extra * 0.5,
                    VerticalAlign::Bottom => extra,
                    _ => 0.0,
                }
            } else {
                0.0
            };
            if shift_y > 0.0 {
                lc.cbox.content_y += shift_y;
                for ch in &mut lc.cbox.children {
                    translate_box(ch, 0.0, shift_y);
                }
            }
            if extra > 0.1 {
                lc.cbox.height = target_h;
                lc.cbox.content_height = (target_h - lc.pad_v).max(0.0);
            }

            let bc_dy = row_y + shift_y;
            for bc in &mut engine.break_candidates[lc.bc_range.0..lc.bc_range.1] {
                bc.y_top += bc_dy;
                bc.y_bottom += bc_dy;
            }

            if lc.rowspan > 1 {
                engine.break_candidates.push(BreakCandidate {
                    y_top: row_y,
                    y_bottom: row_y + target_h,
                    break_before: BreakValue::Auto,
                    break_after: BreakValue::Auto,
                    keep_together: true,
                    table_id: Some(tid),
                });
                match rm.section_kind {
                    TableSectionKind::Thead => thead_spanning_cells.push(lc.cbox),
                    TableSectionKind::Tbody => body_spanning_cells.push(lc.cbox),
                    TableSectionKind::Tfoot => tfoot_spanning_cells.push(lc.cbox),
                }
            } else {
                cell_boxes.push(lc.cbox);
            }
        }

        let mut row_box = empty_box(rm.row, start_x, row_y, inner_table_w, row_h);
        // Propagate `<thead>`/`<tbody>`/`<tfoot>` background onto row if row has no own bg.
        if row_box.style.background_color.is_none() {
            if let Some(sec_bg) = rm.section_node.and_then(|s| s.style.background_color) {
                Arc::make_mut(&mut row_box.style).background_color = Some(sec_bg);
            }
        }
        // In border-collapse mode, row borders were already propagated onto cells to avoid double-drawing.
        if is_collapse {
            let rs = Arc::make_mut(&mut row_box.style);
            rs.border_top.width = 0.0;
            rs.border_right.width = 0.0;
            rs.border_bottom.width = 0.0;
            rs.border_left.width = 0.0;
        }
        row_box.struct_node_id = row_struct_ids[r];
        row_box.children = cell_boxes;

        // Every table row is an atomic break unit (never split mid-row!).
        engine.break_candidates.push(BreakCandidate {
            y_top: row_y,
            y_bottom: row_y + row_h,
            break_before: rm.row.style.break_before,
            break_after: rm.row.style.break_after,
            keep_together: true,
            table_id: Some(tid),
        });

        match rm.section_kind {
            TableSectionKind::Thead => {
                thead_end_y = row_y + row_h + spacing;
                thead_boxes.push(row_box);
            }
            TableSectionKind::Tbody => {
                table_children.push(row_box);
            }
            TableSectionKind::Tfoot => {
                if tfoot_start_y.is_none() {
                    tfoot_start_y = Some(row_y);
                }
                tfoot_end_y = row_y + row_h + spacing;
                tfoot_boxes.push(row_box);
            }
        }
    }

    // Paint spanning cells after all row boxes in their section so `<tr>` backgrounds
    // on later rows never paint over a spanning cell's background or borders.
    thead_boxes.extend(thead_spanning_cells);
    table_children.extend(body_spanning_cells);
    tfoot_boxes.extend(tfoot_spanning_cells);

    let total_h = cursor_y + tbl_pad_b + table_node.style.border_bottom.width;

    let thead_h = if !thead_boxes.is_empty() {
        let h = (thead_end_y - thead_start_y).max(0.0);
        let mut thead_container = empty_box(
            table_node,
            start_x,
            thead_start_y,
            inner_table_w,
            h,
        );
        thead_container.tag = "thead";
        {
            let ts = Arc::make_mut(&mut thead_container.style);
            ts.background_color = None;
            ts.border_top.width = 0.0;
            ts.border_right.width = 0.0;
            ts.border_bottom.width = 0.0;
            ts.border_left.width = 0.0;
        }
        thead_container.table_header_id = Some(tid);
        thead_container.children = thead_boxes;
        let insert_idx = usize::from(caption_node.is_some());
        table_children.insert(insert_idx, thead_container);
        h
    } else {
        0.0
    };

    let (tfoot_top_y, tfoot_h) = if !tfoot_boxes.is_empty() {
        let ft_top = tfoot_start_y.unwrap_or(total_h);
        let h = (tfoot_end_y - ft_top).max(0.0);
        let mut tfoot_container = empty_box(
            table_node,
            start_x,
            ft_top,
            inner_table_w,
            h,
        );
        tfoot_container.tag = "tfoot";
        {
            let ts = Arc::make_mut(&mut tfoot_container.style);
            ts.background_color = None;
            ts.border_top.width = 0.0;
            ts.border_right.width = 0.0;
            ts.border_bottom.width = 0.0;
            ts.border_left.width = 0.0;
        }
        tfoot_container.table_footer_id = Some(tid);
        tfoot_container.children = tfoot_boxes;
        table_children.push(tfoot_container);
        (ft_top, h)
    } else {
        (0.0, 0.0)
    };

    if thead_h > 0.0 || tfoot_h > 0.0 {
        engine.table_headers.push(RepeatableTableHeader {
            table_id: tid,
            table_top: 0.0,
            table_bottom: total_h,
            thead_top: thead_start_y,
            thead_height: thead_h,
            tfoot_top: tfoot_top_y,
            tfoot_height: tfoot_h,
        });
    }

    let mut tbox = empty_box(table_node, 0.0, 0.0, table_w, total_h);
    tbox.struct_node_id = table_struct_id;
    tbox.children = table_children;
    tbox
}

fn collect_tr_children<'a>(section: &'a StyledNode, out: &mut Vec<&'a StyledNode>) {
    for ch in &section.children {
        if ch.style.display == Display::None {
            continue;
        }
        if matches!(&ch.node.kind, DomNodeKind::Element(e) if e.tag == "tr")
            || ch.style.display == Display::TableRow
        {
            out.push(ch);
        }
    }
}

fn is_table_cell(sn: &StyledNode) -> bool {
    if sn.style.display == Display::None {
        return false;
    }
    matches!(&sn.node.kind, DomNodeKind::Element(e) if e.tag == "td" || e.tag == "th")
        || sn.style.display == Display::TableCell
}

fn cell_colspan(sn: &StyledNode) -> usize {
    if let DomNodeKind::Element(e) = &sn.node.kind {
        if let Some(v) = e.attr("colspan") {
            if let Ok(n) = v.trim().parse::<usize>() {
                return n.clamp(1, 1000);
            }
        }
    }
    1
}

fn cell_rowspan(sn: &StyledNode) -> usize {
    if let DomNodeKind::Element(e) = &sn.node.kind {
        if let Some(v) = e.attr("rowspan") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if n == 0 {
                    // HTML5 spec: rowspan="0" spans all remaining rows in the row group.
                    return usize::MAX;
                }
                return n.min(10_000);
            }
        }
    }
    1
}

fn estimate_cell_max_width(cell: &StyledNode, fonts: &FontRegistry, scratch: &mut String) -> f32 {
    gather_plain_text(cell, scratch);
    let text = scratch.trim_matches(is_css_space);
    let (w, _, _) = crate::inline::measure_text_width(text, &cell.style, fonts);
    w + cell.style.padding.left.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + cell.style.padding.right.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + cell.style.border_left.width
        + cell.style.border_right.width
        + max_text_indent(cell)
        + 4.0
}

/// Largest positive `text-indent` (percentages count as 0) of `sn` and the blocks inside it.
fn max_text_indent(sn: &StyledNode) -> f32 {
    let own = match sn.style.display {
        Display::Inline | Display::None => 0.0,
        _ => sn.style.text_indent.resolve_px(0.0).unwrap_or(0.0),
    };
    sn.children.iter().map(max_text_indent).fold(own.max(0.0), f32::max)
}

fn gather_plain_text(sn: &StyledNode, out: &mut String) {
    match &sn.node.kind {
        DomNodeKind::Text(t) => {
            if !out.is_empty() && !t.starts_with(' ') {
                out.push(' ');
            }
            out.push_str(t.trim_matches(is_css_space));
        }
        DomNodeKind::Element(_) => {
            for ch in &sn.children {
                gather_plain_text(ch, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{compute_styles, StyleContext};
    use crate::html::parse_html;

    fn test_ctx() -> StyleContext {
        StyleContext {
            media_type: "print".to_string(),
            media_features: Vec::new(),
            viewport_width_px: 600.0,
            viewport_height_px: 800.0,
        }
    }

    #[test]
    fn table_rowspan_occupancy_height_extension_and_extreme_clamping() {
        let html = r#"
        <table style="width: 300px; border-collapse: collapse;">
          <tbody>
            <tr>
              <td rowspan="3" style="width: 100px; height: 120px;">Span3</td>
              <td style="width: 100px; height: 25px;">R1C2</td>
              <td style="width: 100px; height: 25px;">R1C3</td>
            </tr>
            <tr>
              <td colspan="2" style="height: 25px;">R2C2-3</td>
            </tr>
            <tr>
              <td style="height: 25px;">R3C2</td>
              <td rowspan="0" style="height: 25px;">R3C3</td>
            </tr>
          </tbody>
        </table>
        <table style="width: 200px; border-collapse: collapse;">
          <tr><td rowspan="999999">Huge</td><td>Ok</td></tr>
        </table>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &[], &test_ctx());
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut cache = ImageCache::new();
        let out = compute_layout_with_cache(
            &styled.root,
            600.0,
            800.0,
            &fonts,
            &images,
            "en",
            false,
            &mut cache,
        );

        let table1 = &out.root.children[0];
        assert_eq!(table1.tag, "table");
        // 3 row boxes + 1 spanning cell (Span3) painted after rows
        assert_eq!(table1.children.len(), 4);
        let row0 = &table1.children[0];
        let row1 = &table1.children[1];
        let row2 = &table1.children[2];
        let span3 = &table1.children[3];

        // Row 0 has R1C2 at col 1 (x ~ 100) and R1C3 at col 2 (x ~ 200)
        assert_eq!(row0.children.len(), 2);
        assert!(row0.children[0].x >= span3.x + span3.width - 0.5);
        assert!(row0.children[1].x >= row0.children[0].x + row0.children[0].width - 0.5);

        // Row 1 has R2C2-3 placed at col 1 (NOT col 0!), spanning cols 1..3 (width ~ 200)
        assert_eq!(row1.children.len(), 1);
        assert!(row1.children[0].x >= span3.x + span3.width - 0.5);
        assert!((row1.children[0].width - 200.0).abs() < 2.0);

        // Span3 had intrinsic height 120 > 25 + 25 + 25 = 75, so last row (row2) extends to 70!
        assert!((row0.height - 25.0).abs() < 0.5);
        assert!((row1.height - 25.0).abs() < 0.5);
        assert!((row2.height - 70.0).abs() < 0.5);
        assert!((span3.height - 120.0).abs() < 0.5);
    }

    #[test]
    fn position_fixed_extracts_into_viewport_fixed_boxes_without_affecting_flow() {
        let html = r#"
        <div style="position: fixed; bottom: 15px; right: 20px; width: 120px; height: 30px;">Stamp</div>
        <p style="margin: 0; height: 40px;">Normal flow</p>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &[], &test_ctx());
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut cache = ImageCache::new();
        let out = compute_layout_with_cache(
            &styled.root,
            500.0,
            700.0,
            &fonts,
            &images,
            "en",
            false,
            &mut cache,
        );

        assert_eq!(out.fixed_boxes.len(), 1);
        let fb = &out.fixed_boxes[0];
        assert!((fb.width - 120.0).abs() < 0.5);
        assert!((fb.height - 30.0).abs() < 0.5);
        assert!((fb.x - (500.0 - 20.0 - 120.0)).abs() < 0.5);
        assert!((fb.y - (700.0 - 15.0 - 30.0)).abs() < 0.5);

        // Normal document flow only contains the <p> (height ~40 + body margins)
        assert!(out.total_height < 100.0);
    }

    #[test]
    fn calc_percent_and_percentage_padding_resolve_accurately_in_layout() {
        let html = r#"
        <div style="width: 400px; padding: 0; margin: 0;">
            <div class="calc-box" style="width: calc(100% - 24px); height: 20px;"></div>
            <div style="display: flex; gap: 16px; width: 400px;">
                <div class="col" style="flex: 0 0 calc(50% - 8px); height: 20px;"></div>
                <div class="col" style="flex: 0 0 calc(50% - 8px); height: 20px;"></div>
            </div>
            <div class="pad-pct" style="padding: 10%; box-sizing: border-box; width: 200px; height: 100px;"></div>
        </div>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &["body { margin: 0; }".to_string()], &test_ctx());
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut cache = ImageCache::new();
        let out = compute_layout_with_cache(
            &styled.root,
            500.0,
            700.0,
            &fonts,
            &images,
            "en",
            false,
            &mut cache,
        );
        let container = &out.root.children[0];
        let calc_box = &container.children[0];
        assert!((calc_box.width - 376.0).abs() < 0.5, "got {}", calc_box.width);

        let flex_row = &container.children[1];
        assert!((flex_row.children[0].width - 192.0).abs() < 0.5);
        assert!((flex_row.children[1].width - 192.0).abs() < 0.5);

        let pad_pct = &container.children[2];
        // 10% of parent 400px = 40px padding on each side -> content_width = 200 - 80 = 120px
        assert!((pad_pct.content_width - 120.0).abs() < 0.5, "got {}", pad_pct.content_width);
    }

    #[test]
    fn static_ignores_inset_and_absolute_resolves_to_nearest_non_static_ancestor() {
        let html = r#"
        <div id="rel" style="position: relative; width: 400px; height: 200px; margin: 0; padding: 0;">
            <div id="static-wrap" style="position: static; top: 50px; left: 50px; padding: 40px;">
                <div id="abs-badge" style="position: absolute; top: 10px; right: 15px; width: 50px; height: 20px;">B</div>
            </div>
        </div>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &["body { margin: 0; }".to_string()], &test_ctx());
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut cache = ImageCache::new();
        let out = compute_layout_with_cache(
            &styled.root,
            500.0,
            700.0,
            &fonts,
            &images,
            "en",
            false,
            &mut cache,
        );
        let rel = &out.root.children[0];
        let static_wrap = &rel.children[0];
        // `position: static` must ignore `top: 50px; left: 50px`.
        assert!((static_wrap.x - 0.0).abs() < 0.5, "static x={}", static_wrap.x);
        assert!((static_wrap.y - 0.0).abs() < 0.5, "static y={}", static_wrap.y);

        // `abs-badge` hoisted to `rel` (400x200), NOT trapped inside `static-wrap` padding!
        let abs = &rel.children[1];
        assert!((abs.x - (400.0 - 15.0 - 50.0)).abs() < 0.5, "abs x={}", abs.x);
        assert!((abs.y - 10.0).abs() < 0.5, "abs y={}", abs.y);
    }

    #[test]
    fn grid_col_span_full_and_colgroup_caption_and_collapsed_borders() {
        let html = r#"
        <div style="display: grid; grid-template-columns: repeat(3, 100px); width: 300px;">
            <div style="grid-column: 1 / -1; height: 20px;">Full</div>
            <div style="height: 20px;">A</div>
            <div style="height: 20px;">B</div>
            <div style="height: 20px;">C</div>
        </div>
        <table style="width: 300px; border-collapse: collapse; table-layout: fixed;">
            <caption>Summary Caption</caption>
            <colgroup><col style="width: 60px;"><col span="2"></colgroup>
            <thead style="background: #eeeeee;"><tr><th style="border: 1px solid #000;">H1</th><th style="border: 1px solid #000;">H2</th><th style="border: 1px solid #000;">H3</th></tr></thead>
            <tbody><tr><td style="border: 1px solid #000; display: flex; justify-content: space-between;"><span>L</span><span>R</span></td><td style="border: 1px solid #000;">B</td><td style="border: 1px solid #000;">C</td></tr></tbody>
        </table>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &["body { margin: 0; }".to_string()], &test_ctx());
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut cache = ImageCache::new();
        let out = compute_layout_with_cache(
            &styled.root,
            500.0,
            700.0,
            &fonts,
            &images,
            "en",
            false,
            &mut cache,
        );

        let grid = &out.root.children[0];
        assert!((grid.children[0].width - 300.0).abs() < 0.5, "col-span-full width={}", grid.children[0].width);

        let table = &out.root.children[1];
        assert_eq!(table.children[0].tag, "caption");
        let thead = &table.children[1];
        assert_eq!(thead.tag, "thead");
        let h_row = &thead.children[0];
        // `thead` background propagated onto its row!
        assert!(h_row.style.background_color.is_some());
        // `<col width="60px">` + `<col span="2">` in `table-layout: fixed` -> 60, 120, 120!
        assert!((h_row.children[0].width - 60.0).abs() < 1.0, "c0={}", h_row.children[0].width);
        assert!((h_row.children[1].width - 120.0).abs() < 1.0, "c1={}", h_row.children[1].width);
        assert!((h_row.children[2].width - 120.0).abs() < 1.0, "c2={}", h_row.children[2].width);
        // Collapsed inner seam deduplicated: cell 1 left border is zeroed (owned by cell 0 right)!
        assert_eq!(h_row.children[1].style.border_left.width, 0.0);
        assert_eq!(h_row.children[0].style.border_right.width, 1.0);
        // Body row cell 0 preserved `display: flex`!
        let b_row = &table.children[2];
        assert_eq!(b_row.children[0].style.display, Display::Flex);
        assert_eq!(b_row.children[0].style.border_top.width, 0.0);
    }

    // --- Automatic table layout (issue #19) ---

    /// Content width of an A4 page with 20 mm side margins, in CSS px.
    const A4_CONTENT_W: f32 = 170.0 / 25.4 * 96.0;

    fn layout_html(html: &str, width: f32) -> LayoutOutput {
        let doc = parse_html(html);
        let css = "body { margin: 0; font-family: serif; font-size: 14px; }
                   table { border-collapse: collapse; } td, th { border: 1px solid #999; }";
        let styled = compute_styles(&doc.body, &[css.to_string()], &test_ctx());
        compute_layout(&styled.root, width, &FontRegistry::new(), &HashMap::new(), "en")
    }

    fn collect_boxes<'b>(b: &'b LaidOutBox, tags: &[&str], out: &mut Vec<&'b LaidOutBox>) {
        if tags.contains(&b.tag) {
            out.push(b);
        }
        for ch in &b.children {
            collect_boxes(ch, tags, out);
        }
    }

    fn find<'b>(out: &'b LayoutOutput, tags: &[&str]) -> Vec<&'b LaidOutBox> {
        let mut found = Vec::new();
        collect_boxes(&out.root, tags, &mut found);
        found
    }

    /// Lines of text of a box and its descendants, as `(text, right edge)`.
    fn text_lines(b: &LaidOutBox) -> Vec<(String, f32)> {
        let mut lines = Vec::new();
        if let BoxContent::InlineText(il) = &b.content {
            for line in &il.lines {
                let text = line.runs.iter().map(|r| r.text.as_str()).collect();
                let right = line.runs.iter().map(|r| r.x + r.width).fold(0.0, f32::max);
                lines.push((text, b.content_x + right));
            }
        }
        for ch in &b.children {
            lines.extend(text_lines(ch));
        }
        lines
    }

    /// Asserts that no text or box sticks out of its cell, and returns the cells.
    fn assert_cells_hold_content<'b>(out: &'b LayoutOutput) -> Vec<&'b LaidOutBox> {
        fn assert_inside(b: &LaidOutBox, right: f32) {
            for ch in &b.children {
                assert!(ch.x + ch.width <= right + 0.6, "<{}> sticks out of its cell", ch.tag);
                assert_inside(ch, right);
            }
        }
        let cells = find(out, &["td", "th"]);
        for cell in &cells {
            let right = cell.x + cell.width;
            for (text, text_right) in text_lines(cell) {
                assert!(text_right <= right + 0.05, "{text:?} ends at {text_right}, cell at {right}");
            }
            assert_inside(cell, right);
        }
        cells
    }

    fn cell_text(cell: &LaidOutBox) -> Vec<String> {
        text_lines(cell).into_iter().map(|(text, _)| text).collect()
    }

    const ISSUE_ROW: &str = r#"<tr>
        <td style="white-space:nowrap">12/01/2026</td><td>Legal services rendered in the month</td>
        <td style="white-space:nowrap">1001234-56.2026.8.26.0100</td><td>Senior associate, R$ 516,65/h</td>
        <td style="white-space:nowrap">1:00</td><td style="white-space:nowrap">R$ 12.516,65</td></tr>"#;

    #[test]
    fn auto_table_gives_nowrap_columns_their_full_width() {
        for collapse in ["collapse", "separate"] {
            let html = format!(
                r#"<table style="width:100%;border-collapse:{collapse}">{ISSUE_ROW}</table>"#
            );
            let out = layout_html(&html, A4_CONTENT_W);
            let cells = assert_cells_hold_content(&out);
            assert_eq!(cell_text(cells[2]), ["1001234-56.2026.8.26.0100"]);
            assert_eq!(cell_text(cells[5]), ["R$ 12.516,65"]);
            // The two cells that may wrap make the room.
            assert!(cell_text(cells[1]).len() > 1 && cell_text(cells[3]).len() > 1);
            let last = cells[5];
            assert!(last.x + last.width <= A4_CONTENT_W + 0.05);
            assert!((find(&out, &["table"])[0].width - A4_CONTENT_W).abs() < 0.05);
        }
    }

    #[test]
    fn auto_table_that_fits_keeps_its_proportional_shares() {
        let html = r#"<table style="width:100%"><tr><td>Date</td><td>Consulting hours</td><td></td></tr>
            <tr><td colspan="3">A note below the table that is a lot longer than the table is wide,
            and therefore wraps, without having any say in how the columns share the width.</td></tr></table>"#;
        let out = layout_html(html, 400.0);
        let cells = assert_cells_hold_content(&out);
        let doc = parse_html(html);
        let css = "body { font-family: serif; font-size: 14px; } td { border: 1px solid #999; }";
        let styled = compute_styles(&doc.body, &[css.to_string()], &test_ctx());
        let (_, rows, _) = build_table_grid(&styled.root.children[0]);
        let fonts = FontRegistry::new();
        let weights: Vec<f32> = rows[0]
            .iter()
            .map(|pc| estimate_cell_max_width(pc.cell, &fonts, &mut String::new()).max(30.0))
            .collect();
        for (cell, weight) in cells.iter().zip(&weights) {
            let share = 400.0 * weight / weights.iter().sum::<f32>();
            assert!((cell.width - share).abs() < 0.01, "{} != {share}", cell.width);
        }
    }

    #[test]
    fn auto_table_does_not_cut_long_words_unless_css_lets_them_break() {
        let word = "Pneumonoultramicroscopicsilicovolcanoconiosis";
        let prose = "The quick brown fox jumps over the lazy dog. ".repeat(20);
        let html = format!(
            r#"<table style="width:100%"><tr><td>{word}</td><td>{prose}</td></tr></table>"#
        );
        let out = layout_html(&html, 500.0);
        assert_eq!(cell_text(assert_cells_hold_content(&out)[0]), [word]);
        assert!((find(&out, &["table"])[0].width - 500.0).abs() < 0.05);

        // `break-word` alone does not lower the minimum, as in browsers.
        let hash = "a1b2c3d4".repeat(30);
        for (css, fits) in [
            ("overflow-wrap:anywhere", true),
            ("word-break:break-word;overflow-wrap:break-word", true),
            ("word-break:break-all", true),
            ("overflow-wrap:break-word", false),
        ] {
            let html = format!(
                r#"<table style="width:100%"><tr><td>Hash</td><td style="{css}">{hash}</td></tr></table>"#
            );
            let out = layout_html(&html, 500.0);
            let cells = assert_cells_hold_content(&out);
            assert_eq!(cell_text(cells[0]), ["Hash"]);
            assert_eq!(find(&out, &["table"])[0].width <= 500.05, fits, "{css}");
        }
    }

    #[test]
    fn auto_table_spreads_spanning_minimums_over_the_spanned_columns() {
        let prose = "long text wraps here ".repeat(20);
        let html = format!(
            r#"<table style="width:100%"><tr><td colspan="2" style="white-space:nowrap">Invoice reference 1001234-56.2026.8.26.0100</td>
            <td>{prose}</td></tr><tr><td>a</td><td>a</td><td>{prose}</td></tr></table>"#
        );
        let out = layout_html(&html, 500.0);
        let cells = assert_cells_hold_content(&out);
        assert_eq!(cell_text(cells[0]).len(), 1);
        assert!((cells[3].width + cells[2].width - cells[0].width).abs() < 0.05);
        // Equal columns share equally, apart from the left border only the first one has.
        assert!((cells[2].width - 1.0 - cells[3].width).abs() < 0.05);
        assert!((cells[1].x + cells[1].width - 500.0).abs() < 0.05);
    }

    #[test]
    fn auto_table_overflows_when_its_minimums_do_not_fit() {
        let html = r#"<table style="width:300px;background:#eee"><caption>Caption</caption>
            <thead><tr><th>A</th><th>B</th></tr></thead><tr>
            <td style="white-space:nowrap">the first cell that cannot wrap at all</td>
            <td style="white-space:nowrap">the second cell that cannot wrap at all</td></tr></table>"#;
        let out = layout_html(html, 320.0);
        let cells = assert_cells_hold_content(&out);
        assert!(cells[3].x >= cells[2].x + cells[2].width - 0.05);
        let table = find(&out, &["table"])[0];
        let columns_w = cells[2].width + cells[3].width;
        assert!(table.width > 320.0 && (table.width - columns_w).abs() < 0.05);
        // Everything that paints across the table grows with it.
        for b in find(&out, &["caption", "thead", "tr"]) {
            assert!((b.width - columns_w).abs() < 1.0, "<{}> is {} wide", b.tag, b.width);
        }
    }

    #[test]
    fn fixed_table_ignores_content_widths() {
        let html = format!(
            r#"<table style="width:100%;table-layout:fixed"><col style="width:100px">{ISSUE_ROW}</table>"#
        );
        let out = layout_html(&html, 600.0);
        let widths: Vec<f32> = find(&out, &["td"]).iter().map(|c| c.width).collect();
        assert_eq!(widths, [100.0; 6]);
    }

    #[test]
    fn nested_fixed_table_does_not_hold_its_column_open() {
        let long = "text that may not wrap and is far too long for this table";
        let html = format!(
            r#"<table style="width:300px"><tr><td><table style="width:100%;table-layout:fixed"><tr>
            <td style="white-space:nowrap">{long}</td><td style="white-space:nowrap">{long}</td>
            </tr></table></td></tr></table>"#
        );
        let out = layout_html(&html, 600.0);
        assert!((find(&out, &["table"])[0].width - 300.0).abs() < 0.05);
        let cells = find(&out, &["td"]);
        assert!((cells[1].width - cells[2].width).abs() < 0.05);
    }

    #[test]
    fn auto_table_raises_specified_widths_to_the_column_minimum() {
        let prose = "some prose that wraps ".repeat(20);
        for cols in [
            r#"<col style="width:20px"><col style="width:70%"><col>"#,
            r#"<col style="width:1px"><col style="width:900px"><col>"#,
            r#"<col style="width:5%"><col style="width:90%"><col style="width:5%">"#,
        ] {
            let html = format!(
                r#"<table style="width:100%">{cols}<tr><td style="white-space:nowrap">12/01/2026 10:00</td>
                <td>{prose}</td><td style="white-space:nowrap">R$ 12.516,65</td></tr></table>"#
            );
            let out = layout_html(&html, 500.0);
            let cells = assert_cells_hold_content(&out);
            assert_eq!(cell_text(cells[2]), ["R$ 12.516,65"]);
            assert!(cells[2].x + cells[2].width <= 500.05, "{cols}");
        }
    }

    #[test]
    fn auto_table_minimums_cover_every_kind_of_cell_content() {
        let prose = "some prose that wraps ".repeat(30);
        let nowrap = "white-space:nowrap";
        for cell in [
            format!(r#"<td style="{nowrap}">R$ <b style="font-size:22px">12.516,65</b> net</td>"#),
            format!(r#"<td>Total <span style="{nowrap}">R$ <b>12.516,65</b> and <i>more</i></span></td>"#),
            format!(r#"<td style="{nowrap};padding:4px 10%">R$ 12.516,65 with padding</td>"#),
            format!(r#"<td style="{nowrap};padding:0 9px;border:5px solid red">R$ 12.516,65</td>"#),
            format!(r#"<td style="{nowrap}">is <span style="background:red;padding:0 14px">overdue now</span></td>"#),
            format!(r#"<td style="{nowrap}"><code style="background:#eee;padding:0 9px">Ctrl</code><code style="background:#eee;padding:0 9px">C</code></td>"#),
            format!(r#"<td style="white-space:pre">two   preserved   gaps</td>"#),
            format!(r#"<td><span style="display:inline-block;padding:2px 9px;{nowrap}">Paid in full today</span></td>"#),
            format!(r#"<td style="{nowrap}">Now <span style="display:inline-block;padding:0 9px">paid in full</span> yes</td>"#),
            format!(r#"<td><div style="padding:0 7px"><p style="{nowrap};margin:0 3px">block text on a line</p></div></td>"#),
            format!(r#"<td style="display:flex;gap:8px;{nowrap}"><span>left side</span><span>right side</span></td>"#),
            r#"<td><svg width="140" height="20"><rect width="140" height="20"/></svg></td>"#.to_string(),
            r#"<td><div style="width:130px;height:9px;background:red"></div></td>"#.to_string(),
            format!(r#"<td><table><tr><td style="{nowrap}">nested R$ 12.516,65</td><td>Unbreakable</td></tr></table></td>"#),
            format!(r#"<td><table style="width:100%"><tr><td><table><tr><td style="{nowrap}">twice nested text</td></tr></table></td></tr></table></td>"#),
        ] {
            let html = format!(
                r#"<table style="width:100%"><tr>{cell}<td>{prose}</td></tr></table>"#
            );
            let out = layout_html(&html, 330.0);
            let table = find(&out, &["table"])[0];
            assert!(table.width <= 330.05, "{cell} overflows: {}", table.width);
            let cells = assert_cells_hold_content(&out);
            let first = cell_text(cells[0]).len();
            // Text that may not wrap stays on one line; the nested table has one line per cell,
            // and boxes are laid out beside the text.
            let expected = match cells[0].children.len() {
                0 if cell.starts_with("<td>Total") => 3,
                0 => 1,
                _ => first,
            };
            assert!(first <= expected, "{cell} has {first} lines");
        }
    }

    #[test]
    fn auto_table_lets_relative_images_shrink_and_honors_cell_width_limits() {
        let svg = |css: &str| {
            format!(r#"<svg width="900" height="90" style="{css}"><rect width="900" height="90"/></svg>"#)
        };
        for (cell, fits) in [
            (format!("<td>{}</td>", svg("width:auto;max-width:100%")), true),
            (format!("<td>{}</td>", svg("width:100%")), true),
            (format!("<td>{}</td>", svg("")), false),
            (format!(r#"<td style="max-width:90px;white-space:nowrap">{}</td>"#, "text ".repeat(90)), true),
        ] {
            let html = format!(r#"<table style="width:100%"><tr>{cell}<td>Invoice</td></tr></table>"#);
            let out = layout_html(&html, 300.0);
            assert_eq!(find(&out, &["table"])[0].width <= 300.05, fits, "{cell}");
        }
    }

    #[test]
    fn auto_table_narrower_than_the_smallest_column_share_does_not_panic() {
        let out = layout_html(r#"<table style="width:12px"><tr><td>wide text</td></tr></table>"#, 300.0);
        assert_eq!(cell_text(assert_cells_hold_content(&out)[0]), ["wide", "text"]);
    }

    #[test]
    fn measuring_nested_tables_stays_linear() {
        let mut html = "innermost".to_string();
        for _ in 0..24 {
            html = format!("<table><tr><td>x</td><td>{html}</td></tr></table>");
        }
        // Exponential work per level would not finish.
        let out = layout_html(&html, 600.0);
        assert_eq!(find(&out, &["table"]).len(), 24);
    }

    #[test]
    fn shared_widths_fill_the_table_between_minimums_and_maximums() {
        let col = |min: f32, max: f32, has_width: bool| ColumnWidths {
            min,
            max,
            weight: max,
            has_width,
        };
        let columns = [col(50.0, 100.0, true), col(20.0, 220.0, false), col(30.0, 130.0, false)];
        // Maximums fit: the spare width goes to the columns without a specified width.
        assert_eq!(share_table_width(&columns, 800.0), [100.0, 440.0, 260.0]);
        // Specified widths hold while the others can shrink, in proportion to `max - min`.
        assert_eq!(share_table_width(&columns, 300.0), [100.0, 120.0, 80.0]);
        assert_eq!(share_table_width(&columns, 150.0), [100.0, 20.0, 30.0]);
        // Then the specified widths give way, down to their minimums and no further.
        assert_eq!(share_table_width(&columns, 125.0), [75.0, 20.0, 30.0]);
        assert_eq!(share_table_width(&columns, 60.0), [50.0, 20.0, 30.0]);
    }

    #[test]
    fn parses_and_applies_webp_exif_orientation() {
        // Minimal little-endian TIFF EXIF with tag 0x0112 = 6 (rotate 90 CW).
        let exif: [u8; 26] = [
            b'E', b'x', b'i', b'f', 0, 0, // Exif\0\0
            b'I', b'I', // Little-endian
            42, 0, // TIFF magic
            8, 0, 0, 0, // IFD0 offset = 8
            1, 0, // 1 entry
            0x12, 0x01, // Tag 0x0112 (Orientation)
            3, 0, // Type SHORT
            1, 0, 0, 0, // Count 1
            6, 0, // Value = 6
        ];
        assert_eq!(parse_exif_orientation(&exif), Some(6));

        // 2x1 RGBA image: pixel (0,0)=Red, (1,0)=Blue -> rotated 90 CW becomes 1x2: (0,0)=Red, (0,1)=Blue!
        let src = [255, 0, 0, 255, 0, 0, 255, 255];
        let (rot, nw, nh) = apply_exif_orientation(&src, 2, 1, 6);
        assert_eq!((nw, nh), (1, 2));
        assert_eq!(&rot[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rot[4..8], &[0, 0, 255, 255]);
    }

    /// `(line text, left, right)` of every line, in document order and page coordinates.
    fn collect_text_lines(b: &LaidOutBox, out: &mut Vec<(String, f32, f32)>) {
        if let BoxContent::InlineText(il) = &b.content {
            for line in &il.lines {
                let text = line.runs.iter().map(|r| r.text.as_str()).collect();
                let left = line.runs.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
                let right = line.runs.iter().map(|r| r.x + r.width).fold(0.0, f32::max);
                out.push((text, b.content_x + left, b.content_x + right));
            }
        }
        for ch in &b.children {
            collect_text_lines(ch, out);
        }
    }

    fn lay_out_html(html: &str) -> LaidOutBox {
        let doc = parse_html(html);
        let css = "body { margin: 0; font-size: 16px; } p { margin: 0; }".to_string();
        let styled = compute_styles(&doc.body, &[css], &test_ctx());
        compute_layout_with_cache(
            &styled.root,
            600.0,
            800.0,
            &FontRegistry::new(),
            &HashMap::new(),
            "en",
            false,
            &mut ImageCache::new(),
        )
        .root
    }

    /// Expected left edges were measured in Chrome.
    #[test]
    fn text_indent_applies_to_the_first_line_of_each_block_container() {
        let long = "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi";
        let cases: Vec<(String, Vec<f32>)> = vec![
            // Percentages use the block's own content width (here 300px).
            (format!(r#"<p style="width:300px;text-indent:10%">{long}</p>"#), vec![30.0, 0.0]),
            (
                format!(r#"<p style="width:300px;padding:0 50px;box-sizing:border-box;text-indent:10%">{long}</p>"#),
                vec![70.0, 50.0],
            ),
            // Nested blocks inherit; text after one is not a first line.
            (
                r#"<div style="text-indent:60px">first<p>nested</p>after</div>"#.into(),
                vec![60.0, 60.0, 0.0],
            ),
            (r#"<div style="text-indent:60px"><p>nested</p>after</div>"#.into(), vec![60.0, 0.0]),
            (r#"<div style="text-indent:60px"><p style="text-indent:0">none</p></div>"#.into(), vec![0.0]),
            // An inline element's own value is irrelevant.
            (r#"<p><span style="text-indent:60px">none</span></p>"#.into(), vec![0.0]),
            // Tables and form controls reset it.
            (
                r#"<div style="text-indent:60px"><table style="border-spacing:0"><tr><td style="padding:0">cell</td></tr></table></div>"#.into(),
                vec![0.0],
            ),
            (r#"<div style="text-indent:60px"><button style="padding:0;border:0">go</button></div>"#.into(), vec![60.3]),
            // Inline boxes: the first one moves and an inline-block inherits the indent.
            (
                r#"<div style="text-indent:60px"><span style="display:inline-block">boxed</span></div>"#.into(),
                vec![120.0],
            ),
            (
                r#"<div style="text-indent:10%"><span style="display:inline-block;text-indent:0">boxed</span></div>"#.into(),
                vec![60.0],
            ),
            (
                r#"<div style="text-indent:60px">ab <span style="display:inline-block;width:20px;height:9px"></span><br>cd</div>"#.into(),
                vec![60.0],
            ),
            // An inline wrapper around a box is part of its container's line, not a new block.
            (
                r#"<div style="text-indent:60px">aa <b><span style="display:inline-block;text-indent:0">bb</span></b> cc</div>"#.into(),
                vec![60.0, 0.0, 0.0],
            ),
            (r#"<div style="text-indent:60px"><b><span style="display:inline-block;text-indent:0">bb</span></b></div>"#.into(), vec![60.0]),
            (
                r#"<div style="text-indent:60px"><b style="text-indent:99px"><i><span style="display:inline-block;text-indent:0">bb</span></i></b></div>"#.into(),
                vec![60.0],
            ),
            (
                r#"<div style="text-indent:60px">aa<span><p>block</p></span></div>"#.into(),
                vec![60.0, 60.0],
            ),
        ];
        for (html, expected) in cases {
            let mut lines = Vec::new();
            collect_text_lines(&lay_out_html(&html), &mut lines);
            for (i, want) in expected.iter().enumerate() {
                assert!((lines[i].1 - want).abs() < 0.1, "{html}: {lines:?}");
            }
        }

        // An inline box in RTL moves away from the right edge.
        let root = lay_out_html(
            r#"<div dir="rtl" style="text-indent:60px"><span style="display:inline-block;text-indent:0">ab</span></div>"#,
        );
        let mut lines = Vec::new();
        collect_text_lines(&root, &mut lines);
        assert!((lines[0].2 - 540.0).abs() < 1.1, "{lines:?}");
    }

    /// Column measuring (#19) caches tokenized text for the real layout, so an indent (#17) must
    /// be counted exactly once, and percentages have no width to refer to while measuring.
    #[test]
    fn text_indent_and_nbsp_in_measured_table_columns() {
        let filler = "several words that can wrap onto more lines ".repeat(8);
        let first_cell = |cell: &str| {
            let html = format!(
                r#"<table style="width:100%;border-spacing:0"><tr>{cell}<td style="padding:0">{filler}</td></tr></table>"#
            );
            let mut lines = Vec::new();
            collect_text_lines(&lay_out_html(&html), &mut lines);
            let split = lines.iter().position(|l| l.0.contains("several")).unwrap();
            let next_x = lines[split].1;
            lines.truncate(split);
            assert!(!lines.is_empty() && next_x.is_finite() && next_x < 600.0, "{cell}: {lines:?}");
            for l in &lines {
                assert!(l.2 <= next_x + 0.05, "{cell}: {lines:?} runs into x={next_x}");
            }
            (lines, next_x)
        };

        for style in ["padding:0;white-space:nowrap", "padding:0"] {
            let (_, plain) = first_cell(&format!(r#"<td style="{style}">1001234-56.2026</td>"#));
            for inner in ["1001234-56.2026", "<p>1001234-56.2026</p>"] {
                let (lines, next_x) =
                    first_cell(&format!(r#"<td style="{style};text-indent:90px">{inner}</td>"#));
                assert!((lines[0].1 - 90.0).abs() < 0.05, "{style} {inner}: {lines:?}");
                // One indent wider, not two.
                assert!(next_x - plain < 135.0, "{style} {inner}: {plain} -> {next_x}");
            }
        }

        // `&nbsp;` keeps its width and never breaks (#18), also across an element boundary.
        for cell in [
            "<td style='padding:0;white-space:nowrap'>&nbsp;&nbsp;R$ 12.516,65&nbsp;&nbsp;</td>",
            "<td style='padding:0'>&nbsp;&nbsp;R$&nbsp;12.516,65&nbsp;&nbsp;</td>",
            "<td style='padding:0'>R$<b>&nbsp;12.516,65</b></td>",
        ] {
            assert_eq!(first_cell(cell).0.len(), 1, "{cell}");
        }

        // Percentage indent on a line that mixes text and a box.
        for indent in ["10%", "calc(5% + 8px)", "-5%"] {
            let (lines, _) = first_cell(&format!(
                r#"<td style="padding:0;text-indent:{indent}">ab <span style="display:inline-block;text-indent:0">cd</span></td>"#
            ));
            assert!(lines.iter().all(|l| l.1.is_finite() && l.2.is_finite()), "{indent}: {lines:?}");
        }
    }

    #[test]
    fn text_indent_widens_table_columns_and_flex_items() {
        for html in [
            // Both table paths: inline-only cell, and cell with block children.
            r#"<table><tr><td style="text-indent:200px">ab cd</td><td>ab cd</td></tr></table>"#,
            r#"<table><tr><td><p style="text-indent:200px">ab cd</p></td><td>ab cd</td></tr></table>"#,
            r#"<div style="display:flex"><div style="text-indent:200px">ab cd</div><div>ab cd</div></div>"#,
        ] {
            let mut lines = Vec::new();
            collect_text_lines(&lay_out_html(html), &mut lines);
            assert_eq!(lines.len(), 2, "{html}: {lines:?}");
            assert!(lines[1].1 > lines[0].2 - 1.0, "{html}: {lines:?}");
            assert!(lines[0].1 >= 200.0, "{html}: {lines:?}");
        }
        // Inline-only cell whose column is wide only because of the indent.
        let html = r#"<table style="width:100%"><tr><td style="text-indent:200px">ab</td><td>ab</td></tr></table>"#;
        let mut lines = Vec::new();
        collect_text_lines(&lay_out_html(html), &mut lines);
        assert!(lines[1].1 > 400.0, "{lines:?}");
    }

    /// Padding of an element around a descendant with another background is painted with the
    /// background of the element, as in Chrome, not with that of the descendant.
    #[test]
    fn outer_inline_padding_keeps_the_background_of_its_element() {
        fn runs(b: &LaidOutBox, out: &mut Vec<crate::inline::LaidOutRun>) {
            if let BoxContent::InlineText(il) = &b.content {
                out.extend(il.lines.iter().flat_map(|l| l.runs.iter().cloned()));
            }
            for ch in &b.children {
                runs(ch, out);
            }
        }
        let yellow = Some(skia_safe::Color::from_rgb(255, 255, 0));
        let blue = Some(skia_safe::Color::from_rgb(0, 0, 255));
        let gray = Some(skia_safe::Color::from_rgb(128, 128, 128));
        let outer = |left: f32, right: f32, bg| vec![PaddingLayer { left, right, bg }];
        let cases = [
            // The padding of an element without a background stays transparent.
            (r#"<p>a <a style="padding:0 20px"><mark style="background:#ff0">x</mark></a></p>"#, "x", yellow, outer(20.0, 20.0, None)),
            // The padding of an element with a background shows it.
            (r#"<p><span style="background:#00f;padding:0 10px">a <mark style="background:#ff0;padding:0 8px">x</mark></span></p>"#, "x", yellow, outer(0.0, 10.0, blue)),
            // So does that of an element without one, inside an element with one.
            (r#"<p><mark style="background:#00f"><a style="padding:0 12px"><code style="background:#808080">x</code></a></mark></p>"#, "x", gray, outer(12.0, 12.0, blue)),
            // The padding of the element that gives the background is painted with it.
            (r#"<p><span style="background:#00f;padding:0 10px"><b>x</b></span></p>"#, "x", blue, vec![]),
            // Every element around it keeps its own background, also one with the same color.
            (
                r#"<p><i style="background:#ff0;padding:0 9px"><b style="background:#00f;padding:0 7px"><mark style="background:#ff0;padding:0 5px">x</mark></b></i></p>"#,
                "x",
                yellow,
                vec![
                    PaddingLayer { left: 7.0, right: 7.0, bg: blue },
                    PaddingLayer { left: 9.0, right: 9.0, bg: yellow },
                ],
            ),
        ];
        for (html, text, bg, outer_pad) in cases {
            let mut found = Vec::new();
            runs(&lay_out_html(html), &mut found);
            let run = found.iter().find(|r| r.text == text).expect(html);
            assert_eq!(run.inline_bg, bg, "{html}");
            let layers = run.outer_pad.as_deref().map_or(&[][..], |o| &o.layers);
            assert_eq!(layers, outer_pad, "{html}");
        }
    }

    /// Skia writes the child elements of a structure element before the element's own text.
    #[test]
    fn structure_follows_the_order_of_the_text() {
        fn collect(b: &LaidOutBox, text: &mut HashMap<i32, String>, visual: &mut String) {
            if let BoxContent::InlineText(il) = &b.content {
                for run in il.lines.iter().flat_map(|l| &l.runs) {
                    let id = run.struct_node_id.or(b.struct_node_id).unwrap_or(0);
                    text.entry(id).or_default().push_str(run.text.trim());
                    visual.push_str(run.text.trim());
                }
            }
            for ch in &b.children {
                collect(ch, text, visual);
            }
        }
        fn read(e: &StructureEntry, text: &HashMap<i32, String>, out: &mut String) {
            for ch in &e.children {
                read(ch, text, out);
            }
            out.push_str(text.get(&e.node_id).map_or("", String::as_str));
        }
        for html in [
            "<p>one <a href='#x'>two <code>three</code> four</a> five <b>six <a href='#y'>seven</a></b> eight</p>",
            "<table><tr><td>one <a href='#x'>two</a> three</td><td>four</td></tr></table>",
            "<ul><li>one<ul><li>two <code>three</code> four</li></ul></li><li>five</li></ul>",
            "<blockquote>one<p>two</p>three</blockquote>",
            "<p>one <b>two</b> three</p>",
        ] {
            let ctx = StyleContext {
                media_type: "print".to_string(),
                media_features: Vec::new(),
                viewport_width_px: 700.0,
                viewport_height_px: 900.0,
            };
            let doc = parse_html(html);
            let styled = crate::css::compute_styles(&doc.body, &[], &ctx);
            let fonts = FontRegistry::new();
            let out = compute_layout_with_cache(
                &styled.root, 700.0, 900.0, &fonts, &HashMap::new(), "en", true, &mut ImageCache::new(),
            );
            let (mut text, mut visual, mut spoken) = (HashMap::new(), String::new(), String::new());
            collect(&out.root, &mut text, &mut visual);
            read(&out.structure_root, &text, &mut spoken);
            assert_eq!(spoken.replace(' ', ""), visual.replace(' ', ""), "{html}");
        }
    }

    // --- Width left for the children of a box, and the document root ---

    fn layout_with_css(css: &str, html: &str) -> LayoutOutput {
        let doc = parse_html(html);
        let styled = compute_styles(&doc.body, &[css.to_string()], &test_ctx());
        compute_layout(&styled.root, 800.0, &FontRegistry::new(), &HashMap::new(), "en")
    }

    fn assert_spans(b: &LaidOutBox, left: f32, right: f32, what: &str) {
        assert!(
            (b.x - left).abs() < 1.0 && (b.x + b.width - right).abs() < 1.0,
            "{what}: {} to {}, expected {left} to {right}",
            b.x,
            b.x + b.width
        );
    }

    #[test]
    fn percent_tables_fit_the_content_box_of_their_parent() {
        let table = r#"<table style="width:100%"><tr><td>a</td></tr></table>"#;
        for (wrapper, left, right) in [
            (r#"<div style="margin:0 100px">"#, 100.0, 700.0),
            (r#"<div style="max-width:500px;padding:20px">"#, 20.0, 520.0),
            (r#"<div style="width:600px;padding:50px">"#, 50.0, 650.0),
            (r#"<div style="width:600px;padding:50px;box-sizing:border-box">"#, 50.0, 550.0),
        ] {
            let out = layout_with_css("body { margin: 0 }", &format!("{wrapper}{table}</div>"));
            assert_spans(find(&out, &["table"])[0], left, right, wrapper);
        }
    }

    #[test]
    fn body_margins_and_padding_place_the_content() {
        let html = r#"<table style="width:100%"><tr><td>a</td></tr></table><p>b</p>
            <div style="position:absolute;top:0;left:0">c</div>"#;
        for (css, left, right, top) in [
            ("body { margin: 30px }", 30.0, 770.0, 30.0),
            ("body { margin: 0; padding: 40px }", 40.0, 760.0, 40.0),
            ("body { margin: 0 auto; max-width: 600px }", 100.0, 700.0, 0.0),
            ("body { margin: 10px; padding: 10px; width: 500px }", 20.0, 520.0, 20.0),
        ] {
            let out = layout_with_css(css, html);
            let table = find(&out, &["table"])[0];
            assert_spans(table, left, right, css);
            assert!((table.y - top).abs() < 1.0, "{css}: top {}", table.y);
            assert_spans(find(&out, &["p"])[0], left, right, css);
            // The page, not the body, contains absolutely positioned boxes.
            let abs = find(&out, &["div"])[0];
            assert!(abs.x.abs() < 1.0 && abs.y.abs() < 1.0, "{css}: {} {}", abs.x, abs.y);
        }
        // A bottom margin does not make the document longer.
        let out = layout_with_css("body { margin: 0 0 2000px }", "<p style='margin:0'>a</p>");
        assert!(out.total_height < 100.0, "{}", out.total_height);
    }

    #[test]
    fn list_numbers_follow_value_reversed_and_type() {
        let markers = |html: &str| -> Vec<String> {
            let out = layout_with_css("body { margin: 0 }", html);
            find(&out, &["li"]).iter().filter_map(|b| b.list_marker.clone()).collect()
        };
        let ol = r#"<ol start="7"><li>a</li><li value="20">b</li><li>c</li></ol>"#;
        assert_eq!(markers(ol), ["7.", "20.", "21."]);
        assert_eq!(markers("<ol reversed><li>a</li><li>b</li><li>c</li></ol>"), ["3.", "2.", "1."]);
        let ol = r#"<ol reversed start="10"><li>a</li><li value="5">b</li><li>c</li></ol>"#;
        assert_eq!(markers(ol), ["10.", "5.", "4."]);
        assert_eq!(markers(r#"<ol type="a"><li>a</li><li>b</li></ol>"#), ["a.", "b."]);
        assert_eq!(markers(r#"<ol type="I"><li>a</li><li type="i">b</li></ol>"#), ["I.", "ii."]);
        assert_eq!(markers(r#"<ol type="a" style="list-style-type: decimal"><li>a</li></ol>"#), ["1."]);
        assert_eq!(markers(r#"<ul type="square"><li>a</li></ul>"#), ["▪"]);
        let nested = "<ul><li>a<ul><li>b<ol><li>c<ul><li>d</li></ul></li></ol></li></ul></li></ul>";
        assert_eq!(markers(nested), ["•", "◦", "1.", "▪"]);
    }

    #[test]
    fn default_margins_and_heading_sizes_follow_the_font_size() {
        let html = "<h1>a</h1><p>b</p><p>c</p><ul><li>d<ol><li>e</li></ol></li></ul>";
        let out = layout_with_css("body { margin: 0; font-size: 10px }", html);
        let h1 = find(&out, &["h1"])[0];
        assert!((h1.style.font_size - 20.0).abs() < 0.01, "{}", h1.style.font_size);
        assert!((h1.y - 13.4).abs() < 0.5, "{}", h1.y);
        let p = find(&out, &["p"]);
        let gap = p[1].y - (p[0].y + p[0].height);
        assert!((gap - 10.0).abs() < 0.5, "{gap}");
        // A list inside a list has no margins of its own.
        let li = find(&out, &["li"]);
        let ol = find(&out, &["ol"])[0];
        assert!(ol.y < li[0].y + 15.0, "{} {}", ol.y, li[0].y);
        assert!((li[0].y + li[0].height - (ol.y + ol.height)).abs() < 0.5);
    }

    #[test]
    fn tables_without_a_width_shrink_to_their_content() {
        let width = |html: &str| -> (f32, f32) {
            let out = layout_with_css("body { margin: 0 } td { padding: 0 }", html);
            let t = find(&out, &["table"])[0];
            (t.x, t.width)
        };
        let (_, w) = width("<table><tr><td>a</td><td>b</td></tr></table>");
        assert!(w < 100.0, "{w}");
        // A cell spanning the columns asks for the width of its text.
        let long = "a long title that spans both of the columns";
        let html = format!("<table><tr><td colspan=2>{long}</td></tr><tr><td>a</td><td>b</td></tr></table>");
        let out = layout_with_css("body { margin: 0 } td { padding: 0 }", &html);
        let mut lines = Vec::new();
        collect_text_lines(&out.root, &mut lines);
        assert_eq!(lines.iter().filter(|l| l.0.contains("title")).count(), 1, "{lines:?}");
        assert!(find(&out, &["table"])[0].width < 700.0);
        // Auto margins place the narrow table.
        let (x, w) = width(r#"<table style="margin-left:auto"><tr><td>a</td></tr></table>"#);
        assert!((x + w - 800.0).abs() < 1.0, "{x} {w}");
        let (x, w) = width(r#"<table style="margin:0 auto"><tr><td>a</td></tr></table>"#);
        assert!((x - (800.0 - w) / 2.0).abs() < 1.0, "{x} {w}");
        // Long content, a percentage column and fixed margins keep the table within its container.
        let text = "word ".repeat(400);
        let (x, w) = width(&format!(r#"<table style="margin:0 50px"><tr><td>{text}</td></tr></table>"#));
        assert!((x - 50.0).abs() < 1.0 && (w - 700.0).abs() < 1.0, "{x} {w}");
        let (_, w) = width(r#"<table><tr><td style="width:50%">a</td><td>b</td></tr></table>"#);
        assert!((w - 800.0).abs() < 1.0, "{w}");
        // `min-width` holds, and a grid or a flex column stretches the table as in browsers.
        let (_, w) = width(r#"<table style="min-width:100%"><tr><td>a</td></tr></table>"#);
        assert!((w - 800.0).abs() < 1.0, "{w}");
        let html = r#"<table style="min-width:300px"><tr><td>a</td><td>b</td></tr></table>"#;
        let out = layout_with_css("body { margin: 0 } td { padding: 0 }", html);
        let cells = find(&out, &["td"]);
        let t = find(&out, &["table"])[0];
        assert!((t.width - 300.0).abs() < 1.0 && cells[1].x > 100.0, "{} {}", t.width, cells[1].x);
        for parent in ["display:grid", "display:flex;flex-direction:column"] {
            let html = format!(r#"<div style="{parent}"><table><tr><td>a</td></tr></table></div>"#);
            let out = layout_with_css("body { margin: 0 }", &html);
            assert!((find(&out, &["table"])[0].width - 800.0).abs() < 1.0, "{parent}");
        }
        let html = r#"<div style="display:flex"><table><tr><td>a</td></tr></table></div>"#;
        assert!(find(&layout_with_css("body { margin: 0 }", html), &["table"])[0].width < 100.0);
    }

    #[test]
    fn images_on_a_line_resolve_percent_heights_against_their_container() {
        let img = "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='200' height='400'></svg>";
        for (container, style, w, h) in [
            ("height:120px", "height:100%", 60.0, 120.0),
            ("height:60px", "max-height:100%", 30.0, 60.0),
            ("height:80px;padding:10px;box-sizing:border-box", "height:50%", 15.0, 30.0),
            ("width:120px;height:120px", "display:block;width:100%;height:100%", 120.0, 120.0),
            ("height:120px", "display:block;height:100%;width:auto", 60.0, 120.0),
            ("height:60px", "display:block;max-height:100%", 30.0, 60.0),
            ("width:300px;padding:0 50px", "display:block;width:100%", 300.0, 600.0),
        ] {
            let html = format!(r#"<div style="{container}"><img src="{img}" style="{style}"> text</div>"#);
            let out = layout_with_css("body { margin: 0 }", &html);
            let b = find(&out, &["img"])[0];
            assert!((b.width - w).abs() < 0.5 && (b.height - h).abs() < 0.5, "{container} {style}: {} x {}", b.width, b.height);
        }
    }

    #[test]
    fn images_keep_their_aspect_ratio_and_do_not_stretch() {
        let img = "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='200' height='100'></svg>";
        for (style, w, h) in [
            ("display:block", 200.0, 100.0),
            ("display:block;margin:0 auto", 200.0, 100.0),
            ("display:block;max-width:100%;height:auto", 200.0, 100.0),
            ("display:block;height:50px", 100.0, 50.0),
            ("max-height:50px", 100.0, 50.0),
            ("display:block;max-height:50px", 100.0, 50.0),
            ("min-height:150px", 300.0, 150.0),
            ("max-width:80px", 80.0, 40.0),
            ("width:100px", 100.0, 50.0),
            ("width:400px", 400.0, 200.0),
            ("display:block;width:400px", 400.0, 200.0),
            ("max-width:150px;max-height:50px", 100.0, 50.0),
        ] {
            let html = format!(r#"<img src="{img}" style="{style}">"#);
            let out = layout_with_css("body { margin: 0 }", &html);
            let b = find(&out, &["img"])[0];
            assert!((b.width - w).abs() < 0.5 && (b.height - h).abs() < 0.5, "{style}: {} x {}", b.width, b.height);
        }
        let html = format!(r#"<img src="{img}" style="display:block;margin:0 auto">"#);
        let b = layout_with_css("body { margin: 0 }", &html);
        assert!((find(&b, &["img"])[0].x - 300.0).abs() < 0.5);
    }

    #[test]
    fn list_markers_sit_on_the_first_line_of_their_item() {
        for (html, marker) in [
            ("<ol><li>one</li></ol>", "1."),
            ("<ol><li>one<ul><li>two</li></ul></li></ol>", "1."),
            ("<ol><li><p style='margin:9px 0'>one</p><p>two</p></li></ol>", "1."),
            ("<ol><li style='line-height:40px'><div><b>one</b></div><div>two</div></li></ol>", "1."),
        ] {
            let out = lay_out_html(html);
            let items = find_boxes(&out, &|b| b.list_marker.as_deref() == Some(marker));
            let text = find_boxes(&out, &|b| {
                matches!(&b.content, BoxContent::InlineText(il)
                    if il.lines[0].runs[0].text.starts_with("one"))
            });
            let BoxContent::InlineText(il) = &text[0].content else { unreachable!() };
            let baseline = text[0].content_y + il.lines[0].y + il.lines[0].baseline;
            assert!((list_marker_baseline(items[0]) - baseline).abs() < 0.01, "{html}");
        }
    }

    fn find_boxes<'a>(b: &'a LaidOutBox, want: &dyn Fn(&LaidOutBox) -> bool) -> Vec<&'a LaidOutBox> {
        let mut found = Vec::new();
        if want(b) {
            found.push(b);
        }
        for ch in &b.children {
            found.extend(find_boxes(ch, want));
        }
        found
    }
}
