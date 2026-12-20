use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use base64::Engine;
use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo};
use taffy::prelude::*;

use crate::css::{
    AlignItems, BackgroundImage, BorderCollapse, BreakValue, ComputedStyle, Display, EdgeSizes,
    FlexDirection, FlexWrap, GridTrack, JustifyContent, Length, ListStyleType, Overflow, Position,
    StyledNode, TextAlign, VerticalAlign,
};
use crate::fonts::FontRegistry;
use crate::html::DomNodeKind;
use crate::inline::{
    layout_prepared_inline, measure_prepared_inline, prepare_inline, InlineFragment, InlineLayout,
    PreparedInline,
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
pub enum BoxContent {
    Container,
    InlineText(InlineLayout),
    Image(DecodedImage),
    Svg(Arc<ParsedSvg>),
    Hr,
}

#[derive(Debug, Clone)]
pub struct StructureEntry {
    pub node_id: i32,
    pub pdf_type: String,
    pub alt: Option<String>,
    pub lang: Option<String>,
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
    pub tag: String,
    pub anchor_id: Option<String>,
    pub href: Option<String>,
    pub struct_node_id: Option<i32>,
    pub list_marker: Option<String>,
    pub content: BoxContent,
    pub background_media: Option<DecodedMedia>,
    pub children: Vec<LaidOutBox>,
    /// Marks a `<thead>` container box so the renderer can re-draw it on table continuation pages.
    pub table_header_id: Option<usize>,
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
        }
    }

    fn alloc_struct_id(&mut self) -> i32 {
        let id = self.next_struct_id;
        self.next_struct_id += 1;
        id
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

fn decode_image_bytes(bytes: &[u8]) -> Option<DecodedImage> {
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

    // 2. Pure-Rust WebP decoder (`RIFF....WEBP`, VP8/VP8L/alpha) -> Skia RGBA raster.
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if let Ok(mut decoder) = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)) {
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
                                let rgba: Vec<u8> = if has_alpha {
                                    raw
                                } else {
                                    let mut out = Vec::with_capacity(rgba_bytes);
                                    for px in raw.chunks_exact(3) {
                                        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                                    }
                                    out
                                };
                                let alpha_type = if has_alpha {
                                    AlphaType::Unpremul
                                } else {
                                    AlphaType::Opaque
                                };
                                let info = ImageInfo::new(
                                    (w as i32, h as i32),
                                    ColorType::RGBA8888,
                                    alpha_type,
                                    None,
                                );
                                let pixels_data = Data::new_copy(&rgba);
                                let row_bytes = (w as usize) * 4;
                                if let Some(img) = skia_safe::images::raster_from_data(
                                    &info,
                                    pixels_data,
                                    row_bytes,
                                ) {
                                    return Some(DecodedImage {
                                        image: img,
                                        natural_width: w as f32,
                                        natural_height: h as f32,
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
        None,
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
        pdf_type: "Document".to_string(),
        alt: None,
        lang: if doc_lang.is_empty() {
            None
        } else {
            Some(doc_lang.to_string())
        },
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
        let marker_y = match &b.content {
            BoxContent::InlineText(il) if !il.lines.is_empty() => {
                b.content_y + il.lines[0].y + il.lines[0].baseline
            }
            _ => b.content_y + b.style.font_size * 0.85,
        };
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
        if b.style.overflow != Overflow::Visible {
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
                tag: "#anon".to_string(),
                anchor_id: None,
                href: None,
                struct_node_id: None,
                list_marker: None,
                content: BoxContent::Container,
                background_media: None,
                children: Vec::new(),
                table_header_id: None,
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
    },
    InlineLeaf {
        styled: StyledRef<'a>,
        prepared: PreparedInline,
        struct_id: Option<i32>,
        list_marker: Option<String>,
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
    PreLaidOutTable {
        table_box: Option<LaidOutBox>,
        bc_range: (usize, usize),
        th_range: (usize, usize),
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

fn is_inline_node(sn: &StyledNode) -> bool {
    if matches!(sn.style.position, Position::Absolute | Position::Fixed) {
        return false;
    }
    match &sn.node.kind {
        DomNodeKind::Text(_) => true,
        DomNodeKind::Element(el) => {
            if el.tag == "img" || el.tag == "svg" || el.tag == "hr" || el.tag == "table" {
                return false;
            }
            if el.tag == "br" {
                return true;
            }
            matches!(sn.style.display, Display::Inline)
        }
    }
}

fn is_inline_level_flow(sn: &StyledNode) -> bool {
    if matches!(sn.style.position, Position::Absolute | Position::Fixed) {
        return false;
    }
    is_inline_node(sn) || sn.style.display == Display::InlineBlock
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
        if !is_inline_node(ch) {
            return false;
        }
        match &ch.node.kind {
            DomNodeKind::Text(t) if t.trim().is_empty() && ch.style.white_space == crate::css::WhiteSpace::Normal => {}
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
            out.push(InlineFragment {
                text: text.clone(),
                style: Arc::clone(&sn.style),
                href: inherited_href.map(|s| s.to_string()),
                anchor_id: inherited_anchor.map(|s| s.to_string()),
                is_hard_break: false,
                struct_node_id: inherited_struct_id,
                inline_bg: None,
                inline_pad: EdgeSizes {
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                },
                inline_radius: 0.0,
                bidi_group: 0,
            });
        }
        DomNodeKind::Element(el) => {
            if el.tag == "br" {
                out.push(InlineFragment {
                    text: String::new(),
                    style: Arc::clone(&sn.style),
                    href: inherited_href.map(|s| s.to_string()),
                    anchor_id: inherited_anchor.map(|s| s.to_string()),
                    is_hard_break: true,
                    struct_node_id: inherited_struct_id,
                    inline_bg: None,
                    inline_pad: EdgeSizes {
                        top: 0.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: 0.0,
                    },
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
            if engine.want_structure && (el.tag == "a" || el.tag == "code") {
                if let Some(pdf_type) = map_pdf_struct_type(&el.tag) {
                    let id = engine.alloc_struct_id();
                    struct_children.push(StructureEntry {
                        node_id: id,
                        pdf_type: pdf_type.to_string(),
                        alt: None,
                        lang: None,
                        children: Vec::new(),
                    });
                    my_struct_id = Some(id);
                }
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
            collect_inline_fragments(
                &sn.children,
                href,
                anchor,
                my_struct_id,
                out,
                engine,
                struct_children,
            );
            // Attach inline background/padding and BiDi isolate group to collected leaf fragments.
            if inline_bg.is_some()
                || inline_pad.left > 0.0
                || inline_pad.right > 0.0
                || bidi_group != 0
            {
                for frag in &mut out[start_idx..] {
                    if frag.inline_bg.is_none()
                        && (inline_bg.is_some() || inline_pad.left > 0.0 || inline_pad.right > 0.0)
                    {
                        frag.inline_bg = inline_bg;
                        frag.inline_pad = inline_pad;
                        frag.inline_radius = inline_radius;
                    }
                    if bidi_group != 0 && frag.bidi_group == 0 {
                        frag.bidi_group = bidi_group;
                    }
                }
            }
        }
    }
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
}

fn collect_inline_fragments_refs(
    nodes: &[&StyledNode],
    inherited_href: Option<&str>,
    inherited_anchor: Option<&str>,
    inherited_struct_id: Option<i32>,
    out: &mut Vec<InlineFragment>,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
) {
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
}

fn to_taffy_dimension(len: Length, basis: f32) -> Dimension {
    match len {
        Length::Auto => auto(),
        Length::Px(v) => length(v),
        Length::Percent(p) => percent(p / 100.0),
        Length::Calc { px, pct } => length((basis * (pct / 100.0) + px).max(0.0)),
    }
}

fn to_taffy_lpa(len: Length, basis: f32) -> LengthPercentageAuto {
    match len {
        Length::Auto => auto(),
        Length::Px(v) => length(v),
        Length::Percent(p) => percent(p / 100.0),
        Length::Calc { px, pct } => length(basis * (pct / 100.0) + px),
    }
}

fn to_taffy_lp(len: Length, basis: f32) -> LengthPercentage {
    match len {
        Length::Auto => length(0.0_f32),
        Length::Px(v) => length(v.max(0.0)),
        Length::Percent(p) => percent((p / 100.0).max(0.0)),
        Length::Calc { px, pct } => length((basis * (pct / 100.0) + px).max(0.0)),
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

    let overflow_val = match s.overflow {
        Overflow::Visible => taffy::Overflow::Visible,
        Overflow::Hidden => taffy::Overflow::Hidden,
        Overflow::Clip => taffy::Overflow::Clip,
    };

    let grid_template_columns: Vec<GridTemplateComponent<String>> = s
        .grid_template_columns
        .iter()
        .map(|t| GridTemplateComponent::Single(to_taffy_track(t)))
        .collect();
    let grid_template_rows: Vec<GridTemplateComponent<String>> = s
        .grid_template_rows
        .iter()
        .map(|t| GridTemplateComponent::Single(to_taffy_track(t)))
        .collect();

    let grid_column = if s.grid_column_span > 1 {
        Line {
            start: GridPlacement::Auto,
            end: span(s.grid_column_span),
        }
    } else {
        Line {
            start: GridPlacement::Auto,
            end: GridPlacement::Auto,
        }
    };

    let grid_row = if s.grid_row_span > 1 {
        Line {
            start: GridPlacement::Auto,
            end: span(s.grid_row_span),
        }
    } else {
        Line {
            start: GridPlacement::Auto,
            end: GridPlacement::Auto,
        }
    };

    Style {
        display,
        position,
        box_sizing,
        overflow: taffy::Point {
            x: overflow_val,
            y: overflow_val,
        },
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
        inset: Rect {
            top: to_taffy_lpa(s.top, avail_h),
            right: to_taffy_lpa(s.right, avail_w),
            bottom: to_taffy_lpa(s.bottom, avail_h),
            left: to_taffy_lpa(s.left, avail_w),
        },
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

#[allow(clippy::too_many_arguments)]
fn build_taffy_tree<'a>(
    sn: &'a StyledNode,
    style_override: Option<Arc<ComputedStyle>>,
    is_root: bool,
    is_fixed_root: bool,
    available_width: f32,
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

    if eff_style.display == Display::None {
        return None;
    }

    // Out-of-flow `position: fixed` elements are laid out against the page viewport
    // and repeated on every paginated page (excluded from normal flow & pagination).
    if !is_root && !is_fixed_root && eff_style.position == Position::Fixed {
        layout_fixed_box(sn, style_override, engine, struct_out);
        return None;
    }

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
    let my_struct_id = if engine.want_structure && !is_root {
        map_pdf_struct_type(tag).map(|_| engine.alloc_struct_id())
    } else {
        None
    };

    // 1. HTML Table: delegate to dedicated table layout engine!
    if tag == "table" || eff_style.display == Display::Table {
        let bc_start = engine.break_candidates.len();
        let th_start = engine.table_headers.len();
        let table_box = layout_table(
            sn,
            available_width,
            engine,
            &mut my_struct_children,
            my_struct_id,
        );
        let bc_end = engine.break_candidates.len();
        let th_end = engine.table_headers.len();
        let tw = table_box.width;
        let th = table_box.height;
        let mut tstyle =
            computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
        tstyle.size = Size {
            width: length(tw),
            height: length(th),
        };
        tstyle.padding = Rect::zero();
        tstyle.border = Rect::zero();

        let pid = payloads.len();
        payloads.push(TaffyNodePayload::PreLaidOutTable {
            table_box: Some(table_box),
            bc_range: (bc_start, bc_end),
            th_range: (th_start, th_end),
        });
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Table".to_string(),
                alt: None,
                lang: None,
                children: my_struct_children,
            });
        }
        return taffy.new_leaf_with_context(tstyle, pid).ok();
    }

    let make_styled_ref = |override_opt: Option<Arc<ComputedStyle>>| -> StyledRef<'a> {
        match override_opt {
            Some(st) => StyledRef::Override(sn, st),
            None => StyledRef::Node(sn),
        }
    };

    // 2. Image element (`<img>`) — supports raster images AND vector SVG (`data:image/svg+xml` / `.svg`).
    if tag == "img" {
        let src = match &sn.node.kind {
            DomNodeKind::Element(el) => el.attr("src").unwrap_or(""),
            _ => "",
        };
        let alt = if my_struct_id.is_some() {
            match &sn.node.kind {
                DomNodeKind::Element(el) => el.attr("alt").map(|s| s.to_string()),
                _ => None,
            }
        } else {
            None
        };
        let media = if !src.is_empty() {
            engine.decode_media(src)
        } else {
            None
        };
        let tstyle =
            computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
        let pid = payloads.len();
        match media {
            Some(DecodedMedia::Svg(svg)) => {
                payloads.push(TaffyNodePayload::SvgLeaf {
                    styled: make_styled_ref(style_override),
                    svg: Some(svg),
                    struct_id: my_struct_id,
                });
            }
            Some(DecodedMedia::Raster(decoded)) => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: make_styled_ref(style_override),
                    decoded: Some(decoded),
                    struct_id: my_struct_id,
                });
            }
            None => {
                payloads.push(TaffyNodePayload::ImageLeaf {
                    styled: make_styled_ref(style_override),
                    decoded: None,
                    struct_id: my_struct_id,
                });
            }
        }
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Figure".to_string(),
                alt,
                lang: None,
                children: Vec::new(),
            });
        }
        return taffy.new_leaf_with_context(tstyle, pid).ok();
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
                    .map(|s| s.to_string()),
                _ => None,
            }
        } else {
            None
        };
        let parsed_svg = svg_xml.and_then(|xml| engine.decode_svg_xml(xml));
        let tstyle =
            computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::SvgLeaf {
            styled: make_styled_ref(style_override),
            svg: parsed_svg,
            struct_id: my_struct_id,
        });
        if let Some(sid) = my_struct_id {
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: "Figure".to_string(),
                alt,
                lang: None,
                children: Vec::new(),
            });
        }
        return taffy.new_leaf_with_context(tstyle, pid).ok();
    }

    // 3. Horizontal rule (`<hr>`)
    if tag == "hr" {
        let mut tstyle =
            computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
        if matches!(eff_style.height, Length::Auto) {
            tstyle.size.height = length(1.0_f32);
        }
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::HrLeaf {
            styled: make_styled_ref(style_override),
            struct_id: my_struct_id,
        });
        return taffy.new_leaf_with_context(tstyle, pid).ok();
    }

    // 4. Bare text node wrapped directly as an inline leaf.
    if matches!(&sn.node.kind, DomNodeKind::Text(_)) {
        let mut frags = Vec::new();
        collect_inline_fragment(
            sn,
            None,
            None,
            my_struct_id,
            &mut frags,
            engine,
            &mut my_struct_children,
        );
        if frags.is_empty() {
            return None;
        }
        let prepared = prepare_inline(frags, engine.fonts);
        let tstyle =
            computed_to_taffy_style(eff_style, false, available_width, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: make_styled_ref(style_override),
            prepared,
            struct_id: my_struct_id,
            list_marker: None,
        });
        return taffy.new_leaf_with_context(tstyle, pid).ok();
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
        collect_inline_fragments(
            &sn.children,
            my_href,
            my_anchor,
            my_struct_id,
            &mut frags,
            engine,
            &mut my_struct_children,
        );
        let prepared = prepare_inline(frags, engine.fonts);
        let tstyle =
            computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: make_styled_ref(style_override),
            prepared,
            struct_id: my_struct_id,
            list_marker,
        });
        if let Some(sid) = my_struct_id {
            if let Some(pdf_type) = map_pdf_struct_type(tag) {
                let alt = if is_pdf_heading_type(pdf_type) {
                    extract_heading_title(sn)
                } else {
                    None
                };
                struct_out.push(StructureEntry {
                    node_id: sid,
                    pdf_type: pdf_type.to_string(),
                    alt,
                    lang: None,
                    children: my_struct_children,
                });
            }
        }
        return taffy.new_leaf_with_context(tstyle, pid).ok();
    }

    // 6. General container (block / flex / grid): group consecutive inline runs into anonymous blocks.
    let mut child_ids: Vec<NodeId> = Vec::new();
    let mut ol_counter: usize = match &sn.node.kind {
        DomNodeKind::Element(el) if el.tag == "ol" => {
            el.attr("start").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1)
        }
        _ => 1,
    };

    let child_avail_w = resolve_inner_width(eff_style, available_width);
    let mut pending_inline: Vec<&'a StyledNode> = Vec::new();

    let make_anon_inline_leaf = |nodes: &[&'a StyledNode],
                                 taffy: &mut TaffyTree<usize>,
                                 payloads: &mut Vec<TaffyNodePayload<'a>>,
                                 engine: &mut LayoutEngine<'_, '_>,
                                 struct_children: &mut Vec<StructureEntry>,
                                 parent_style: &ComputedStyle,
                                 shrink_in_flex: bool|
     -> Option<NodeId> {
        let has_meaningful = nodes.iter().any(|n| match &n.node.kind {
            DomNodeKind::Text(t) => {
                !t.trim().is_empty()
                    || matches!(
                        n.style.white_space,
                        crate::css::WhiteSpace::Pre | crate::css::WhiteSpace::PreWrap
                    )
            }
            DomNodeKind::Element(_) => true,
        });
        if !has_meaningful {
            return None;
        }
        let mut frags = Vec::new();
        collect_inline_fragments_refs(
            nodes,
            None,
            None,
            my_struct_id,
            &mut frags,
            engine,
            struct_children,
        );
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
        anon_style.flex_shrink = if shrink_in_flex { 1.0 } else { 0.0 };

        let prepared = prepare_inline(frags, engine.fonts);
        let tstyle = computed_to_taffy_style(&anon_style, false, child_avail_w, engine.page_content_h);
        let pid = payloads.len();
        payloads.push(TaffyNodePayload::InlineLeaf {
            styled: StyledRef::Anon(Arc::new(anon_style)),
            prepared,
            struct_id: my_struct_id,
            list_marker: None,
        });
        taffy.new_leaf_with_context(tstyle, pid).ok()
    };

    let flush_inline = |pending: &mut Vec<&'a StyledNode>,
                        taffy: &mut TaffyTree<usize>,
                        payloads: &mut Vec<TaffyNodePayload<'a>>,
                        engine: &mut LayoutEngine<'_, '_>,
                        struct_children: &mut Vec<StructureEntry>,
                        child_ids: &mut Vec<NodeId>,
                        parent_style: &ComputedStyle| {
        if pending.is_empty() {
            return;
        }
        let has_inline_block = pending.iter().any(|n| n.style.display == Display::InlineBlock);
        if !has_inline_block {
            if let Some(nid) = make_anon_inline_leaf(
                pending,
                taffy,
                payloads,
                engine,
                struct_children,
                parent_style,
                false,
            ) {
                child_ids.push(nid);
            }
            pending.clear();
            return;
        }

        // Group consecutive inline + inline-block siblings (e.g. `::before`/`::after` badges)
        // inside an anonymous wrapping flex-row so inline-blocks shrink-to-fit and sit side-by-side!
        let mut row_children: Vec<NodeId> = Vec::new();
        let mut sub_inline: Vec<&'a StyledNode> = Vec::new();
        for &node in pending.iter() {
            if node.style.display == Display::InlineBlock {
                if !sub_inline.is_empty() {
                    if let Some(nid) = make_anon_inline_leaf(
                        &sub_inline,
                        taffy,
                        payloads,
                        engine,
                        struct_children,
                        parent_style,
                        true,
                    ) {
                        row_children.push(nid);
                    }
                    sub_inline.clear();
                }
                if let Some(nid) = build_taffy_tree(
                    node,
                    None,
                    false,
                    false,
                    child_avail_w,
                    None,
                    taffy,
                    payloads,
                    engine,
                    struct_children,
                ) {
                    if taffy.get_node_context(nid).is_some() {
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
                true,
            ) {
                row_children.push(nid);
            }
        }
        pending.clear();

        if row_children.is_empty() {
            return;
        }

        let mut row_style = parent_style.clone();
        row_style.display = Display::Flex;
        row_style.position = Position::Static;
        row_style.flex_direction = FlexDirection::Row;
        row_style.flex_wrap = FlexWrap::Wrap;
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
            styled: StyledRef::Anon(Arc::new(row_style)),
            struct_id: my_struct_id,
            list_marker: None,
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
        );
        // Skip pure whitespace text nodes directly inside flex/grid containers.
        if let DomNodeKind::Text(t) = &ch.node.kind {
            if t.trim().is_empty() {
                continue;
            }
        }

        let item_idx = if ch.style.display == Display::ListItem {
            let cur = ol_counter;
            ol_counter += 1;
            Some(cur)
        } else {
            None
        };

        if let Some(nid) = build_taffy_tree(
            ch,
            None,
            false,
            false,
            child_avail_w,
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
    );

    let tstyle =
        computed_to_taffy_style(eff_style, is_root, available_width, engine.page_content_h);
    let pid = payloads.len();
    payloads.push(TaffyNodePayload::Container {
        styled: make_styled_ref(style_override),
        struct_id: my_struct_id,
        list_marker,
    });

    if let Some(sid) = my_struct_id {
        if let Some(pdf_type) = map_pdf_struct_type(tag) {
            let alt = if is_pdf_heading_type(pdf_type) {
                extract_heading_title(sn)
            } else {
                None
            };
            struct_out.push(StructureEntry {
                node_id: sid,
                pdf_type: pdf_type.to_string(),
                alt,
                lang: None,
                children: my_struct_children,
            });
        }
    } else {
        struct_out.extend(my_struct_children);
    }

    let nid = taffy.new_with_children(tstyle, &child_ids).ok()?;
    let _ = taffy.set_node_context(nid, Some(pid));
    Some(nid)
}

fn resolve_inner_width(s: &ComputedStyle, parent_w: f32) -> f32 {
    let outer = match s.width {
        Length::Px(v) => v,
        Length::Percent(p) => parent_w * (p / 100.0),
        Length::Calc { px, pct } => (parent_w * (pct / 100.0) + px).max(0.0),
        Length::Auto => parent_w,
    };
    let pl = s.padding.left.resolve_px(parent_w).unwrap_or(0.0).max(0.0);
    let pr = s.padding.right.resolve_px(parent_w).unwrap_or(0.0).max(0.0);
    (outer - pl - pr - s.border_left.width - s.border_right.width).max(1.0)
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
            let (w, h) = measure_prepared_inline(prepared, max_w, allow_wrap, fonts);
            Size {
                width: known_dimensions.width.unwrap_or(w),
                height: known_dimensions.height.unwrap_or(h),
            }
        }
        TaffyNodePayload::ImageLeaf { decoded, .. } => {
            let (nat_w, nat_h) = decoded
                .as_ref()
                .map(|d| (d.natural_width, d.natural_height))
                .unwrap_or((0.0, 0.0));
            measure_replaced_size(nat_w, nat_h, known_dimensions, available_space)
        }
        TaffyNodePayload::SvgLeaf { svg, .. } => {
            let (nat_w, nat_h) = svg
                .as_ref()
                .map(|s| s.intrinsic_size())
                .unwrap_or((0.0, 0.0));
            measure_replaced_size(nat_w, nat_h, known_dimensions, available_space)
        }
        TaffyNodePayload::HrLeaf { .. } => Size {
            width: known_dimensions.width.unwrap_or(match available_space.width {
                AvailableSpace::Definite(w) => w,
                _ => 100.0,
            }),
            height: known_dimensions.height.unwrap_or(1.0),
        },
        TaffyNodePayload::PreLaidOutTable { table_box, .. } => {
            let tb = table_box.as_ref().unwrap();
            Size {
                width: known_dimensions.width.unwrap_or(tb.width),
                height: known_dimensions.height.unwrap_or(tb.height),
            }
        }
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
    let bc_saved = engine.break_candidates.len();
    let th_saved = engine.table_headers.len();
    let vp_w = engine.page_content_w;
    let vp_h = engine.page_content_h;

    let mut taffy: TaffyTree<usize> = TaffyTree::new();
    let mut payloads: Vec<TaffyNodePayload<'_>> = Vec::new();

    if let Some(fixed_nid) = build_taffy_tree(
        sn,
        style_override,
        false,
        true,
        vp_w,
        None,
        &mut taffy,
        &mut payloads,
        engine,
        struct_out,
    ) {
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
    let mut taffy: TaffyTree<usize> = TaffyTree::new();
    let mut payloads: Vec<TaffyNodePayload<'_>> = Vec::new();

    let Some(root_nid) = build_taffy_tree(
        root,
        root_style_override,
        true,
        false,
        available_width,
        None,
        &mut taffy,
        &mut payloads,
        engine,
        struct_out,
    ) else {
        return empty_box(root, origin_x, origin_y, available_width, 0.0);
    };

    let fonts = engine.fonts;
    let _ = taffy.compute_layout_with_measure(
        root_nid,
        Size {
            width: AvailableSpace::Definite(available_width),
            height: AvailableSpace::MaxContent,
        },
        |known_dimensions, available_space, _node_id, node_context, _style| {
            let Some(&mut pid) = node_context else {
                return Size::ZERO;
            };
            measure_taffy_payload(&payloads[pid], known_dimensions, available_space, fonts)
        },
    );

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
) -> Size<f32> {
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
            let max_w = match available_space.width {
                AvailableSpace::Definite(w) if nat_w > w && nat_w > 0.0 => w,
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
            DomNodeKind::Element(e) => e.tag.clone(),
            DomNodeKind::Text(_) => "#text".to_string(),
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
        content: BoxContent::Container,
        background_media: None,
        children: Vec::new(),
        table_header_id: None,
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
            let mut tb = table_box.take().unwrap();
            let dx = abs_x - tb.x;
            let dy = abs_y - tb.y;
            if dx.abs() > 0.0 || dy.abs() > 0.0 {
                translate_box(&mut tb, dx, dy);
                for th in &mut engine.table_headers[*th_start..*th_end] {
                    th.table_top += dy;
                    th.table_bottom += dy;
                    th.thead_top += dy;
                }
                for bc in &mut engine.break_candidates[*bc_start..*bc_end] {
                    bc.y_top += dy;
                    bc.y_bottom += dy;
                }
            }
            tb
        }
        TaffyNodePayload::InlineLeaf {
            styled,
            prepared,
            struct_id,
            list_marker,
        } => {
            let st = styled.style();
            let inline_layout = layout_prepared_inline(
                prepared,
                Some(content_w.max(1.0)),
                st.text_align,
                st.direction,
                st.unicode_bidi,
                st.white_space,
                engine.fonts,
            );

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

            let mut b = styled.to_empty_box(abs_x, abs_y, w, h);
            b.content_x = content_x;
            b.content_y = content_y;
            b.content_width = content_w;
            b.content_height = content_h;
            b.struct_node_id = *struct_id;
            b.list_marker = list_marker.take();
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
        TaffyNodePayload::Container {
            styled,
            struct_id,
            list_marker,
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
        if !is_inline_node(ch) {
            return None;
        }
        match &ch.node.kind {
            DomNodeKind::Text(t)
                if t.trim().is_empty() && ch.style.white_space == crate::css::WhiteSpace::Normal => {}
            _ => saw_non_empty = true,
        }
    }
    Some(saw_non_empty)
}

struct PlacedCell<'a> {
    cell: &'a StyledNode,
    col_idx: usize,
    colspan: usize,
    rowspan: usize,
}

struct LaidCell {
    cbox: LaidOutBox,
    rowspan: usize,
    bc_range: (usize, usize),
    pad_v: f32,
}

/// Builds the column-occupancy grid for a table's sections (`thead`, `tbody`, `tfoot`),
/// clamping `rowspan` (including `rowspan="0"` and oversized values) safely to each section's
/// remaining row count.
fn build_table_grid<'a>(
    table_node: &'a StyledNode,
) -> (Vec<(&'a StyledNode, bool)>, Vec<Vec<PlacedCell<'a>>>, usize) {
    let mut thead_sections: Vec<Vec<&'a StyledNode>> = Vec::new();
    let mut body_sections: Vec<Vec<&'a StyledNode>> = Vec::new();
    let mut tfoot_sections: Vec<Vec<&'a StyledNode>> = Vec::new();
    let mut loose_trs: Vec<&'a StyledNode> = Vec::new();

    for child in &table_node.children {
        if child.style.display == Display::None {
            continue;
        }
        let tag = match &child.node.kind {
            DomNodeKind::Element(e) => e.tag.as_str(),
            _ => continue,
        };
        match tag {
            "thead" => {
                if !loose_trs.is_empty() {
                    body_sections.push(std::mem::take(&mut loose_trs));
                }
                let mut rows = Vec::new();
                collect_tr_children(child, &mut rows);
                if !rows.is_empty() {
                    thead_sections.push(rows);
                }
            }
            "tbody" => {
                if !loose_trs.is_empty() {
                    body_sections.push(std::mem::take(&mut loose_trs));
                }
                let mut rows = Vec::new();
                collect_tr_children(child, &mut rows);
                if !rows.is_empty() {
                    body_sections.push(rows);
                }
            }
            "tfoot" => {
                if !loose_trs.is_empty() {
                    body_sections.push(std::mem::take(&mut loose_trs));
                }
                let mut rows = Vec::new();
                collect_tr_children(child, &mut rows);
                if !rows.is_empty() {
                    tfoot_sections.push(rows);
                }
            }
            "tr" => loose_trs.push(child),
            _ => {}
        }
    }
    if !loose_trs.is_empty() {
        body_sections.push(loose_trs);
    }

    let ordered_sections = thead_sections
        .into_iter()
        .map(|rows| (rows, true))
        .chain(body_sections.into_iter().map(|rows| (rows, false)))
        .chain(tfoot_sections.into_iter().map(|rows| (rows, false)));

    let mut all_rows: Vec<(&'a StyledNode, bool)> = Vec::new();
    let mut placed_rows: Vec<Vec<PlacedCell<'a>>> = Vec::new();
    let mut num_cols: usize = 0;

    for (section_rows, is_thead) in ordered_sections {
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

            all_rows.push((row_node, is_thead));
            placed_rows.push(row_cells);
        }
    }

    (all_rows, placed_rows, num_cols)
}

/// Dedicated HTML Table layout (`<table>`, `<thead>`, `<tbody>`, `<tfoot>`, `<tr>`, `<th>`, `<td>`).
/// Supports `colspan`, `rowspan`, explicit & proportional column widths, `border-collapse`,
/// `vertical-align`, row-level atomic pagination, and repeatable `<thead>` across page breaks!
#[inline(never)]
fn layout_table(
    table_node: &StyledNode,
    available_width: f32,
    engine: &mut LayoutEngine<'_, '_>,
    struct_children: &mut Vec<StructureEntry>,
    table_struct_id: Option<i32>,
) -> LaidOutBox {
    let tid = engine.next_table_id;
    engine.next_table_id += 1;

    let table_w = match table_node.style.width {
        Length::Px(v) => v.min(available_width).max(1.0),
        Length::Percent(p) => (available_width * p / 100.0).max(1.0),
        Length::Calc { px, pct } => (available_width * (pct / 100.0) + px).max(1.0),
        Length::Auto => available_width,
    };

    let spacing = if table_node.style.border_collapse == BorderCollapse::Collapse {
        0.0
    } else {
        table_node.style.border_spacing
    };

    let (all_rows, placed_rows, num_cols) = build_table_grid(table_node);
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

    let inner_table_w = (table_w
        - tbl_pad_l
        - tbl_pad_r
        - table_node.style.border_left.width
        - table_node.style.border_right.width
        - spacing * ((num_cols + 1) as f32))
        .max(1.0);

    // Pass 1: pre-scan explicit px/percent column widths across all rows.
    let mut explicit_px: Vec<Option<f32>> = vec![None; num_cols];
    for row_cells in &placed_rows {
        for pc in row_cells {
            if pc.colspan == 1 && pc.col_idx < num_cols {
                match pc.cell.style.width {
                    Length::Px(px) => {
                        explicit_px[pc.col_idx] =
                            Some(explicit_px[pc.col_idx].map_or(px, |p| p.max(px)));
                    }
                    Length::Percent(pct) => {
                        let px = inner_table_w * (pct / 100.0);
                        explicit_px[pc.col_idx] =
                            Some(explicit_px[pc.col_idx].map_or(px, |p| p.max(px)));
                    }
                    Length::Calc { px, pct } => {
                        let resolved = (inner_table_w * (pct / 100.0) + px).max(0.0);
                        explicit_px[pc.col_idx] =
                            Some(explicit_px[pc.col_idx].map_or(resolved, |p| p.max(resolved)));
                    }
                    Length::Auto => {}
                }
            }
        }
    }

    // Pass 2: estimate intrinsic text widths ONLY for `Length::Auto` columns.
    let mut intrinsic_max: Vec<f32> = vec![24.0; num_cols];
    if explicit_px.iter().any(|w| w.is_none()) {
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
    let mut auto_weight_sum = 0.0f32;
    for i in 0..num_cols {
        if let Some(w) = explicit_px[i] {
            col_widths[i] = w;
            used_explicit += w;
        } else {
            auto_weight_sum += intrinsic_max[i].clamp(30.0, inner_table_w);
        }
    }

    let remaining = (inner_table_w - used_explicit).max(0.0);
    if auto_weight_sum > 0.0 {
        for i in 0..num_cols {
            if explicit_px[i].is_none() {
                let weight = intrinsic_max[i].clamp(30.0, inner_table_w);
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
        let row_struct_id = if engine.want_structure {
            Some(engine.alloc_struct_id())
        } else {
            None
        };
        row_struct_ids.push(row_struct_id);
        let mut row_struct_children = Vec::new();
        let mut row_laid_cells: Vec<LaidCell> = Vec::with_capacity(placed_rows[r].len());

        for pc in &placed_rows[r] {
            let cell = pc.cell;
            let span_end = (pc.col_idx + pc.colspan).min(num_cols);
            let cell_x = col_x[pc.col_idx];
            let cell_w: f32 = col_widths[pc.col_idx..span_end].iter().sum::<f32>()
                + spacing * ((span_end.saturating_sub(pc.col_idx).saturating_sub(1)) as f32);

            let cell_struct_id = if engine.want_structure {
                Some(engine.alloc_struct_id())
            } else {
                None
            };
            let mut cell_struct_children = Vec::new();
            let bc_start = engine.break_candidates.len();

            // Direct inline-only / empty cell fast path (avoids spinning up a TaffyTree per cell).
            let cs = &cell.style;
            let c_pad_l = cs.padding.left.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_r = cs.padding.right.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_t = cs.padding.top.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let c_pad_b = cs.padding.bottom.resolve_px(cell_w).unwrap_or(0.0).max(0.0);
            let pad_v = c_pad_t + cs.border_top.width + c_pad_b + cs.border_bottom.width;
            let fast_eligible = !matches!(
                cs.display,
                Display::Flex | Display::InlineFlex | Display::Grid
            ) && matches!(cs.height, Length::Auto | Length::Px(_))
                && matches!(cs.min_height, Length::Auto | Length::Px(_))
                && matches!(cs.max_height, Length::Auto | Length::Px(_))
                && matches!(cs.min_width, Length::Auto)
                && matches!(cs.max_width, Length::Auto);

            let mut cbox = if let Some(has_inline) =
                fast_eligible.then(|| cell_is_empty_or_inline_only(cell)).flatten()
            {
                let w = cell_w.max(1.0);
                let pad_l = c_pad_l + cs.border_left.width;
                let pad_t = c_pad_t + cs.border_top.width;
                let pad_r = c_pad_r + cs.border_right.width;
                let pad_b = c_pad_b + cs.border_bottom.width;
                let content_x = cell_x + pad_l;
                let content_y = pad_t;
                let content_w = (w - pad_l - pad_r).max(0.0);

                let (inline_h, box_content) = if has_inline {
                    let mut frags = Vec::new();
                    let my_href = match &cell.node.kind {
                        DomNodeKind::Element(el) if el.tag == "a" => el.attr("href"),
                        _ => None,
                    };
                    let my_anchor = match &cell.node.kind {
                        DomNodeKind::Element(el) => el.id.as_deref(),
                        _ => None,
                    };
                    collect_inline_fragments(
                        &cell.children,
                        my_href,
                        my_anchor,
                        cell_struct_id,
                        &mut frags,
                        engine,
                        &mut cell_struct_children,
                    );
                    let prepared = prepare_inline(frags, engine.fonts);
                    let inline_layout = layout_prepared_inline(
                        &prepared,
                        Some(content_w.max(1.0)),
                        cs.text_align,
                        cs.direction,
                        cs.unicode_bidi,
                        cs.white_space,
                        engine.fonts,
                    );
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
                b.content_x = content_x;
                b.content_y = content_y;
                b.content_width = content_w;
                b.content_height = content_h;
                b.background_media = engine.resolve_background_media(&b.style);
                b.content = box_content;
                b
            } else {
                // Full Taffy layout path for block/flex/grid/image/nested-table cells
                // without cloning `cell` or its descendants!
                let mut cell_style = (**cs).clone();
                cell_style.display = Display::Block;
                cell_style.width = Length::Px(cell_w);
                cell_style.box_sizing = crate::css::BoxSizing::BorderBox;
                cell_style.margin = crate::css::EdgeLengths {
                    top: Length::Px(0.0),
                    right: Length::Px(0.0),
                    bottom: Length::Px(0.0),
                    left: Length::Px(0.0),
                };

                layout_subtree(
                    cell,
                    Some(Arc::new(cell_style)),
                    cell_w.max(1.0),
                    cell_x,
                    0.0,
                    engine,
                    &mut cell_struct_children,
                    Some(tid),
                )
            };

            let bc_end = engine.break_candidates.len();
            cbox.struct_node_id = cell_struct_id;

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
                    pdf_type: cell_pdf_type.to_string(),
                    alt: None,
                    lang: None,
                    children: cell_struct_children,
                });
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
                pdf_type: "TR".to_string(),
                alt: None,
                lang: None,
                children: row_struct_children,
            });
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
    let mut cursor_y = table_node.style.border_top.width + tbl_pad_t + spacing;
    let thead_start_y = cursor_y;
    let mut thead_end_y = cursor_y;
    let mut row_ys: Vec<f32> = Vec::with_capacity(num_rows);
    for &rh in &row_heights {
        row_ys.push(cursor_y);
        cursor_y += rh + spacing;
    }

    let mut table_children: Vec<LaidOutBox> = Vec::with_capacity(num_rows);
    let mut thead_boxes: Vec<LaidOutBox> = Vec::new();
    let mut thead_spanning_cells: Vec<LaidOutBox> = Vec::new();
    let mut body_spanning_cells: Vec<LaidOutBox> = Vec::new();

    for (r, ((row_node, is_thead), row_laid)) in all_rows
        .into_iter()
        .zip(laid_rows.into_iter())
        .enumerate()
    {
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
                if is_thead {
                    thead_spanning_cells.push(lc.cbox);
                } else {
                    body_spanning_cells.push(lc.cbox);
                }
            } else {
                cell_boxes.push(lc.cbox);
            }
        }

        let mut row_box = empty_box(row_node, start_x, row_y, inner_table_w, row_h);
        row_box.struct_node_id = row_struct_ids[r];
        row_box.children = cell_boxes;

        // Every table row is an atomic break unit (never split mid-row!).
        engine.break_candidates.push(BreakCandidate {
            y_top: row_y,
            y_bottom: row_y + row_h,
            break_before: row_node.style.break_before,
            break_after: row_node.style.break_after,
            keep_together: true,
            table_id: Some(tid),
        });

        if is_thead {
            thead_end_y = row_y + row_h + spacing;
            thead_boxes.push(row_box);
        } else {
            table_children.push(row_box);
        }
    }

    // Paint spanning cells after all row boxes in their section so `<tr>` backgrounds
    // on later rows never paint over a spanning cell's background or borders.
    thead_boxes.extend(thead_spanning_cells);
    table_children.extend(body_spanning_cells);

    let total_h = cursor_y + tbl_pad_b + table_node.style.border_bottom.width;

    // Wrap `thead` rows in a dedicated `table_header_id` container so the renderer
    // can cleanly replay the header on continuation pages!
    if !thead_boxes.is_empty() {
        let thead_h = (thead_end_y - thead_start_y).max(0.0);
        let mut thead_container = empty_box(
            table_node,
            start_x,
            thead_start_y,
            inner_table_w,
            thead_h,
        );
        thead_container.tag = "thead".to_string();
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
        table_children.insert(0, thead_container);

        engine.table_headers.push(RepeatableTableHeader {
            table_id: tid,
            table_top: 0.0,
            table_bottom: total_h,
            thead_top: thead_start_y,
            thead_height: thead_h,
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
        if let DomNodeKind::Element(e) = &ch.node.kind {
            if e.tag == "tr" {
                out.push(ch);
            }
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
    let (w, _, _) = crate::inline::measure_text_width(scratch.trim(), &cell.style, fonts);
    w + cell.style.padding.left.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + cell.style.padding.right.resolve_px(0.0).unwrap_or(0.0).max(0.0)
        + cell.style.border_left.width
        + cell.style.border_right.width
        + 4.0
}

fn gather_plain_text(sn: &StyledNode, out: &mut String) {
    match &sn.node.kind {
        DomNodeKind::Text(t) => {
            if !out.is_empty() && !t.starts_with(' ') {
                out.push(' ');
            }
            out.push_str(t.trim());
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
}
