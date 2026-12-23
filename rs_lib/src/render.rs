use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

use skia_safe::{
    pdf, surfaces, BlurStyle, Canvas, ClipOp, Color, Data, FilterMode, Image, MaskFilter, Matrix,
    MipmapMode, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, PathEffect, PathFillType,
    Picture, PictureRecorder, Point, RRect, Rect, SamplingOptions, Shader, TextBlobBuilder,
    TileMode, Vector,
};

use crate::css::{
    compute_styles_owned_with_html, BackgroundImage, BackgroundRepeat, BackgroundSize, BorderSide,
    BorderStyle, ComputedStyle, GradientStop, Length, LinearGradient, ObjectFit, Overflow,
    PageMarginBox, PageRule, RadialGradient, RadialShape, RadialSize, StyleContext, StyledNode,
};
use crate::fonts::FontRegistry;
use crate::html::{parse_html, DomNode, DomNodeKind};
use crate::inline::{LaidOutLine, LaidOutRun};
use crate::layout::{
    compute_layout_with_cache, finalize_paint_tree, list_marker_baseline, BoxContent,
    DecodedMedia, FormControl, HeaderScope, ImageCache, LaidOutBox, StructureEntry,
};
use crate::paginate::{compute_page_slices_with_heights, parse_page_ranges};
use crate::missing_glyph::{draw_unshaped, RenderWarning};
use crate::pdf_post::{
    post_process_pdf, FormPlacement, FormXObjectSpec, PostProcessOptions, StructAttrPatch,
};
use crate::request::{PdfALevel, RenderRequest};
use crate::table_overflow::table_overflow_warning;

const CSS_TO_PDF_SCALE: f32 = 72.0 / 96.0; // 0.75

const DEFAULT_HEADER_TEMPLATE: &str = r#"<div style="font-size:8px;width:100%;display:flex;justify-content:space-between;padding:4px 16px;color:#555555;"><span class="date"></span><span class="title"></span></div>"#;
const DEFAULT_FOOTER_TEMPLATE: &str = r#"<div style="font-size:8px;width:100%;display:flex;justify-content:space-between;padding:4px 16px;color:#555555;"><span class="url"></span><span><span class="pageNumber"></span> / <span class="totalPages"></span></span></div>"#;

static INIT_SKIA_CACHES: OnceLock<()> = OnceLock::new();

/// Renders an HTML document with Puppeteer-compatible options into a valid PDF byte buffer.
pub fn render_document(req: &RenderRequest) -> Result<Vec<u8>, String> {
    render_document_with_warnings(req).map(|out| out.pdf)
}

/// PDF bytes plus the non-fatal warnings collected while rendering them.
#[derive(Debug)]
pub struct RenderOutput {
    pub pdf: Vec<u8>,
    pub warnings: Vec<RenderWarning>,
}

/// Same as [`render_document`], also returning the warnings of this render.
pub fn render_document_with_warnings(req: &RenderRequest) -> Result<RenderOutput, String> {
    render_html(req, Cow::Borrowed(&req.html))
}

/// Same as [`render_document_with_warnings`], freeing the HTML source as soon as it is parsed.
pub fn render_owned_document(mut req: RenderRequest) -> Result<RenderOutput, String> {
    let html = std::mem::take(&mut req.html);
    render_html(&req, Cow::Owned(html))
}

fn render_html(req: &RenderRequest, html: Cow<'_, str>) -> Result<RenderOutput, String> {
    INIT_SKIA_CACHES.get_or_init(|| {
        skia_safe::graphics::set_resource_cache_total_bytes_limit(4 * 1024 * 1024);
        skia_safe::graphics::set_font_cache_limit(1024 * 1024);
    });
    if !req.scale.is_finite() || req.scale < 0.1 || req.scale > 2.0 {
        return Err(format!(
            "Invalid scale {}: must be between 0.1 and 2.0",
            req.scale
        ));
    }
    let pdfa_level = req
        .metadata
        .as_ref()
        .and_then(|m| m.pdfa)
        .unwrap_or(PdfALevel::None);
    let pdfua = req
        .metadata
        .as_ref()
        .and_then(|m| m.pdfua)
        .unwrap_or(false);
    if pdfa_level.is_enabled() && req.encryption.is_some() {
        return Err("PDF/A conformance forbids PDF encryption (/Encrypt).".to_string());
    }

    // 1. Parse HTML DOM, title, lang, and embedded <style> sheets.
    let parsed = parse_html(&html);
    drop(html);

    let mut all_stylesheets: Vec<String> = parsed.styles;
    all_stylesheets.extend(req.extra_css.iter().cloned());

    // 2. Compute CSS styles (including @media, @page, @font-face), moving the DOM without cloning.
    let style_ctx = StyleContext {
        media_type: req.media_type.clone(),
        media_features: req.media_features.clone(),
        viewport_width_px: req.viewport_width_px.max(1.0),
        viewport_height_px: req.viewport_height_px.max(1.0),
    };
    let styled = compute_styles_owned_with_html(
        parsed.body,
        parsed.html_element.as_ref(),
        &all_stylesheets,
        &style_ctx,
    );

    // 3. Resolve default page size & margins (honoring `preferCSSPageSize` + `@page`).
    let (page_w_px, page_h_px, margin_top, margin_right, margin_bottom, margin_left) =
        resolve_page_geometry(req, &styled.page_rules.default);

    if page_w_px < 1.0 || page_h_px < 1.0 {
        return Err("Resolved page dimensions must be positive".to_string());
    }

    let content_w_px = (page_w_px - margin_left - margin_right).max(1.0);
    let content_h_px = (page_h_px - margin_top - margin_bottom).max(1.0);

    // Effective layout width/height in document CSS px after applying Puppeteer `scale`.
    let layout_w_px = (content_w_px / req.scale).max(1.0);
    let page_doc_h_px = (content_h_px / req.scale).max(1.0);

    // 4. Initialize font registry (embedded Sans/Serif/Mono + @font-face + customFonts).
    let mut fonts = FontRegistry::new();
    // PDF/A and PDF/UA both forbid references to `.notdef`.
    fonts.set_replace_missing(pdfa_level.is_enabled() || pdfua);
    for ff in &styled.font_faces {
        if let Some(b64) = &ff.data_base64 {
            fonts.register_base64_full(
                &ff.family,
                ff.weight,
                ff.weight_max,
                ff.italic,
                ff.unicode_ranges.clone(),
                b64,
            );
        }
    }
    fonts.register_payloads(&req.custom_fonts);

    let want_structure = req.tagged || req.outline || pdfua;
    let mut image_cache = ImageCache::new();

    // 5. Compute full document layout via Taffy + Inline IFC + Table engine.
    let mut layout_out = compute_layout_with_cache(
        &styled.root,
        layout_w_px,
        page_doc_h_px,
        &fonts,
        &req.images,
        &parsed.lang,
        want_structure,
        &mut image_cache,
    );
    // The laid-out boxes share or copy what they need from the styled tree.
    drop(styled.root);
    finalize_paint_tree(&mut layout_out.root);
    for fb in &mut layout_out.fixed_boxes {
        finalize_paint_tree(fb);
    }

    // Build O(1) lookup maps for repeatable `<thead>` and `<tfoot>` boxes when present.
    let mut thead_map: HashMap<usize, &LaidOutBox> = HashMap::new();
    let mut tfoot_map: HashMap<usize, &LaidOutBox> = HashMap::new();
    if !layout_out.table_headers.is_empty() {
        collect_table_band_boxes(&layout_out.root, &mut thead_map, &mut tfoot_map);
    }

    // 6. Paginate into clean page slices (honoring per-page `@page :first`/`:left`/`:right` heights).
    let slices = compute_page_slices_with_heights(
        layout_out.total_height,
        |idx| {
            let pr = styled.page_rules.resolved_for_page(idx);
            let (_, ph, mt, _, mb, _) = resolve_page_geometry(req, &pr);
            ((ph - mt - mb).max(1.0) / req.scale).max(1.0)
        },
        &layout_out.break_candidates,
        &layout_out.table_headers,
    );
    let total_pages = slices.len();
    let selected_indices = parse_page_ranges(&req.page_ranges, total_pages)?;
    let table_warning =
        table_overflow_warning(&layout_out.root, layout_w_px, &slices, &selected_indices);

    // 7. Build Skia PDF metadata (including Tagged PDF structure tree & Document Outline).
    let mut metadata = pdf::Metadata::default();
    let raw_title = req
        .metadata
        .as_ref()
        .and_then(|m| m.title.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(&parsed.title);
    let effective_title = if raw_title.is_empty() && pdfua {
        "Untitled Document"
    } else {
        raw_title
    };
    if !effective_title.is_empty() {
        metadata.title = effective_title.to_string();
    }
    if let Some(meta) = &req.metadata {
        if let Some(author) = meta.author.as_deref().filter(|s| !s.is_empty()) {
            metadata.author = author.to_string();
        }
        if let Some(subject) = meta.subject.as_deref().filter(|s| !s.is_empty()) {
            metadata.subject = subject.to_string();
        }
        if let Some(keywords) = meta.keywords.as_deref().filter(|s| !s.is_empty()) {
            metadata.keywords = keywords.to_string();
        }
    }
    if !parsed.lang.is_empty() {
        metadata.lang = parsed.lang.clone();
    } else if pdfua {
        metadata.lang = "en".to_string();
    }
    metadata.creator = req
        .metadata
        .as_ref()
        .and_then(|m| m.creator.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or("@pdfs/lambda-pdf")
        .to_string();
    metadata.pdf_a = pdfa_level.is_enabled();
    // Vector text, paths, SVG, and native raster images are unaffected by `raster_dpi`.
    // Only Skia PDF rasterization fallbacks (notably `MaskFilter::blur` box-shadows) use it:
    // 96 DPI (matching CSS px) cuts shadow blur CPU + PNG encode work by ~2.4x vs 150 DPI
    // while keeping shadows visually crisp; honor explicit higher `maxImageDpi` up to 150 DPI.
    metadata.raster_dpi = Some(
        req.max_image_dpi
            .filter(|&d| d.is_finite() && d > 0.0)
            .map(|d| d.clamp(72.0, 150.0))
            .unwrap_or(96.0),
    );
    if let Some(q) = req.image_quality {
        metadata.encoding_quality = Some(q.clamp(1, 101));
    }
    metadata.compression_level = if selected_indices.len() <= 4 {
        pdf::CompressionLevel::Default
    } else {
        pdf::CompressionLevel::LowButFast
    };

    let mut struct_attr_patches: Vec<StructAttrPatch> = Vec::new();
    let mut ua_paint = UaPaint::default();
    if want_structure {
        let mut figure_bboxes: HashMap<i32, [f32; 4]> = HashMap::new();
        collect_figure_bboxes(
            &layout_out.root,
            margin_left,
            margin_top,
            req.scale,
            page_h_px,
            &mut figure_bboxes,
        );
        if !figure_bboxes.is_empty() {
            apply_figure_bboxes(&mut layout_out.structure_root, &figure_bboxes);
        }
        if pdfua {
            struct_attr_patches.extend([HeaderScope::Column, HeaderScope::Row].map(|scope| {
                StructAttrPatch {
                    marker: header_marker(scope).to_string(),
                    real_type: "TH".to_string(),
                    col_span: None,
                    row_span: None,
                    bbox: None,
                    scope: Some(scope),
                    link_contents: None,
                }
            }));
        }
        if pdfua {
            collect_link_owners(&layout_out.structure_root, None, &mut ua_paint.link_of);
        }
        let root_struct =
            build_skia_structure_tree(&layout_out.structure_root, &mut struct_attr_patches, pdfua);
        layout_out.structure_root.children = Vec::new();
        metadata.structure_element_tree_root = Some(root_struct);
    }
    if req.outline {
        metadata.outline = pdf::Outline::StructureElementHeaders;
    }

    let multi_page = selected_indices.len() > 1;
    let max_image_dpi = req.max_image_dpi.filter(|&d| d.is_finite() && d > 0.0);

    // Pre-record repeatable `<thead>` & `<tfoot>` bands ONCE per unique table_id into `Picture`s.
    let mut thead_pictures: HashMap<usize, Picture> = HashMap::new();
    let mut tfoot_pictures: HashMap<usize, (f32, Picture)> = HashMap::new();
    if multi_page && (!thead_map.is_empty() || !tfoot_map.is_empty()) {
        for &page_idx in &selected_indices {
            if let Some(rh) = &slices[page_idx].repeat_header {
                if !thead_pictures.contains_key(&rh.table_id) {
                    if let Some(&thead_box) = thead_map.get(&rh.table_id) {
                        let bounds = Rect::from_xywh(
                            0.0,
                            0.0,
                            layout_w_px.max(1.0),
                            rh.thead_height.max(1.0),
                        );
                        let mut recorder = PictureRecorder::new();
                        let rec_canvas = recorder.begin_recording(bounds, false);
                        rec_canvas.translate((0.0, -rh.thead_top));
                        let paint_ctx = PaintContext {
                            fonts: &fonts,
                            images: &req.images,
                            print_background: req.print_background,
                            tagged: false,
                            slice_top: rh.thead_top,
                            slice_bottom: rh.thead_top + rh.thead_height,
                            max_image_dpi,
                            render_scale: req.scale,
                            active_node_id: Cell::new(None),
                            ua: None,
                            pdfua,
                        };
                        paint_box(
                            rec_canvas,
                            thead_box,
                            &paint_ctx,
                            false,
                            pdf::node_id::PAGINATION_HEADER_ARTIFACT,
                            false,
                            true,
                        );
                        if let Some(pic) = recorder.finish_recording_as_picture(None) {
                            thead_pictures.insert(rh.table_id, pic);
                        }
                    }
                }
            }
            if let Some(rf) = &slices[page_idx].repeat_footer {
                if !tfoot_pictures.contains_key(&rf.table_id) {
                    if let Some(&tfoot_box) = tfoot_map.get(&rf.table_id) {
                        let bounds = Rect::from_xywh(
                            0.0,
                            0.0,
                            tfoot_box.width.max(1.0),
                            rf.tfoot_height.max(1.0),
                        );
                        let mut recorder = PictureRecorder::new();
                        let rec_canvas = recorder.begin_recording(bounds, false);
                        rec_canvas.translate((-tfoot_box.x, -rf.tfoot_top));
                        let paint_ctx = PaintContext {
                            fonts: &fonts,
                            images: &req.images,
                            print_background: req.print_background,
                            tagged: false,
                            slice_top: rf.tfoot_top,
                            slice_bottom: rf.tfoot_top + rf.tfoot_height,
                            max_image_dpi,
                            render_scale: req.scale,
                            active_node_id: Cell::new(None),
                            ua: None,
                            pdfua,
                        };
                        paint_box(
                            rec_canvas,
                            tfoot_box,
                            &paint_ctx,
                            false,
                            pdf::node_id::PAGINATION_FOOTER_ARTIFACT,
                            false,
                            true,
                        );
                        if let Some(pic) = recorder.finish_recording_as_picture(None) {
                            tfoot_pictures.insert(rf.table_id, (tfoot_box.x, pic));
                        }
                    }
                }
            }
        }
    }

    // Pre-record static `position: fixed` overlays ONCE into a `Picture` for multi-page documents.
    let fixed_picture: Option<Picture> = if multi_page && !layout_out.fixed_boxes.is_empty() {
        let bounds = Rect::from_xywh(0.0, 0.0, layout_w_px.max(1.0), page_doc_h_px.max(1.0));
        let mut recorder = PictureRecorder::new();
        let rec_canvas = recorder.begin_recording(bounds, false);
        let fixed_ctx = PaintContext {
            fonts: &fonts,
            images: &req.images,
            print_background: req.print_background,
            tagged: false,
            slice_top: 0.0,
            slice_bottom: page_doc_h_px,
            max_image_dpi,
            render_scale: req.scale,
            active_node_id: Cell::new(None),
            ua: None,
            pdfua,
        };
        for fb in &layout_out.fixed_boxes {
            paint_box(
                rec_canvas,
                fb,
                &fixed_ctx,
                false,
                pdf::node_id::NOTHING,
                false,
                true,
            );
        }
        recorder.finish_recording_as_picture(None)
    } else {
        None
    };

    // Pre-build header & footer margin templates ONCE before the page loop.
    let total_pages_str = total_pages.to_string();
    let header_band_h = margin_top.max(24.0);
    let footer_band_h = margin_bottom.max(24.0);
    let footer_y = (page_h_px - footer_band_h).max(0.0);

    let (mut prepared_header, mut prepared_footer) = if req.display_header_footer {
        let static_vars = StaticHeaderFooterVars {
            date: &req.date_str,
            title: effective_title,
            url: &req.url,
            total_pages: &total_pages_str,
        };
        let header_html = if req.header_template.trim().is_empty() {
            DEFAULT_HEADER_TEMPLATE
        } else {
            &req.header_template
        };
        let footer_html = if req.footer_template.trim().is_empty() {
            DEFAULT_FOOTER_TEMPLATE
        } else {
            &req.footer_template
        };
        (
            Some(prepare_margin_template(
                header_html,
                &static_vars,
                page_w_px,
                header_band_h,
                &fonts,
                &req.images,
                &mut image_cache,
                req.print_background,
                multi_page,
                max_image_dpi,
                pdfua,
            )),
            Some(prepare_margin_template(
                footer_html,
                &static_vars,
                page_w_px,
                footer_band_h,
                &fonts,
                &req.images,
                &mut image_cache,
                req.print_background,
                multi_page,
                max_image_dpi,
                pdfua,
            )),
        )
    } else {
        (None, None)
    };

    // 8. Stream PDF pages into memory buffer via `skia_safe::pdf::new_document`.
    let cap = (selected_indices.len() * 12 * 1024).clamp(32 * 1024, 1024 * 1024);
    let mut buffer: Vec<u8> = Vec::with_capacity(cap);
    let mut document = pdf::new_document(&mut buffer, Some(&metadata));

    // Track true shared `/Subtype /Form` XObject specs for multi-page deduplication.
    // Specs are placed in this order on each page, so it must match the paint order of the
    // single-page path: `<thead>`, `position: fixed`, header, footer.
    let mut form_xobjects: Vec<FormXObjectSpec> = Vec::new();

    let mut thead_form_indices: HashMap<usize, usize> = HashMap::new();
    for (&table_id, pic) in &thead_pictures {
        if let Some(&thead_box) = thead_map.get(&table_id) {
            // Full content width: cell borders and shadows may extend past the `<thead>` box.
            let w_pt = content_w_px * CSS_TO_PDF_SCALE;
            let h_pt = (thead_box.height.max(1.0) * req.scale) * CSS_TO_PDF_SCALE;
            let sub_pdf = picture_to_sub_pdf(pic, w_pt, h_pt, req.scale);
            let idx = form_xobjects.len();
            form_xobjects.push(FormXObjectSpec {
                sub_pdf,
                width_pt: w_pt,
                height_pt: h_pt,
                placements: Vec::new(),
                is_artifact: want_structure,
            });
            thead_form_indices.insert(table_id, idx);
        }
    }

    let fixed_form_idx: Option<usize> = if let Some(ref pic) = fixed_picture {
        let w_pt = content_w_px * CSS_TO_PDF_SCALE;
        let h_pt = content_h_px * CSS_TO_PDF_SCALE;
        let sub_pdf = picture_to_sub_pdf(pic, w_pt, h_pt, req.scale);
        let idx = form_xobjects.len();
        form_xobjects.push(FormXObjectSpec {
            sub_pdf,
            width_pt: w_pt,
            height_pt: h_pt,
            placements: Vec::new(),
            is_artifact: want_structure,
        });
        Some(idx)
    } else {
        None
    };

    let static_header_form_idx: Option<usize> =
        if let Some(PreparedMarginTemplate::StaticPicture(ref pic)) = prepared_header {
            let w_pt = page_w_px * CSS_TO_PDF_SCALE;
            let h_pt = header_band_h * CSS_TO_PDF_SCALE;
            let sub_pdf = picture_to_sub_pdf(pic, w_pt, h_pt, 1.0);
            let idx = form_xobjects.len();
            form_xobjects.push(FormXObjectSpec {
                sub_pdf,
                width_pt: w_pt,
                height_pt: h_pt,
                placements: Vec::new(),
                is_artifact: want_structure,
            });
            Some(idx)
        } else {
            None
        };

    let static_footer_form_idx: Option<(usize, f32)> =
        if let Some(PreparedMarginTemplate::StaticPicture(ref pic)) = prepared_footer {
            let w_pt = page_w_px * CSS_TO_PDF_SCALE;
            let h_pt = footer_band_h * CSS_TO_PDF_SCALE;
            let sub_pdf = picture_to_sub_pdf(pic, w_pt, h_pt, 1.0);
            let idx = form_xobjects.len();
            form_xobjects.push(FormXObjectSpec {
                sub_pdf,
                width_pt: w_pt,
                height_pt: h_pt,
                placements: Vec::new(),
                is_artifact: want_structure,
            });
            Some((idx, h_pt))
        } else {
            None
        };

    // Resolve effective `<body>` / page background if `printBackground` is enabled.
    let body_bg = layout_out.root.style.background_color;
    let mut is_first_emitted_page = true;
    let has_page_specific = styled.page_rules.has_page_specific_rules();

    for (emitted_page_idx, page_idx) in selected_indices.into_iter().enumerate() {
        let slice = &slices[page_idx];
        let resolved_pr = styled.page_rules.resolved_for_page(page_idx);
        let (pw_px, ph_px, p_mt, p_mr, p_mb, p_ml) = if has_page_specific {
            resolve_page_geometry(req, &resolved_pr)
        } else {
            (
                page_w_px,
                page_h_px,
                margin_top,
                margin_right,
                margin_bottom,
                margin_left,
            )
        };
        let p_content_w_px = (pw_px - p_ml - p_mr).max(1.0);
        let p_content_h_px = (ph_px - p_mt - p_mb).max(1.0);
        let p_layout_w_px = (p_content_w_px / req.scale).max(1.0);
        let p_doc_h_px = (p_content_h_px / req.scale).max(1.0);
        let page_w_pt = pw_px * CSS_TO_PDF_SCALE;
        let page_h_pt = ph_px * CSS_TO_PDF_SCALE;

        let mut page = document.begin_page((page_w_pt, page_h_pt), None);
        let canvas = page.canvas();

        // Apply global 72/96 DPI fix so all coordinates stay in CSS px.
        canvas.scale((CSS_TO_PDF_SCALE, CSS_TO_PDF_SCALE));

        let mut active_page_node: Option<i32> = None;

        // Base white page background unless `omitBackground: true`.
        if !req.omit_background {
            if want_structure {
                pdf::set_node_id(canvas, pdf::node_id::BACKGROUND_ARTIFACT);
                active_page_node = Some(pdf::node_id::BACKGROUND_ARTIFACT);
            }
            let mut bg_paint = Paint::default();
            bg_paint.set_color(Color::WHITE);
            canvas.draw_rect(Rect::from_xywh(0.0, 0.0, pw_px, ph_px), &bg_paint);
        }

        // Fill body background across the page area when `printBackground: true` (or exact).
        if let Some(bg) = body_bg {
            if req.print_background || layout_out.root.style.print_color_adjust_exact {
                if want_structure && active_page_node != Some(pdf::node_id::BACKGROUND_ARTIFACT) {
                    pdf::set_node_id(canvas, pdf::node_id::BACKGROUND_ARTIFACT);
                    active_page_node = Some(pdf::node_id::BACKGROUND_ARTIFACT);
                }
                let mut p = Paint::default();
                p.set_color(bg);
                canvas.draw_rect(Rect::from_xywh(0.0, 0.0, pw_px, ph_px), &p);
            }
        }

        // Paint main paginated content clipped to the margin content box.
        canvas.save();
        canvas.clip_rect(
            Rect::from_xywh(p_ml, p_mt, p_content_w_px, p_content_h_px),
            ClipOp::Intersect,
            false,
        );
        canvas.translate((p_ml, p_mt));
        canvas.scale((req.scale, req.scale));

        let mut content_y_offset = 0.0f32;

        // If this is a table continuation page with a repeatable `<thead>`, render it at top!
        if let Some(rh) = &slice.repeat_header {
            if let Some(&form_idx) = thead_form_indices.get(&rh.table_id) {
                form_xobjects[form_idx].placements.push(FormPlacement {
                    emitted_page_idx,
                    left_pt: p_ml * CSS_TO_PDF_SCALE,
                    top_pt: p_mt * CSS_TO_PDF_SCALE,
                });
                content_y_offset = rh.thead_height;
            } else if let Some(pic) = thead_pictures.get(&rh.table_id) {
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(0.0, 0.0, p_layout_w_px, rh.thead_height),
                    ClipOp::Intersect,
                    false,
                );
                if want_structure
                    && active_page_node != Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT)
                {
                    pdf::set_node_id(canvas, pdf::node_id::PAGINATION_HEADER_ARTIFACT);
                    active_page_node = Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT);
                }
                canvas.draw_picture(pic, None, None);
                canvas.restore();
                content_y_offset = rh.thead_height;
            } else if let Some(&thead_box) = thead_map.get(&rh.table_id) {
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(0.0, 0.0, p_layout_w_px, rh.thead_height),
                    ClipOp::Intersect,
                    false,
                );
                canvas.translate((0.0, -rh.thead_top));
                let paint_ctx = PaintContext {
                    fonts: &fonts,
                    images: &req.images,
                    print_background: req.print_background,
                    tagged: want_structure,
                    slice_top: rh.thead_top,
                    slice_bottom: rh.thead_top + rh.thead_height,
                    max_image_dpi,
                    render_scale: req.scale,
                    active_node_id: Cell::new(active_page_node),
                    ua: None,
                    pdfua,
                };
                paint_box(
                    canvas,
                    thead_box,
                    &paint_ctx,
                    false,
                    pdf::node_id::PAGINATION_HEADER_ARTIFACT,
                    false,
                    true,
                );
                active_page_node = paint_ctx.active_node_id.get();
                canvas.restore();
                content_y_offset = rh.thead_height;
            }
        }

        // Clip and paint the page's document slice `[slice.doc_y_start, slice.doc_y_end]`.
        let slice_h = (slice.doc_y_end - slice.doc_y_start).max(0.0);
        canvas.save();
        canvas.clip_rect(
            Rect::from_xywh(0.0, content_y_offset, p_layout_w_px, slice_h + 0.5),
            ClipOp::Intersect,
            false,
        );
        canvas.translate((0.0, content_y_offset - slice.doc_y_start));

        let paint_ctx = PaintContext {
            fonts: &fonts,
            images: &req.images,
            print_background: req.print_background,
            tagged: want_structure,
            slice_top: slice.doc_y_start,
            slice_bottom: slice.doc_y_end,
            max_image_dpi,
            render_scale: req.scale,
            active_node_id: Cell::new(active_page_node),
            ua: pdfua.then_some(&ua_paint),
            pdfua,
        };
        // Whatever no element tags, such as the border of a `<form>`, is decoration.
        paint_box(
            canvas,
            &layout_out.root,
            &paint_ctx,
            true,
            pdf::node_id::LAYOUT_ARTIFACT,
            false,
            false,
        );
        active_page_node = paint_ctx.active_node_id.get();
        canvas.restore();

        // If this page splits a table with a repeatable `<tfoot>`, draw it below the slice!
        if let Some(rf) = &slice.repeat_footer {
            let foot_y = content_y_offset + slice_h;
            if let Some((tfoot_x, pic)) = tfoot_pictures.get(&rf.table_id) {
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(0.0, foot_y, p_layout_w_px, rf.tfoot_height),
                    ClipOp::Intersect,
                    false,
                );
                if want_structure
                    && active_page_node != Some(pdf::node_id::PAGINATION_FOOTER_ARTIFACT)
                {
                    pdf::set_node_id(canvas, pdf::node_id::PAGINATION_FOOTER_ARTIFACT);
                    active_page_node = Some(pdf::node_id::PAGINATION_FOOTER_ARTIFACT);
                }
                let mat = Matrix::translate((*tfoot_x, foot_y));
                canvas.draw_picture(pic, Some(&mat), None);
                canvas.restore();
            } else if let Some(&tfoot_box) = tfoot_map.get(&rf.table_id) {
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(0.0, foot_y, p_layout_w_px, rf.tfoot_height),
                    ClipOp::Intersect,
                    false,
                );
                canvas.translate((0.0, foot_y - rf.tfoot_top));
                let paint_ctx = PaintContext {
                    fonts: &fonts,
                    images: &req.images,
                    print_background: req.print_background,
                    tagged: want_structure,
                    slice_top: rf.tfoot_top,
                    slice_bottom: rf.tfoot_top + rf.tfoot_height,
                    max_image_dpi,
                    render_scale: req.scale,
                    active_node_id: Cell::new(active_page_node),
                    ua: None,
                    pdfua,
                };
                paint_box(
                    canvas,
                    tfoot_box,
                    &paint_ctx,
                    false,
                    pdf::node_id::PAGINATION_FOOTER_ARTIFACT,
                    false,
                    true,
                );
                active_page_node = paint_ctx.active_node_id.get();
                canvas.restore();
            }
        }

        // Paint `position: fixed` boxes on EVERY paginated page in page coordinates
        // (inside the page clip & scale, unaffected by `-slice.doc_y_start`).
        if let Some(form_idx) = fixed_form_idx {
            form_xobjects[form_idx].placements.push(FormPlacement {
                emitted_page_idx,
                left_pt: p_ml * CSS_TO_PDF_SCALE,
                top_pt: (p_mt + p_content_h_px - content_h_px) * CSS_TO_PDF_SCALE,
            });
        } else if let Some(ref fixed_pic) = fixed_picture {
            if want_structure && active_page_node != Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT)
            {
                pdf::set_node_id(canvas, pdf::node_id::PAGINATION_HEADER_ARTIFACT);
                active_page_node = Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT);
            }
            canvas.draw_picture(fixed_pic, None, None);
        } else if !layout_out.fixed_boxes.is_empty() {
            let fixed_ctx = PaintContext {
                fonts: &fonts,
                images: &req.images,
                print_background: req.print_background,
                tagged: want_structure,
                slice_top: 0.0,
                slice_bottom: p_doc_h_px,
                max_image_dpi,
                render_scale: req.scale,
                active_node_id: Cell::new(active_page_node),
                ua: pdfua.then_some(&ua_paint),
                pdfua,
            };
            let is_repeat_fixed = !is_first_emitted_page;
            for fb in &layout_out.fixed_boxes {
                paint_box(
                    canvas,
                    fb,
                    &fixed_ctx,
                    false,
                    pdf::node_id::LAYOUT_ARTIFACT,
                    false,
                    is_repeat_fixed,
                );
            }
            active_page_node = fixed_ctx.active_node_id.get();
        }
        canvas.restore();
        is_first_emitted_page = false;

        // Render Header & Footer templates in top/bottom margin bands (unscaled by `req.scale`).
        if req.display_header_footer {
            let page_num_str = (page_idx + 1).to_string();
            let p_hdr_h = p_mt.max(24.0);
            let p_ftr_h = p_mb.max(24.0);
            let p_ftr_y = (ph_px - p_ftr_h).max(0.0);

            if let Some(form_idx) = static_header_form_idx {
                form_xobjects[form_idx].placements.push(FormPlacement {
                    emitted_page_idx,
                    left_pt: 0.0,
                    top_pt: 0.0,
                });
            } else if let Some(ref mut hdr) = prepared_header {
                if want_structure
                    && active_page_node != Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT)
                {
                    pdf::set_node_id(canvas, pdf::node_id::PAGINATION_HEADER_ARTIFACT);
                    active_page_node = Some(pdf::node_id::PAGINATION_HEADER_ARTIFACT);
                }
                paint_prepared_margin_template(
                    canvas,
                    hdr,
                    &page_num_str,
                    0.0,
                    0.0,
                    pw_px,
                    p_hdr_h,
                    &fonts,
                    &req.images,
                    &mut image_cache,
                    req.print_background,
                    max_image_dpi,
                    pdfua,
                );
            }

            if let Some((form_idx, h_pt)) = static_footer_form_idx {
                form_xobjects[form_idx].placements.push(FormPlacement {
                    emitted_page_idx,
                    left_pt: 0.0,
                    top_pt: page_h_pt - h_pt,
                });
            } else if let Some(ref mut ftr) = prepared_footer {
                if want_structure
                    && active_page_node != Some(pdf::node_id::PAGINATION_FOOTER_ARTIFACT)
                {
                    pdf::set_node_id(canvas, pdf::node_id::PAGINATION_FOOTER_ARTIFACT);
                    active_page_node = Some(pdf::node_id::PAGINATION_FOOTER_ARTIFACT);
                }
                paint_prepared_margin_template(
                    canvas,
                    ftr,
                    &page_num_str,
                    0.0,
                    p_ftr_y,
                    pw_px,
                    p_ftr_h,
                    &fonts,
                    &req.images,
                    &mut image_cache,
                    req.print_background,
                    max_image_dpi,
                    pdfua,
                );
            }
        }

        // Render CSS `@page` margin boxes (`@top-left`, `@bottom-right`, etc.) automatically!
        if resolved_pr.has_margin_boxes() {
            paint_css_page_margin_boxes(
                canvas,
                &resolved_pr,
                page_idx + 1,
                total_pages,
                pw_px,
                ph_px,
                p_mt,
                p_mr,
                p_mb,
                p_ml,
                &fonts,
                want_structure,
                &mut active_page_node,
            );
        }

        if want_structure && active_page_node != Some(pdf::node_id::NOTHING) {
            pdf::set_node_id(canvas, pdf::node_id::NOTHING);
        }
        document = page.end_page();
    }
    let _ = footer_y;

    document.close();

    // Filter out any Form XObject specs that ended up with 0 placements.
    form_xobjects.retain(|s| !s.placements.is_empty());

    let post_opts = PostProcessOptions {
        pdfa: pdfa_level,
        pdfua,
        title: effective_title,
        creator: &metadata.creator,
        attachments: &req.attachments,
        encryption: req.encryption.as_ref(),
        reserve_signature: req.reserve_signature,
        signature_contents_bytes: req.signature_contents_bytes.unwrap_or(8192),
        form_xobjects,
        struct_attr_patches,
    };

    let pdf = post_process_pdf(buffer, &post_opts)?;
    Ok(RenderOutput {
        pdf,
        warnings: fonts
            .missing_glyph_warning()
            .into_iter()
            .chain(table_warning)
            .collect(),
    })
}

fn resolve_page_geometry(
    req: &RenderRequest,
    page_rule: &PageRule,
) -> (f32, f32, f32, f32, f32, f32) {
    let mut w = req.width_px;
    let mut h = req.height_px;

    if req.prefer_css_page_size {
        if let (Some(pw), Some(ph)) = (page_rule.width_px, page_rule.height_px) {
            w = pw;
            h = ph;
        }
        if let Some(css_landscape) = page_rule.landscape {
            let currently_landscape = w > h;
            if css_landscape != currently_landscape {
                std::mem::swap(&mut w, &mut h);
            }
        }
    }

    let use_css_margins = req.prefer_css_page_size
        || (req.margin_top_px == 0.0
            && req.margin_right_px == 0.0
            && req.margin_bottom_px == 0.0
            && req.margin_left_px == 0.0);

    let mt = if use_css_margins {
        page_rule.margin_top.unwrap_or(req.margin_top_px)
    } else {
        req.margin_top_px
    };
    let mr = if use_css_margins {
        page_rule.margin_right.unwrap_or(req.margin_right_px)
    } else {
        req.margin_right_px
    };
    let mb = if use_css_margins {
        page_rule.margin_bottom.unwrap_or(req.margin_bottom_px)
    } else {
        req.margin_bottom_px
    };
    let ml = if use_css_margins {
        page_rule.margin_left.unwrap_or(req.margin_left_px)
    } else {
        req.margin_left_px
    };

    (w, h, mt.max(0.0), mr.max(0.0), mb.max(0.0), ml.max(0.0))
}

/// Structure type shared by all header cells whose only attribute is `scope`.
fn header_marker(scope: HeaderScope) -> &'static str {
    match scope {
        HeaderScope::Column => "TH__Column",
        HeaderScope::Row => "TH__Row",
    }
}

/// `/Scope` and the `/Contents` of link annotations (taken from the `alt` of a `Link`) are
/// written only when `with_scope` is set (PDF/UA requires them), because they cost a pass over
/// the finished PDF.
fn build_skia_structure_tree(
    entry: &StructureEntry,
    patches: &mut Vec<StructAttrPatch>,
    with_scope: bool,
) -> pdf::StructureElementNode {
    let is_link = entry.pdf_type == "Link";
    let link_contents = entry.alt.clone().filter(|_| is_link && with_scope);
    let has_attrs = entry.col_span.is_some()
        || entry.row_span.is_some()
        || entry.bbox.is_some()
        || link_contents.is_some();
    let scope = entry.scope.filter(|_| with_scope);
    let type_name = if has_attrs {
        let idx = patches.len();
        let marker = format!("{}__A{idx}", entry.pdf_type);
        patches.push(StructAttrPatch {
            marker: marker.clone(),
            real_type: entry.pdf_type.to_string(),
            col_span: entry.col_span,
            row_span: entry.row_span,
            bbox: entry.bbox,
            scope,
            link_contents,
        });
        marker
    } else if let Some(scope) = scope {
        header_marker(scope).to_string()
    } else {
        entry.pdf_type.to_string()
    };
    let mut node = pdf::StructureElementNode::new(&type_name);
    node.set_node_id(entry.node_id);
    if let Some(alt) = entry.alt.as_ref().filter(|_| !is_link) {
        if !alt.is_empty() {
            node.set_alt(alt);
        }
    }
    if let Some(lang) = &entry.lang {
        if !lang.is_empty() {
            node.set_lang(lang);
        }
    }
    for child in &entry.children {
        // IMPORTANT: Use `append_child` (never `set_child_vector` which has ownership bugs).
        node.append_child(build_skia_structure_tree(child, patches, with_scope));
    }
    node
}

fn collect_figure_bboxes(
    b: &LaidOutBox,
    margin_left: f32,
    margin_top: f32,
    scale: f32,
    page_h_px: f32,
    out: &mut HashMap<i32, [f32; 4]>,
) {
    if let Some(sid) = b.struct_node_id {
        if sid > 0 && matches!(b.content, BoxContent::Image(_) | BoxContent::Svg(_)) {
            let x1 = (margin_left + b.x * scale) * CSS_TO_PDF_SCALE;
            let x2 = (margin_left + (b.x + b.width) * scale) * CSS_TO_PDF_SCALE;
            let y_top_px = margin_top + b.y * scale;
            let y_bot_px = margin_top + (b.y + b.height) * scale;
            let y1 = ((page_h_px - y_bot_px) * CSS_TO_PDF_SCALE).max(0.0);
            let y2 = ((page_h_px - y_top_px) * CSS_TO_PDF_SCALE).max(y1);
            out.insert(sid, [x1, y1, x2, y2]);
        }
    }
    for ch in &b.children {
        collect_figure_bboxes(ch, margin_left, margin_top, scale, page_h_px, out);
    }
}

fn apply_figure_bboxes(entry: &mut StructureEntry, map: &HashMap<i32, [f32; 4]>) {
    if entry.pdf_type == "Figure" {
        if let Some(&bb) = map.get(&entry.node_id) {
            entry.bbox = Some(bb);
        }
    }
    for ch in &mut entry.children {
        apply_figure_bboxes(ch, map);
    }
}

fn picture_to_sub_pdf(pic: &Picture, width_pt: f32, height_pt: f32, scale_css: f32) -> Vec<u8> {
    let mut sub_buf = Vec::with_capacity(4096);
    let mut sub_meta = pdf::Metadata::default();
    sub_meta.compression_level = pdf::CompressionLevel::Default;
    let mut sub_doc = pdf::new_document(&mut sub_buf, Some(&sub_meta));
    // Skia rounds page sizes to whole points. Use a whole-point page and push the picture down
    // by the slack, so it exactly fills the form's `/BBox [0 0 width_pt height_pt]`.
    let sub_h_pt = height_pt.max(1.0).ceil();
    let mut page = sub_doc.begin_page((width_pt.max(1.0).ceil(), sub_h_pt), None);
    let canvas = page.canvas();
    canvas.translate((0.0, sub_h_pt - height_pt));
    canvas.scale((CSS_TO_PDF_SCALE * scale_css, CSS_TO_PDF_SCALE * scale_css));
    canvas.draw_picture(pic, None, None);
    sub_doc = page.end_page();
    sub_doc.close();
    sub_buf
}

#[allow(clippy::too_many_arguments)]
fn paint_css_page_margin_boxes(
    canvas: &Canvas,
    pr: &PageRule,
    page_num: usize,
    total_pages: usize,
    pw_px: f32,
    ph_px: f32,
    p_mt: f32,
    p_mr: f32,
    p_mb: f32,
    p_ml: f32,
    fonts: &FontRegistry,
    want_structure: bool,
    active_page_node: &mut Option<i32>,
) {
    let left_x = p_ml.max(12.0);
    let right_x = (pw_px - p_mr.max(12.0)).max(left_x + 1.0);
    let center_x = (left_x + right_x) * 0.5;
    let top_band_h = p_mt.max(24.0);
    let bot_band_h = p_mb.max(24.0);
    let bot_band_y = (ph_px - bot_band_h).max(0.0);

    let draw_slot = |canvas: &Canvas,
                     slot: Option<&PageMarginBox>,
                     align: u8,
                     band_y: f32,
                     band_h: f32,
                     artifact_id: i32,
                     active_node: &mut Option<i32>| {
        let Some(mbox) = slot else { return };
        if mbox.is_empty() {
            return;
        }
        let text = mbox.eval_text(page_num, total_pages);
        if text.is_empty() {
            return;
        }
        if want_structure && *active_node != Some(artifact_id) {
            pdf::set_node_id(canvas, artifact_id);
            *active_node = Some(artifact_id);
        }
        let font_size = mbox.font_size.unwrap_or(10.0).max(4.0);
        let weight = mbox.font_weight.unwrap_or(400);
        let italic = mbox.font_style_italic.unwrap_or(false);
        let default_fams = [String::from("sans-serif")];
        let fams = mbox.font_family.as_deref().unwrap_or(&default_fams);
        let plain = fonts.plain_text(&text, fams, font_size, weight, italic);
        let tw = plain.width;
        let x = match align {
            0 => left_x,
            1 => center_x - tw * 0.5,
            _ => right_x - tw,
        };
        let baseline_y = band_y + (band_h + font_size * 0.72) * 0.5;
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(mbox.color.unwrap_or(Color::from_rgb(0x33, 0x33, 0x33)));
        plain.draw(canvas, fonts, fams, Point::new(x, baseline_y), &paint);
    };

    draw_slot(
        canvas,
        pr.top_left.as_ref(),
        0,
        0.0,
        top_band_h,
        pdf::node_id::PAGINATION_HEADER_ARTIFACT,
        active_page_node,
    );
    draw_slot(
        canvas,
        pr.top_center.as_ref(),
        1,
        0.0,
        top_band_h,
        pdf::node_id::PAGINATION_HEADER_ARTIFACT,
        active_page_node,
    );
    draw_slot(
        canvas,
        pr.top_right.as_ref(),
        2,
        0.0,
        top_band_h,
        pdf::node_id::PAGINATION_HEADER_ARTIFACT,
        active_page_node,
    );
    draw_slot(
        canvas,
        pr.bottom_left.as_ref(),
        0,
        bot_band_y,
        bot_band_h,
        pdf::node_id::PAGINATION_FOOTER_ARTIFACT,
        active_page_node,
    );
    draw_slot(
        canvas,
        pr.bottom_center.as_ref(),
        1,
        bot_band_y,
        bot_band_h,
        pdf::node_id::PAGINATION_FOOTER_ARTIFACT,
        active_page_node,
    );
    draw_slot(
        canvas,
        pr.bottom_right.as_ref(),
        2,
        bot_band_y,
        bot_band_h,
        pdf::node_id::PAGINATION_FOOTER_ARTIFACT,
        active_page_node,
    );
}

fn collect_table_band_boxes<'a>(
    b: &'a LaidOutBox,
    thead_map: &mut HashMap<usize, &'a LaidOutBox>,
    tfoot_map: &mut HashMap<usize, &'a LaidOutBox>,
) {
    if let Some(tid) = b.table_header_id {
        thead_map.insert(tid, b);
    }
    if let Some(tid) = b.table_footer_id {
        tfoot_map.insert(tid, b);
    }
    for ch in &b.children {
        collect_table_band_boxes(ch, thead_map, tfoot_map);
    }
}

struct PaintContext<'a> {
    fonts: &'a FontRegistry,
    images: &'a HashMap<String, String>,
    print_background: bool,
    tagged: bool,
    slice_top: f32,
    slice_bottom: f32,
    max_image_dpi: Option<f32>,
    render_scale: f32,
    active_node_id: Cell<Option<i32>>,
    ua: Option<&'a UaPaint>,
    /// Links outside any structure element are left out, because PDF/UA wants every link
    /// annotation under a `Link`.
    pdfua: bool,
}

/// What painting a PDF/UA document needs on top of tags.
#[derive(Default)]
struct UaPaint {
    /// Link that owns the annotation of text tagged with an element inside the link, such as
    /// `<a><code>`: PDF/UA wants the annotation under the `Link` itself.
    link_of: HashMap<i32, i32>,
    /// Count of drawing done for structure elements, to find table cells that drew nothing.
    tagged_draws: Cell<u32>,
}

fn collect_link_owners(entry: &StructureEntry, link: Option<i32>, out: &mut HashMap<i32, i32>) {
    let link = if entry.pdf_type == "Link" {
        Some(entry.node_id)
    } else {
        link
    };
    for child in &entry.children {
        if let Some(link) = link {
            out.insert(child.node_id, link);
        }
        collect_link_owners(child, link, out);
    }
}

impl PaintContext<'_> {
    #[inline]
    fn ensure_node_id(&self, canvas: &Canvas, node_id: i32) {
        if !self.tagged {
            return;
        }
        if let Some(ua) = self.ua.filter(|_| node_id > 0) {
            ua.tagged_draws.set(ua.tagged_draws.get().wrapping_add(1));
        }
        if self.active_node_id.get() != Some(node_id) {
            pdf::set_node_id(canvas, node_id);
            self.active_node_id.set(Some(node_id));
        }
    }
}

#[inline]
fn has_visible_border(style: &ComputedStyle) -> bool {
    let cc = style.color;
    (style.border_top.width > 0.0
        && style.border_top.style != BorderStyle::None
        && style.border_top.resolved_color(cc).a() > 0)
        || (style.border_right.width > 0.0
            && style.border_right.style != BorderStyle::None
            && style.border_right.resolved_color(cc).a() > 0)
        || (style.border_bottom.width > 0.0
            && style.border_bottom.style != BorderStyle::None
            && style.border_bottom.resolved_color(cc).a() > 0)
        || (style.border_left.width > 0.0
            && style.border_left.style != BorderStyle::None
            && style.border_left.resolved_color(cc).a() > 0)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn paint_box(
    canvas: &Canvas,
    b: &LaidOutBox,
    ctx: &PaintContext<'_>,
    is_root: bool,
    inherited_node_id: i32,
    in_transform: bool,
    is_repeat_header: bool,
) {
    // Subtree vertical culling using precomputed exact `paint_min_y..paint_max_y`.
    if !in_transform && (b.paint_max_y < ctx.slice_top - 2.0 || b.paint_min_y > ctx.slice_bottom + 2.0)
    {
        return;
    }

    let eff_id = if is_repeat_header {
        pdf::node_id::PAGINATION_HEADER_ARTIFACT
    } else {
        b.struct_node_id.unwrap_or(inherited_node_id)
    };

    // Skia leaves out structure elements without content, and a table whose rows lose a cell
    // breaks PDF/UA, so a cell that draws nothing gets a space.
    let empty_cell_check = ctx
        .ua
        .filter(|_| eff_id > 0 && !is_repeat_header && matches!(b.tag, "td" | "th"))
        .map(|ua| ua.tagged_draws.get());

    if b.style.visibility_hidden || b.style.opacity <= 0.001 {
        if empty_cell_check.is_some() {
            paint_empty_cell(canvas, b, ctx, eff_id);
        }
        return;
    }

    let need_layer = b.style.opacity < 0.999;
    let need_transform = b.style.transform.is_some();
    let need_clip = b.style.clips_overflow();
    let child_in_transform = in_transform || need_transform;

    let self_visible = child_in_transform || paints_into_slice(b, ctx);

    if need_layer {
        canvas.save_layer_alpha_f(None, b.style.opacity);
    } else if need_transform || need_clip {
        canvas.save();
    }

    if let Some(t) = &b.style.transform {
        let (tx, ty) = t.resolved_translate(b.width, b.height);
        let cx = b.x + b.width * 0.5;
        let cy = b.y + b.height * 0.5;
        canvas.translate((cx + tx, cy + ty));
        if t.rotate_deg.abs() > 0.001 {
            canvas.rotate(t.rotate_deg, None);
        }
        if (t.scale_x - 1.0).abs() > 0.001 || (t.scale_y - 1.0).abs() > 0.001 {
            canvas.scale((t.scale_x, t.scale_y));
        }
        canvas.translate((-cx, -cy));
    }

    // Named anchor destination for `#id` internal links (suppressed on repeated table headers).
    if !is_repeat_header {
        if let Some(anchor) = &b.anchor_id {
            if !anchor.is_empty()
                && !anchor.as_bytes().contains(&0)
                && (child_in_transform
                    || (b.y >= ctx.slice_top - 1.0 && b.y <= ctx.slice_bottom + 1.0))
            {
                let mut cstr = anchor.as_bytes().to_vec();
                cstr.push(0);
                canvas.annotate_named_destination(Point::new(b.x, b.y), &Data::new_copy(&cstr));
            }
        }
    }

    let rect = Rect::from_xywh(b.x, b.y, b.width, b.height);
    let has_radius = b.style.border_radius.iter().any(|r| match *r {
        Length::Px(v) => v > 0.1,
        Length::Percent(p) => p > 0.01,
        Length::Calc { px, pct } => px > 0.1 || pct > 0.01,
        Length::Auto => false,
    });
    let mut cached_rrect: Option<RRect> = None;
    let get_rrect = |slot: &mut Option<RRect>| -> RRect {
        *slot.get_or_insert_with(|| make_rrect(rect, b.style.border_radius))
    };

    if self_visible {
        let allow_bg = ctx.print_background || b.style.print_color_adjust_exact;

        // 1. Outset box-shadows (painted behind background, clipped outside the element's own border-box per CSS spec).
        if allow_bg && !b.style.box_shadows.is_empty() && b.width > 0.0 && b.height > 0.0 {
            let has_outset = b.style.box_shadows.iter().any(|sh| !sh.inset);
            if has_outset {
                ctx.ensure_node_id(canvas, eff_id);
                canvas.save();
                if has_radius {
                    canvas.clip_rrect(get_rrect(&mut cached_rrect), ClipOp::Difference, true);
                } else {
                    canvas.clip_rect(rect, ClipOp::Difference, false);
                }
                for sh in &b.style.box_shadows {
                    if sh.inset {
                        continue;
                    }
                    let srect = Rect::from_xywh(
                        b.x + sh.offset_x - sh.spread,
                        b.y + sh.offset_y - sh.spread,
                        (b.width + sh.spread * 2.0).max(0.0),
                        (b.height + sh.spread * 2.0).max(0.0),
                    );
                    let mut spaint = Paint::default();
                    spaint.set_anti_alias(true);
                    spaint.set_color(sh.color);
                    if sh.blur > 0.1 {
                        let sigma = sh.blur * 0.5;
                        if let Some(mf) = MaskFilter::blur(BlurStyle::Normal, sigma, true) {
                            spaint.set_mask_filter(mf);
                        }
                    }
                    if has_radius {
                        let sr = make_rrect(srect, b.style.border_radius);
                        canvas.draw_rrect(sr, &spaint);
                    } else {
                        canvas.draw_rect(srect, &spaint);
                    }
                }
                canvas.restore();
            }
        }

        // 2. Background color, linear/radial gradient, & raster/SVG background-image.
        //    (Skip root <body> solid background_color since it was already painted full-page.)
        if allow_bg && b.width > 0.0 && b.height > 0.0 {
            if !is_root {
                if let Some(bg) = b.style.background_color {
                    if bg.a() > 0 {
                        ctx.ensure_node_id(canvas, eff_id);
                        let mut paint = Paint::default();
                        paint.set_anti_alias(true);
                        paint.set_color(bg);
                        if has_radius {
                            canvas.draw_rrect(get_rrect(&mut cached_rrect), &paint);
                        } else {
                            canvas.draw_rect(rect, &paint);
                        }
                    }
                }
            }
            if let Some(bg_img) = &b.style.background_image {
                let shader = match bg_img {
                    BackgroundImage::LinearGradient(grad) => {
                        build_linear_gradient_shader(grad, rect)
                    }
                    BackgroundImage::RadialGradient(grad) => {
                        build_radial_gradient_shader(grad, rect)
                    }
                    BackgroundImage::Url(_) => None,
                };
                if let Some(shader) = shader {
                    ctx.ensure_node_id(canvas, eff_id);
                    let mut paint = Paint::default();
                    paint.set_anti_alias(true);
                    paint.set_shader(shader);
                    if has_radius {
                        canvas.draw_rrect(get_rrect(&mut cached_rrect), &paint);
                    } else {
                        canvas.draw_rect(rect, &paint);
                    }
                }
            }
            if let Some(bg_media) = &b.background_media {
                ctx.ensure_node_id(canvas, eff_id);
                let clip_rr = has_radius.then(|| get_rrect(&mut cached_rrect));
                draw_background_media(canvas, bg_media, rect, clip_rr, &b.style, ctx);
            }
        }

        // 2b. Inset box-shadows (painted above background, inside padding-box, below borders).
        if allow_bg
            && b.width > 0.0
            && b.height > 0.0
            && b.style.box_shadows.iter().any(|sh| sh.inset)
        {
            ctx.ensure_node_id(canvas, eff_id);
            draw_inset_shadows(canvas, rect, has_radius, &b.style);
        }

        // 3. Borders.
        if has_visible_border(&b.style) {
            ctx.ensure_node_id(canvas, eff_id);
            draw_borders(canvas, rect, has_radius, &b.style);
        }

        // 4. Block-level `<a href="...">` annotation.
        if let Some(href) = &b.href {
            if b.tag == "a" && b.width > 0.0 && b.height > 0.0 && !(ctx.pdfua && eff_id <= 0) {
                ctx.ensure_node_id(canvas, eff_id);
                emit_link_annotation(canvas, rect, href);
            }
        }
    }

    // 5. Clipping if `overflow-x` / `overflow-y` is `hidden` or `clip`.
    if need_clip {
        let clip_x = b.style.overflow_x != Overflow::Visible;
        let clip_y = b.style.overflow_y != Overflow::Visible;
        if clip_x && clip_y {
            if has_radius {
                canvas.clip_rrect(get_rrect(&mut cached_rrect), ClipOp::Intersect, true);
            } else {
                canvas.clip_rect(rect, ClipOp::Intersect, false);
            }
        } else if clip_x {
            canvas.clip_rect(
                Rect::from_ltrb(rect.left, -1_000_000.0, rect.right, 1_000_000.0),
                ClipOp::Intersect,
                false,
            );
        } else if clip_y {
            canvas.clip_rect(
                Rect::from_ltrb(-1_000_000.0, rect.top, 1_000_000.0, rect.bottom),
                ClipOp::Intersect,
                false,
            );
        }
    }

    if self_visible {
        // 6. List marker (`<li>`).
        if let Some(marker) = &b.list_marker {
            let marker_y = list_marker_baseline(b);
            if child_in_transform
                || (marker_y >= ctx.slice_top - b.style.font_size
                    && marker_y <= ctx.slice_bottom + b.style.font_size)
            {
                ctx.ensure_node_id(canvas, b.list_marker_struct_id.unwrap_or(eff_id));
                paint_list_marker(canvas, b, marker, marker_y, ctx);
            }
        }

        // 7. Box leaf content (inline text, image, horizontal rule).
        match &b.content {
            BoxContent::InlineText(inline_layout) => {
                for line in &inline_layout.lines {
                    let line_top = b.content_y + line.y;
                    let line_bottom = line_top + line.height;
                    if !child_in_transform
                        && (line_bottom < ctx.slice_top - 0.5 || line_top > ctx.slice_bottom + 0.5)
                    {
                        continue;
                    }
                    paint_inline_line(
                        canvas,
                        b.content_x,
                        line_top,
                        line,
                        ctx,
                        eff_id,
                        is_repeat_header,
                    );
                }
            }
            BoxContent::Image(decoded) => {
                if b.content_width > 0.0 && b.content_height > 0.0 {
                    ctx.ensure_node_id(canvas, eff_id);
                    let dst = compute_object_fit_rect(
                        b.content_x,
                        b.content_y,
                        b.content_width,
                        b.content_height,
                        decoded.natural_width,
                        decoded.natural_height,
                        b.style.object_fit,
                    );
                    let mut paint = Paint::default();
                    paint.set_anti_alias(true);
                    canvas.save();
                    let clip_r = Rect::from_xywh(
                        b.content_x,
                        b.content_y,
                        b.content_width,
                        b.content_height,
                    );
                    if has_radius {
                        canvas.clip_rrect(
                            make_rrect(clip_r, b.style.border_radius),
                            ClipOp::Intersect,
                            true,
                        );
                    } else {
                        canvas.clip_rect(clip_r, ClipOp::Intersect, false);
                    }
                    draw_raster_image(
                        canvas,
                        &decoded.image,
                        decoded.natural_width,
                        decoded.natural_height,
                        dst,
                        &paint,
                        ctx.max_image_dpi,
                        ctx.render_scale,
                    );
                    canvas.restore();
                }
            }
            BoxContent::Svg(svg) => {
                if b.content_width > 0.0 && b.content_height > 0.0 {
                    ctx.ensure_node_id(canvas, eff_id);
                    let (nat_w, nat_h) = svg.intrinsic_size();
                    let dst = compute_object_fit_rect(
                        b.content_x,
                        b.content_y,
                        b.content_width,
                        b.content_height,
                        nat_w,
                        nat_h,
                        b.style.object_fit,
                    );
                    canvas.save();
                    let clip_r = Rect::from_xywh(
                        b.content_x,
                        b.content_y,
                        b.content_width,
                        b.content_height,
                    );
                    if has_radius {
                        canvas.clip_rrect(
                            make_rrect(clip_r, b.style.border_radius),
                            ClipOp::Intersect,
                            true,
                        );
                    } else {
                        canvas.clip_rect(clip_r, ClipOp::Intersect, false);
                    }
                    crate::svg::render_svg_with_images(
                        canvas,
                        svg,
                        dst,
                        b.style.color,
                        ctx.fonts,
                        Some(ctx.images),
                    );
                    canvas.restore();
                }
            }
            BoxContent::Hr => {
                // Only draw a default fallback 1px line if the author didn't supply borders or background.
                if !has_visible_border(&b.style) && b.style.background_color.is_none() {
                    ctx.ensure_node_id(canvas, eff_id);
                    let mut paint = Paint::default();
                    paint.set_color(Color::from_rgb(204, 204, 204));
                    paint.set_stroke_width(b.height.max(1.0));
                    let y = b.y + b.height * 0.5;
                    canvas.draw_line(Point::new(b.x, y), Point::new(b.x + b.width, y), &paint);
                }
            }
            BoxContent::FormControl(ctrl) => {
                ctx.ensure_node_id(canvas, eff_id);
                paint_form_control(canvas, b, ctrl, ctx);
            }
            BoxContent::Container => {}
        }
    }

    // 8. Paint children in pre-computed z-index order (zero Vec allocs per node!).
    if !b.children.is_empty() {
        if b.paint_order.is_empty() {
            for ch in &b.children {
                paint_box(
                    canvas,
                    ch,
                    ctx,
                    false,
                    eff_id,
                    child_in_transform,
                    is_repeat_header,
                );
            }
        } else {
            for &idx in &b.paint_order {
                paint_box(
                    canvas,
                    &b.children[idx as usize],
                    ctx,
                    false,
                    eff_id,
                    child_in_transform,
                    is_repeat_header,
                );
            }
        }
    }

    if need_layer || need_transform || need_clip {
        canvas.restore();
    }

    if let (Some(ua), Some(draws)) = (ctx.ua, empty_cell_check) {
        if self_visible && ua.tagged_draws.get() == draws {
            paint_empty_cell(canvas, b, ctx, eff_id);
        }
    }
}

#[inline(never)]
fn paint_empty_cell(canvas: &Canvas, b: &LaidOutBox, ctx: &PaintContext<'_>, node_id: i32) {
    ctx.ensure_node_id(canvas, node_id);
    let size = b.style.font_size.max(1.0);
    let text = ctx.fonts.plain_text(" ", &b.style.font_family, size, 400, false);
    let mut paint = Paint::default();
    paint.set_color(b.style.color);
    let at = Point::new(b.content_x, b.content_y + size);
    text.draw(canvas, ctx.fonts, &b.style.font_family, at, &paint);
}

/// Kept out of `paint_box` so its locals do not grow that function's recursive stack frame.
#[inline(never)]
fn paint_list_marker(
    canvas: &Canvas,
    b: &LaidOutBox,
    marker: &str,
    marker_y: f32,
    ctx: &PaintContext<'_>,
) {
    let marker_text = |m: &str| {
        ctx.fonts.plain_text(
            m,
            &b.style.font_family,
            b.style.font_size,
            b.style.font_weight,
            false,
        )
    };
    let mut plain = marker_text(marker);
    // `circle` / `square` bullets are ours, not the author's text: when no font has
    // them (lite-fonts), use the disc bullet instead of reporting a missing glyph.
    if matches!(marker, "\u{25E6}" | "\u{25AA}") && plain.has_missing() {
        plain = marker_text("\u{2022}");
    }
    let mw = plain.width;
    let mut mp = Paint::default();
    mp.set_anti_alias(true);
    mp.set_color(b.style.color);
    let marker_x = if b.style.direction == crate::css::Direction::Rtl {
        b.x + b.width + 6.0
    } else {
        b.x - mw - 6.0
    };
    plain.draw(
        canvas,
        ctx.fonts,
        &b.style.font_family,
        Point::new(marker_x, marker_y),
        &mp,
    );
}

fn paint_inline_line(
    canvas: &Canvas,
    origin_x: f32,
    line_top: f32,
    line: &LaidOutLine,
    ctx: &PaintContext<'_>,
    inherited_node_id: i32,
    is_repeat_header: bool,
) {
    let baseline_y = line_top + line.baseline;
    for (i, run) in line.runs.iter().enumerate() {
        // Runs of one highlighted element share a background, so its corners are at the ends.
        let bg_end = if i > 0 && shares_background(&line.runs[i - 1], run) {
            None
        } else {
            let joined = line.runs[i..].windows(2).take_while(|w| shares_background(&w[0], &w[1]));
            Some(&line.runs[i + joined.count()])
        };
        paint_inline_run(
            canvas,
            origin_x,
            baseline_y,
            line.height,
            run,
            bg_end,
            ctx,
            inherited_node_id,
            is_repeat_header,
        );
    }
}

fn shares_background(a: &LaidOutRun, b: &LaidOutRun) -> bool {
    a.inline_bg.is_some()
        && a.inline_bg == b.inline_bg
        && a.style.print_color_adjust_exact == b.style.print_color_adjust_exact
        && a.inline_radius == b.inline_radius
        && a.inline_pad.top == b.inline_pad.top
        && a.inline_pad.bottom == b.inline_pad.bottom
        && a.inline_pad.right == 0.0
        && b.inline_pad.left == 0.0
        && (a.ascent - b.ascent).abs() < 0.01
        && (a.descent - b.descent).abs() < 0.01
        && (a.x + a.width - b.x).abs() < 0.01
}

/// `bg_end` is the last run of the background that starts at this run, if any.
#[allow(clippy::too_many_arguments)]
fn paint_inline_run(
    canvas: &Canvas,
    origin_x: f32,
    baseline_y: f32,
    line_height: f32,
    run: &LaidOutRun,
    bg_end: Option<&LaidOutRun>,
    ctx: &PaintContext<'_>,
    inherited_node_id: i32,
    is_repeat_header: bool,
) {
    if run.text.is_empty() {
        return;
    }
    let rx = origin_x + run.x;

    let run_node_id = if is_repeat_header {
        pdf::node_id::PAGINATION_HEADER_ARTIFACT
    } else {
        run.struct_node_id.unwrap_or(inherited_node_id)
    };
    ctx.ensure_node_id(canvas, run_node_id);

    // Optional inline highlight/background (e.g. `<mark>`, `<code>`).
    let allow_bg = ctx.print_background || run.style.print_color_adjust_exact;
    if allow_bg {
        if let (Some(bg), Some(last)) = (run.inline_bg, bg_end) {
            let top = baseline_y - run.ascent - run.inline_pad.top;
            let height = run.ascent + run.descent + run.inline_pad.top + run.inline_pad.bottom;
            let fill = |left: f32, right: f32, color: Color, radius: f32| {
                if color.a() == 0 || right <= left {
                    return;
                }
                let rect = Rect::from_ltrb(left, top, right, top + height);
                let mut bp = Paint::default();
                bp.set_anti_alias(true);
                bp.set_color(color);
                if radius > 0.1 {
                    canvas.draw_rrect(RRect::new_rect_xy(rect, radius, radius), &bp);
                } else {
                    canvas.draw_rect(rect, &bp);
                }
            };
            // Padding of an outer element is painted with its own background, if any.
            let end = origin_x + last.x + last.width;
            let outer_left = run.outer_pad.as_deref().map_or(0.0, |o| o.left());
            let outer_right = last.outer_pad.as_deref().map_or(0.0, |o| o.right());
            fill(rx + outer_left, end - outer_right, bg, run.inline_radius);
            let mut x = rx + outer_left;
            for layer in run.outer_pad.iter().flat_map(|o| &o.layers) {
                fill(x - layer.left, x, layer.bg.unwrap_or(Color::TRANSPARENT), 0.0);
                x -= layer.left;
            }
            let mut x = end - outer_right;
            for layer in last.outer_pad.iter().flat_map(|o| &o.layers) {
                fill(x, x + layer.right, layer.bg.unwrap_or(Color::TRANSPARENT), 0.0);
                x += layer.right;
            }
        }
    }

    let cached = if let Some(slot) = run.font_slot {
        ctx.fonts.resolve_cached_slot(slot, run.style.font_size)
    } else {
        ctx.fonts.resolve_cached(
            &run.style.font_family,
            run.style.font_size,
            run.style.font_weight,
            run.style.font_italic,
        )
    };

    let mut text_paint = Paint::default();
    text_paint.set_anti_alias(true);
    text_paint.set_color(run.style.color);

    let draw_x = rx + run.inline_pad.left;
    let draw_y = match run.style.vertical_align {
        crate::css::VerticalAlign::Super => baseline_y - run.style.font_size * 0.35,
        crate::css::VerticalAlign::Sub => baseline_y + run.style.font_size * 0.2,
        _ => baseline_y,
    };

    if let Some(shaped) = &run.shaped {
        ctx.fonts
            .record_missing(&run.style.font_family, &shaped.missing);
        if !shaped.glyphs.is_empty() {
            let mut builder = TextBlobBuilder::new();
            let mut wrote_any = false;
            for seg in &shaped.segments {
                let gs = seg.glyph_start as usize;
                let ge = seg.glyph_end as usize;
                let ts = seg.text_start as usize;
                let te = seg.text_end as usize;
                if gs < ge
                    && ge <= shaped.glyphs.len()
                    && ts < te
                    && te <= run.text.len()
                    && run.text.is_char_boundary(ts)
                    && run.text.is_char_boundary(te)
                {
                    let seg_glyphs = &shaped.glyphs[gs..ge];
                    let seg_bytes = &run.text.as_bytes()[ts..te];
                    let max_c = seg_bytes.len().saturating_sub(1) as u32;
                    let (glyphs, positions, utf8_buf, clusters) = builder.alloc_run_text_pos(
                        &cached.font,
                        seg_glyphs.len(),
                        seg_bytes.len(),
                        None,
                    );
                    utf8_buf.copy_from_slice(seg_bytes);
                    let mut prev_c = if seg.is_rtl { max_c } else { 0 };
                    for (i, g) in seg_glyphs.iter().enumerate() {
                        glyphs[i] = g.glyph_id;
                        positions[i] = Point::new(g.x_pos, g.y_pos);
                        let raw_c = g.cluster.saturating_sub(seg.text_start).min(max_c);
                        let clamped_c = if seg.is_rtl {
                            raw_c.min(prev_c)
                        } else {
                            raw_c.max(prev_c)
                        };
                        clusters[i] = clamped_c;
                        prev_c = clamped_c;
                    }
                    wrote_any = true;
                }
            }
            if !wrote_any {
                let text_bytes = run.text.as_bytes();
                let max_c = text_bytes.len().saturating_sub(1) as u32;
                let (glyphs, positions, utf8_buf, clusters) = builder.alloc_run_text_pos(
                    &cached.font,
                    shaped.glyphs.len(),
                    text_bytes.len(),
                    None,
                );
                utf8_buf.copy_from_slice(text_bytes);
                for (i, g) in shaped.glyphs.iter().enumerate() {
                    glyphs[i] = g.glyph_id;
                    positions[i] = Point::new(g.x_pos, g.y_pos);
                    clusters[i] = g.cluster.min(max_c);
                }
            }
            if let Some(blob) = builder.make() {
                canvas.draw_text_blob(&blob, Point::new(draw_x, draw_y), &text_paint);
            }
        }
    } else {
        draw_unshaped(
            canvas,
            ctx.fonts,
            &run.style.font_family,
            &cached,
            &run.text,
            Point::new(draw_x, draw_y),
            (
                run.style.letter_spacing,
                run.style.word_spacing + run.justify_space,
            ),
            &text_paint,
        );
    }

    // Text decorations (underline / line-through) follow the text, not the padding around it.
    let text_end = rx + run.width - run.inline_pad.right;
    let stroke_w = (run.style.font_size * 0.075).max(0.75);
    if run.style.text_underline {
        let mut lp = Paint::default();
        lp.set_anti_alias(true);
        lp.set_color(run.style.color);
        lp.set_stroke_width(stroke_w);
        let uy = draw_y + run.descent * 0.35;
        canvas.draw_line(Point::new(draw_x, uy), Point::new(text_end, uy), &lp);
    }
    if run.style.text_line_through {
        let mut lp = Paint::default();
        lp.set_anti_alias(true);
        lp.set_color(run.style.color);
        lp.set_stroke_width(stroke_w);
        let sy = draw_y - run.ascent * 0.35;
        canvas.draw_line(Point::new(draw_x, sy), Point::new(text_end, sy), &lp);
    }

    // Hyperlink PDF annotations (`<a href="https://...">` and `<a href="#id">`).
    if let Some(href) = run.href.as_ref().filter(|_| !(ctx.pdfua && run_node_id <= 0)) {
        let link_rect = Rect::from_xywh(
            rx,
            baseline_y - run.ascent,
            run.width,
            (run.ascent + run.descent).max(line_height * 0.8),
        );
        if let Some(&link) = ctx.ua.and_then(|ua| ua.link_of.get(&run_node_id)) {
            ctx.ensure_node_id(canvas, link);
        }
        emit_link_annotation(canvas, link_rect, href);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SanitizedLink<'a> {
    Destination(&'a str),
    Uri(&'a str),
}

fn has_safe_uri_scheme(s: &str) -> bool {
    const SAFE_SCHEMES: &[&str] = &["http://", "https://", "mailto:", "tel:"];
    SAFE_SCHEMES.iter().any(|scheme| {
        s.len() >= scheme.len()
            && s.is_char_boundary(scheme.len())
            && s[..scheme.len()].eq_ignore_ascii_case(scheme)
    })
}

fn sanitize_link_href(href: &str) -> Option<SanitizedLink<'_>> {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.as_bytes().contains(&0) {
        return None;
    }
    if let Some(dest) = trimmed.strip_prefix('#') {
        return (!dest.is_empty()).then_some(SanitizedLink::Destination(dest));
    }
    if has_safe_uri_scheme(trimmed) {
        return Some(SanitizedLink::Uri(trimmed));
    }
    None
}

fn emit_link_annotation(canvas: &Canvas, rect: Rect, href: &str) {
    match sanitize_link_href(href) {
        Some(SanitizedLink::Destination(dest)) => {
            let mut cstr = dest.as_bytes().to_vec();
            cstr.push(0);
            canvas.annotate_link_to_destination(rect, &Data::new_copy(&cstr));
        }
        Some(SanitizedLink::Uri(uri)) => {
            let mut cstr = uri.as_bytes().to_vec();
            cstr.push(0);
            canvas.annotate_rect_with_url(rect, &Data::new_copy(&cstr));
        }
        None => {}
    }
}

fn make_rrect(rect: Rect, radii: [Length; 4]) -> RRect {
    let w = rect.width().max(0.0);
    let h = rect.height().max(0.0);
    let mut rx = [0.0f32; 4];
    let mut ry = [0.0f32; 4];
    for i in 0..4 {
        match radii[i] {
            Length::Px(px) => {
                let v = px.max(0.0);
                rx[i] = v;
                ry[i] = v;
            }
            Length::Percent(p) => {
                let f = (p / 100.0).max(0.0);
                rx[i] = w * f;
                ry[i] = h * f;
            }
            Length::Calc { px, pct } => {
                let f = pct / 100.0;
                rx[i] = (w * f + px).max(0.0);
                ry[i] = (h * f + px).max(0.0);
            }
            Length::Auto => {}
        }
    }
    // CSS Backgrounds & Borders §5.5 overlapping curves reduction factor.
    let mut scale = 1.0f32;
    let top = rx[0] + rx[1];
    let bot = rx[3] + rx[2];
    let left = ry[0] + ry[3];
    let right = ry[1] + ry[2];
    if top > w && top > 0.0 {
        scale = scale.min(w / top);
    }
    if bot > w && bot > 0.0 {
        scale = scale.min(w / bot);
    }
    if left > h && left > 0.0 {
        scale = scale.min(h / left);
    }
    if right > h && right > 0.0 {
        scale = scale.min(h / right);
    }
    let r = [
        Vector::new(rx[0] * scale, ry[0] * scale),
        Vector::new(rx[1] * scale, ry[1] * scale),
        Vector::new(rx[2] * scale, ry[2] * scale),
        Vector::new(rx[3] * scale, ry[3] * scale),
    ];
    RRect::new_rect_radii(rect, &r)
}

fn draw_borders(canvas: &Canvas, rect: Rect, has_radius: bool, style: &ComputedStyle) {
    let cc = style.color;
    let sides = [
        style.border_top,
        style.border_right,
        style.border_bottom,
        style.border_left,
    ];

    // Fast path: uniform border across all 4 sides (supports border-radius cleanly!).
    let c0 = sides[0].resolved_color(cc);
    let uniform = sides[0].width == sides[1].width
        && sides[1].width == sides[2].width
        && sides[2].width == sides[3].width
        && c0 == sides[1].resolved_color(cc)
        && c0 == sides[2].resolved_color(cc)
        && c0 == sides[3].resolved_color(cc)
        && sides[0].style == sides[1].style
        && sides[1].style == sides[2].style
        && sides[2].style == sides[3].style;

    if uniform {
        let s = sides[0];
        if s.style == BorderStyle::Double && s.width >= 3.0 {
            let line_w = (s.width / 3.0).max(1.0);
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_style(PaintStyle::Stroke);
            paint.set_color(c0);
            paint.set_stroke_width(line_w);
            for inset in [line_w * 0.5, s.width - line_w * 0.5] {
                let r = Rect::from_xywh(
                    rect.left + inset,
                    rect.top + inset,
                    (rect.width() - inset * 2.0).max(0.0),
                    (rect.height() - inset * 2.0).max(0.0),
                );
                if has_radius {
                    canvas.draw_rrect(make_rrect(r, style.border_radius), &paint);
                } else {
                    canvas.draw_rect(r, &paint);
                }
            }
            return;
        }
        let inset = s.width * 0.5;
        let inner = Rect::from_xywh(
            rect.left + inset,
            rect.top + inset,
            (rect.width() - s.width).max(0.0),
            (rect.height() - s.width).max(0.0),
        );
        let paint = make_border_paint(s, cc);
        if has_radius {
            let rr = make_rrect(inner, style.border_radius);
            canvas.draw_rrect(rr, &paint);
        } else {
            canvas.draw_rect(inner, &paint);
        }
        return;
    }

    // Individual side borders.
    draw_border_line(
        canvas,
        style.border_top,
        cc,
        Point::new(rect.left, rect.top + style.border_top.width * 0.5),
        Point::new(rect.right, rect.top + style.border_top.width * 0.5),
        0.0,
        1.0,
    );
    draw_border_line(
        canvas,
        style.border_right,
        cc,
        Point::new(rect.right - style.border_right.width * 0.5, rect.top),
        Point::new(rect.right - style.border_right.width * 0.5, rect.bottom),
        -1.0,
        0.0,
    );
    draw_border_line(
        canvas,
        style.border_bottom,
        cc,
        Point::new(rect.left, rect.bottom - style.border_bottom.width * 0.5),
        Point::new(rect.right, rect.bottom - style.border_bottom.width * 0.5),
        0.0,
        -1.0,
    );
    draw_border_line(
        canvas,
        style.border_left,
        cc,
        Point::new(rect.left + style.border_left.width * 0.5, rect.top),
        Point::new(rect.left + style.border_left.width * 0.5, rect.bottom),
        1.0,
        0.0,
    );
}

#[inline(never)]
fn draw_inset_shadows(canvas: &Canvas, rect: Rect, has_radius: bool, style: &ComputedStyle) {
    let pbox = Rect::from_xywh(
        rect.left + style.border_left.width,
        rect.top + style.border_top.width,
        (rect.width() - style.border_left.width - style.border_right.width).max(0.0),
        (rect.height() - style.border_top.width - style.border_bottom.width).max(0.0),
    );
    if pbox.width() <= 0.0 || pbox.height() <= 0.0 {
        return;
    }
    canvas.save();
    if has_radius {
        canvas.clip_rrect(make_rrect(pbox, style.border_radius), ClipOp::Intersect, true);
    } else {
        canvas.clip_rect(pbox, ClipOp::Intersect, false);
    }
    for sh in &style.box_shadows {
        if !sh.inset || sh.color.a() == 0 {
            continue;
        }
        let hole = Rect::from_xywh(
            pbox.left + sh.offset_x + sh.spread,
            pbox.top + sh.offset_y + sh.spread,
            (pbox.width() - sh.spread * 2.0).max(0.0),
            (pbox.height() - sh.spread * 2.0).max(0.0),
        );
        let pad = sh.blur * 3.0 + sh.offset_x.abs() + sh.offset_y.abs() + sh.spread.abs() + 64.0;
        let outer = Rect::from_ltrb(
            pbox.left - pad,
            pbox.top - pad,
            pbox.right + pad,
            pbox.bottom + pad,
        );
        let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
        pb.add_rect(outer, None, None);
        if hole.width() > 0.0 && hole.height() > 0.0 {
            if has_radius {
                pb.add_rrect(make_rrect(hole, style.border_radius), None, None);
            } else {
                pb.add_rect(hole, None, None);
            }
        }
        let path = pb.detach();
        let mut spaint = Paint::default();
        spaint.set_anti_alias(true);
        spaint.set_color(sh.color);
        if sh.blur > 0.1 {
            if let Some(mf) = MaskFilter::blur(BlurStyle::Normal, sh.blur * 0.5, true) {
                spaint.set_mask_filter(mf);
            }
        }
        canvas.draw_path(&path, &spaint);
    }
    canvas.restore();
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn draw_raster_image(
    canvas: &Canvas,
    image: &Image,
    nat_w: f32,
    nat_h: f32,
    dst: Rect,
    paint: &Paint,
    max_image_dpi: Option<f32>,
    render_scale: f32,
) {
    if let Some(dpi) = max_image_dpi {
        if dpi > 0.0 && nat_w > 1.0 && nat_h > 1.0 && dst.width() > 0.5 && dst.height() > 0.5 {
            let max_px_w = ((dst.width() * render_scale / 96.0) * dpi).ceil().max(1.0);
            let max_px_h = ((dst.height() * render_scale / 96.0) * dpi).ceil().max(1.0);
            if nat_w > max_px_w * 1.25 || nat_h > max_px_h * 1.25 {
                let s = (max_px_w / nat_w).min(max_px_h / nat_h).min(1.0);
                let tw = (nat_w * s).round().max(1.0) as i32;
                let th = (nat_h * s).round().max(1.0) as i32;
                if let Some(mut surf) = surfaces::raster_n32_premul((tw, th)) {
                    let mut p = Paint::default();
                    p.set_anti_alias(true);
                    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
                    surf.canvas().draw_image_rect_with_sampling_options(
                        image,
                        None,
                        Rect::from_xywh(0.0, 0.0, tw as f32, th as f32),
                        sampling,
                        &p,
                    );
                    let down = surf.image_snapshot();
                    canvas.draw_image_rect_with_sampling_options(
                        &down,
                        None,
                        dst,
                        SamplingOptions::default(),
                        paint,
                    );
                    return;
                }
            }
        }
    }
    canvas.draw_image_rect_with_sampling_options(
        image,
        None,
        dst,
        SamplingOptions::default(),
        paint,
    );
}

#[inline(never)]
fn paint_form_control(
    canvas: &Canvas,
    b: &LaidOutBox,
    ctrl: &FormControl,
    ctx: &PaintContext<'_>,
) {
    let rect = Rect::from_xywh(b.x, b.y, b.width, b.height);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }

    match ctrl {
        FormControl::Checkbox { checked } => {
            let r = RRect::new_rect_xy(rect, 2.0, 2.0);
            let mut fill = Paint::default();
            fill.set_anti_alias(true);
            fill.set_color(if *checked {
                Color::from_rgb(37, 99, 235)
            } else {
                Color::WHITE
            });
            canvas.draw_rrect(r, &fill);

            let mut stroke = Paint::default();
            stroke.set_anti_alias(true);
            stroke.set_style(PaintStyle::Stroke);
            stroke.set_stroke_width(1.0);
            stroke.set_color(if *checked {
                Color::from_rgb(37, 99, 235)
            } else {
                Color::from_rgb(118, 118, 118)
            });
            canvas.draw_rrect(r, &stroke);

            if *checked {
                let mut check = Paint::default();
                check.set_anti_alias(true);
                check.set_style(PaintStyle::Stroke);
                check.set_color(Color::WHITE);
                check.set_stroke_width((rect.width() * 0.16).max(1.5));
                check.set_stroke_cap(PaintCap::Round);
                check.set_stroke_join(PaintJoin::Round);
                let mut pb = PathBuilder::new();
                pb.move_to((rect.left + rect.width() * 0.22, rect.top + rect.height() * 0.52));
                pb.line_to((rect.left + rect.width() * 0.44, rect.top + rect.height() * 0.74));
                pb.line_to((rect.left + rect.width() * 0.78, rect.top + rect.height() * 0.28));
                canvas.draw_path(&pb.detach(), &check);
            }
        }
        FormControl::Radio { checked } => {
            let cx = rect.left + rect.width() * 0.5;
            let cy = rect.top + rect.height() * 0.5;
            let rad = (rect.width().min(rect.height()) * 0.5 - 0.5).max(1.0);
            let mut fill = Paint::default();
            fill.set_anti_alias(true);
            fill.set_color(Color::WHITE);
            canvas.draw_circle((cx, cy), rad, &fill);

            let mut ring = Paint::default();
            ring.set_anti_alias(true);
            ring.set_style(PaintStyle::Stroke);
            ring.set_stroke_width(1.2);
            ring.set_color(if *checked {
                Color::from_rgb(37, 99, 235)
            } else {
                Color::from_rgb(118, 118, 118)
            });
            canvas.draw_circle((cx, cy), rad, &ring);

            if *checked {
                let mut dot = Paint::default();
                dot.set_anti_alias(true);
                dot.set_color(Color::from_rgb(37, 99, 235));
                canvas.draw_circle((cx, cy), (rad * 0.52).max(1.5), &dot);
            }
        }
        FormControl::TextInput { text, .. } | FormControl::Button { label: text } => {
            let is_ph = matches!(
                ctrl,
                FormControl::TextInput {
                    is_placeholder: true,
                    ..
                }
            );
            let is_btn = matches!(ctrl, FormControl::Button { .. });
            if !text.is_empty() && b.content_width > 0.0 && b.content_height > 0.0 {
                let cached = ctx.fonts.resolve_cached(
                    &b.style.font_family,
                    b.style.font_size,
                    b.style.font_weight,
                    b.style.font_italic,
                );
                let mut tp = Paint::default();
                tp.set_anti_alias(true);
                tp.set_color(if is_ph {
                    Color::from_rgb(118, 118, 118)
                } else {
                    b.style.color
                });
                let plain = ctx.fonts.plain_text(
                    text,
                    &b.style.font_family,
                    b.style.font_size,
                    b.style.font_weight,
                    b.style.font_italic,
                );
                let tw = plain.width;
                let tx = if is_btn {
                    b.content_x + ((b.content_width - tw) * 0.5).max(0.0)
                } else {
                    b.content_x
                };
                let ty = b.content_y + (b.content_height + cached.ascent - cached.descent) * 0.5;
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(b.content_x, b.content_y, b.content_width, b.content_height),
                    ClipOp::Intersect,
                    false,
                );
                plain.draw(canvas, ctx.fonts, &b.style.font_family, Point::new(tx, ty), &tp);
                canvas.restore();
            }
        }
        FormControl::Select { selected_text } => {
            let chev_space = 16.0f32;
            let text_w = (b.content_width - chev_space).max(0.0);
            if !selected_text.is_empty() && text_w > 0.0 && b.content_height > 0.0 {
                let cached = ctx.fonts.resolve_cached(
                    &b.style.font_family,
                    b.style.font_size,
                    b.style.font_weight,
                    b.style.font_italic,
                );
                let mut tp = Paint::default();
                tp.set_anti_alias(true);
                tp.set_color(b.style.color);
                let ty = b.content_y + (b.content_height + cached.ascent - cached.descent) * 0.5;
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(b.content_x, b.content_y, text_w, b.content_height),
                    ClipOp::Intersect,
                    false,
                );
                ctx.fonts
                    .plain_text(
                        selected_text,
                        &b.style.font_family,
                        b.style.font_size,
                        b.style.font_weight,
                        b.style.font_italic,
                    )
                    .draw(
                        canvas,
                        ctx.fonts,
                        &b.style.font_family,
                        Point::new(b.content_x, ty),
                        &tp,
                    );
                canvas.restore();
            }
            // Draw crisp downward chevron on the right side.
            let cx = rect.right - 9.0;
            let cy = rect.top + rect.height() * 0.5;
            let mut pb = PathBuilder::new();
            pb.move_to((cx - 3.5, cy - 2.0));
            pb.line_to((cx + 3.5, cy - 2.0));
            pb.line_to((cx, cy + 2.5));
            pb.close();
            let mut cp = Paint::default();
            cp.set_anti_alias(true);
            cp.set_color(Color::from_rgb(75, 85, 99));
            canvas.draw_path(&pb.detach(), &cp);
        }
        FormControl::Textarea {
            text,
            is_placeholder,
        } => {
            if !text.is_empty() && b.content_width > 0.0 && b.content_height > 0.0 {
                let cached = ctx.fonts.resolve_cached(
                    &b.style.font_family,
                    b.style.font_size,
                    b.style.font_weight,
                    b.style.font_italic,
                );
                let mut tp = Paint::default();
                tp.set_anti_alias(true);
                tp.set_color(if *is_placeholder {
                    Color::from_rgb(118, 118, 118)
                } else {
                    b.style.color
                });
                let lh = b.style.line_height.max(cached.ascent + cached.descent);
                canvas.save();
                canvas.clip_rect(
                    Rect::from_xywh(b.content_x, b.content_y, b.content_width, b.content_height),
                    ClipOp::Intersect,
                    false,
                );
                let mut ly = b.content_y + cached.ascent;
                for line in text.lines() {
                    ctx.fonts
                        .plain_text(
                            line,
                            &b.style.font_family,
                            b.style.font_size,
                            b.style.font_weight,
                            b.style.font_italic,
                        )
                        .draw(
                            canvas,
                            ctx.fonts,
                            &b.style.font_family,
                            Point::new(b.content_x, ly),
                            &tp,
                        );
                    ly += lh;
                    if ly - cached.ascent > b.content_y + b.content_height {
                        break;
                    }
                }
                canvas.restore();
            }
        }
        FormControl::Progress { value, max } => {
            let ratio = if *max > 0.0 {
                (*value / *max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let radius = (rect.height() * 0.5).min(6.0);
            let track_rr = RRect::new_rect_xy(rect, radius, radius);
            let mut bg = Paint::default();
            bg.set_anti_alias(true);
            bg.set_color(Color::from_rgb(229, 231, 235));
            canvas.draw_rrect(track_rr, &bg);

            if ratio > 0.0 {
                let fill_r = Rect::from_xywh(rect.left, rect.top, rect.width() * ratio, rect.height());
                let mut fg = Paint::default();
                fg.set_anti_alias(true);
                fg.set_color(Color::from_rgb(37, 99, 235));
                canvas.save();
                canvas.clip_rrect(track_rr, ClipOp::Intersect, true);
                canvas.draw_rect(fill_r, &fg);
                canvas.restore();
            }

            let mut brd = Paint::default();
            brd.set_anti_alias(true);
            brd.set_style(PaintStyle::Stroke);
            brd.set_stroke_width(0.75);
            brd.set_color(Color::from_rgb(203, 213, 225));
            canvas.draw_rrect(track_rr, &brd);
        }
        FormControl::Meter {
            value,
            min,
            max,
            low,
            high,
            optimum,
        } => {
            let span = (*max - *min).max(1e-6);
            let ratio = ((*value - *min) / span).clamp(0.0, 1.0);
            let lo = low.unwrap_or(*min).clamp(*min, *max);
            let hi = high.unwrap_or(*max).clamp(lo, *max);
            let opt = optimum.unwrap_or((*min + *max) * 0.5).clamp(*min, *max);
            let bar_color = if opt < lo {
                if *value <= lo {
                    Color::from_rgb(22, 163, 74)
                } else if *value <= hi {
                    Color::from_rgb(217, 119, 6)
                } else {
                    Color::from_rgb(220, 38, 38)
                }
            } else if opt > hi {
                if *value >= hi {
                    Color::from_rgb(22, 163, 74)
                } else if *value >= lo {
                    Color::from_rgb(217, 119, 6)
                } else {
                    Color::from_rgb(220, 38, 38)
                }
            } else if *value >= lo && *value <= hi {
                Color::from_rgb(22, 163, 74)
            } else {
                Color::from_rgb(217, 119, 6)
            };

            let radius = (rect.height() * 0.5).min(6.0);
            let track_rr = RRect::new_rect_xy(rect, radius, radius);
            let mut bg = Paint::default();
            bg.set_anti_alias(true);
            bg.set_color(Color::from_rgb(229, 231, 235));
            canvas.draw_rrect(track_rr, &bg);

            if ratio > 0.0 {
                let fill_r = Rect::from_xywh(rect.left, rect.top, rect.width() * ratio, rect.height());
                let mut fg = Paint::default();
                fg.set_anti_alias(true);
                fg.set_color(bar_color);
                canvas.save();
                canvas.clip_rrect(track_rr, ClipOp::Intersect, true);
                canvas.draw_rect(fill_r, &fg);
                canvas.restore();
            }

            let mut brd = Paint::default();
            brd.set_anti_alias(true);
            brd.set_style(PaintStyle::Stroke);
            brd.set_stroke_width(0.75);
            brd.set_color(Color::from_rgb(203, 213, 225));
            canvas.draw_rrect(track_rr, &brd);
        }
    }
}

fn make_border_paint(side: BorderSide, current_color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Stroke);
    paint.set_color(side.resolved_color(current_color));
    paint.set_stroke_width(side.width);
    match side.style {
        BorderStyle::Dashed => {
            let dash = (side.width * 3.0).max(4.0);
            if let Some(pe) = PathEffect::dash(&[dash, dash * 0.75], 0.0) {
                paint.set_path_effect(pe);
            }
        }
        BorderStyle::Dotted => {
            let dot = side.width.max(1.5);
            if let Some(pe) = PathEffect::dash(&[dot, dot * 1.5], 0.0) {
                paint.set_path_effect(pe);
            }
        }
        _ => {}
    }
    paint
}

#[allow(clippy::too_many_arguments)]
fn draw_border_line(
    canvas: &Canvas,
    side: BorderSide,
    current_color: Color,
    p0: Point,
    p1: Point,
    inward_dx: f32,
    inward_dy: f32,
) {
    if side.width <= 0.0
        || side.style == BorderStyle::None
        || side.resolved_color(current_color).a() == 0
    {
        return;
    }
    if side.style == BorderStyle::Double && side.width >= 3.0 {
        let line_w = (side.width / 3.0).max(1.0);
        let shift = (side.width - line_w) * 0.5;
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_style(PaintStyle::Stroke);
        paint.set_color(side.resolved_color(current_color));
        paint.set_stroke_width(line_w);
        for sgn in [-1.0f32, 1.0f32] {
            let dx = inward_dx * shift * sgn;
            let dy = inward_dy * shift * sgn;
            canvas.draw_line(
                Point::new(p0.x + dx, p0.y + dy),
                Point::new(p1.x + dx, p1.y + dy),
                &paint,
            );
        }
        return;
    }
    let paint = make_border_paint(side, current_color);
    canvas.draw_line(p0, p1, &paint);
}

fn resolve_gradient_stops(stops: &[GradientStop]) -> (Vec<Color>, Vec<f32>) {
    let n = stops.len();
    let colors: Vec<Color> = stops.iter().map(|s| s.color).collect();
    let mut positions: Vec<f32> = Vec::with_capacity(n);
    for (i, s) in stops.iter().enumerate() {
        let pos = s
            .position
            .unwrap_or_else(|| if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 });
        positions.push(pos.clamp(0.0, 1.0));
    }
    (colors, positions)
}

fn build_linear_gradient_shader(grad: &LinearGradient, rect: Rect) -> Option<Shader> {
    if grad.stops.len() < 2 {
        return None;
    }
    // CSS angle: 0deg = bottom->top, 90deg = left->right, 180deg = top->bottom.
    let rad = (grad.angle_deg - 90.0).to_radians();
    let dx = rad.cos();
    let dy = rad.sin();
    let cx = rect.left + rect.width() * 0.5;
    let cy = rect.top + rect.height() * 0.5;
    let half_len = (rect.width() * dx.abs() + rect.height() * dy.abs()) * 0.5;
    let p0 = Point::new(cx - dx * half_len, cy - dy * half_len);
    let p1 = Point::new(cx + dx * half_len, cy + dy * half_len);

    let (colors, positions) = resolve_gradient_stops(&grad.stops);

    Shader::linear_gradient(
        (p0, p1),
        colors.as_slice(),
        Some(positions.as_slice()),
        TileMode::Clamp,
        None,
        None,
    )
}

#[inline(never)]
fn build_radial_gradient_shader(grad: &RadialGradient, rect: Rect) -> Option<Shader> {
    if grad.stops.len() < 2 {
        return None;
    }
    let w = rect.width().max(0.0);
    let h = rect.height().max(0.0);
    let resolve_axis = |len: Length, total: f32| -> f32 {
        match len {
            Length::Px(px) => px,
            Length::Percent(p) => total * (p / 100.0),
            Length::Calc { px, pct } => total * (pct / 100.0) + px,
            Length::Auto => total * 0.5,
        }
    };
    let cx = rect.left + resolve_axis(grad.center_x, w);
    let cy = rect.top + resolve_axis(grad.center_y, h);

    let dx_min = (cx - rect.left).abs().min((rect.right - cx).abs());
    let dx_max = (cx - rect.left).abs().max((rect.right - cx).abs());
    let dy_min = (cy - rect.top).abs().min((rect.bottom - cy).abs());
    let dy_max = (cy - rect.top).abs().max((rect.bottom - cy).abs());

    let (rx, ry) = match (grad.shape, grad.size) {
        (RadialShape::Circle, RadialSize::ClosestSide) => {
            let r = dx_min.min(dy_min);
            (r, r)
        }
        (RadialShape::Circle, RadialSize::FarthestSide) => {
            let r = dx_max.max(dy_max);
            (r, r)
        }
        (RadialShape::Circle, RadialSize::ClosestCorner) => {
            let r = dx_min.hypot(dy_min);
            (r, r)
        }
        (RadialShape::Circle, RadialSize::FarthestCorner) => {
            let r = dx_max.hypot(dy_max);
            (r, r)
        }
        (RadialShape::Circle, RadialSize::Explicit(r, _)) => (r, r),
        (RadialShape::Ellipse, RadialSize::ClosestSide) => (dx_min, dy_min),
        (RadialShape::Ellipse, RadialSize::FarthestSide) => (dx_max, dy_max),
        (RadialShape::Ellipse, RadialSize::ClosestCorner) => {
            (dx_min * std::f32::consts::SQRT_2, dy_min * std::f32::consts::SQRT_2)
        }
        (RadialShape::Ellipse, RadialSize::FarthestCorner) => {
            (dx_max * std::f32::consts::SQRT_2, dy_max * std::f32::consts::SQRT_2)
        }
        (RadialShape::Ellipse, RadialSize::Explicit(rx, ry)) => (rx, ry.unwrap_or(rx)),
    };

    let rx = rx.max(0.001);
    let ry = ry.max(0.001);
    let (colors, positions) = resolve_gradient_stops(&grad.stops);

    if (rx - ry).abs() < 0.01 {
        Shader::radial_gradient(
            Point::new(cx, cy),
            rx,
            colors.as_slice(),
            Some(positions.as_slice()),
            TileMode::Clamp,
            None,
            None,
        )
    } else {
        let mut mat = Matrix::scale((rx, ry));
        mat.post_translate((cx, cy));
        Shader::radial_gradient(
            Point::new(0.0, 0.0),
            1.0,
            colors.as_slice(),
            Some(positions.as_slice()),
            TileMode::Clamp,
            None,
            Some(&mat),
        )
    }
}

#[inline(never)]
fn draw_background_media(
    canvas: &Canvas,
    media: &DecodedMedia,
    rect: Rect,
    clip_rrect: Option<RRect>,
    style: &ComputedStyle,
    ctx: &PaintContext<'_>,
) {
    let box_w = rect.width();
    let box_h = rect.height();
    if box_w <= 0.0 || box_h <= 0.0 {
        return;
    }

    let (raw_w, raw_h) = match media {
        DecodedMedia::Raster(img) => (img.natural_width, img.natural_height),
        DecodedMedia::Svg(svg) => svg.intrinsic_size(),
    };
    let nat_w = if raw_w > 0.0 { raw_w } else { box_w };
    let nat_h = if raw_h > 0.0 { raw_h } else { box_h };

    let (draw_w, draw_h) = match style.background_size {
        BackgroundSize::Auto => (nat_w, nat_h),
        BackgroundSize::Cover => {
            let scale = (box_w / nat_w).max(box_h / nat_h);
            (nat_w * scale, nat_h * scale)
        }
        BackgroundSize::Contain => {
            let scale = (box_w / nat_w).min(box_h / nat_h);
            (nat_w * scale, nat_h * scale)
        }
        BackgroundSize::Explicit(lw, lh) => {
            let w_opt = lw.resolve_px(box_w);
            let h_opt = lh.resolve_px(box_h);
            match (w_opt, h_opt) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, w * (nat_h / nat_w)),
                (None, Some(h)) => (h * (nat_w / nat_h), h),
                (None, None) => (nat_w, nat_h),
            }
        }
    };
    let draw_w = draw_w.max(0.5);
    let draw_h = draw_h.max(0.5);

    let offset_x = style.background_position.x.resolve_px(box_w - draw_w).unwrap_or(0.0);
    let offset_y = style.background_position.y.resolve_px(box_h - draw_h).unwrap_or(0.0);
    let origin_x = rect.left + offset_x;
    let origin_y = rect.top + offset_y;

    canvas.save();
    if let Some(rr) = clip_rrect {
        canvas.clip_rrect(rr, ClipOp::Intersect, true);
    } else {
        canvas.clip_rect(rect, ClipOp::Intersect, false);
    }

    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    let draw_tile = |canvas: &Canvas, tx: f32, ty: f32| {
        let dst = Rect::from_xywh(tx, ty, draw_w, draw_h);
        match media {
            DecodedMedia::Raster(img) => {
                draw_raster_image(
                    canvas,
                    &img.image,
                    img.natural_width,
                    img.natural_height,
                    dst,
                    &paint,
                    ctx.max_image_dpi,
                    ctx.render_scale,
                );
            }
            DecodedMedia::Svg(svg) => {
                crate::svg::render_svg_with_images(
                    canvas,
                    svg,
                    dst,
                    style.color,
                    ctx.fonts,
                    Some(ctx.images),
                );
            }
        }
    };

    let (rep_x, rep_y) = match style.background_repeat {
        BackgroundRepeat::NoRepeat => (false, false),
        BackgroundRepeat::RepeatX => (true, false),
        BackgroundRepeat::RepeatY => (false, true),
        BackgroundRepeat::Repeat => (true, true),
    };

    if !rep_x && !rep_y {
        draw_tile(canvas, origin_x, origin_y);
    } else {
        let start_x = if rep_x {
            let mut sx = origin_x;
            if sx > rect.left {
                let steps = ((sx - rect.left) / draw_w).ceil();
                sx -= steps * draw_w;
            }
            sx
        } else {
            origin_x
        };
        let start_y = if rep_y {
            let mut sy = origin_y;
            if sy > rect.top {
                let steps = ((sy - rect.top) / draw_h).ceil();
                sy -= steps * draw_h;
            }
            sy
        } else {
            origin_y
        };

        let mut tiles_drawn = 0usize;
        let max_tiles = 512usize;
        let mut y = start_y;
        loop {
            let mut x = start_x;
            loop {
                if x + draw_w > rect.left && x < rect.right && y + draw_h > rect.top && y < rect.bottom
                {
                    draw_tile(canvas, x, y);
                    tiles_drawn += 1;
                    if tiles_drawn >= max_tiles {
                        break;
                    }
                }
                if !rep_x {
                    break;
                }
                x += draw_w;
                if x >= rect.right {
                    break;
                }
            }
            if !rep_y || tiles_drawn >= max_tiles {
                break;
            }
            y += draw_h;
            if y >= rect.bottom {
                break;
            }
        }
    }

    canvas.restore();
}

fn compute_object_fit_rect(
    x: f32,
    y: f32,
    box_w: f32,
    box_h: f32,
    nat_w: f32,
    nat_h: f32,
    fit: ObjectFit,
) -> Rect {
    if nat_w <= 0.0 || nat_h <= 0.0 || fit == ObjectFit::Fill {
        return Rect::from_xywh(x, y, box_w, box_h);
    }
    let scale = match fit {
        ObjectFit::Contain => (box_w / nat_w).min(box_h / nat_h),
        ObjectFit::Cover => (box_w / nat_w).max(box_h / nat_h),
        ObjectFit::ScaleDown => (box_w / nat_w).min(box_h / nat_h).min(1.0),
        ObjectFit::Fill | ObjectFit::None => 1.0,
    };
    let w = nat_w * scale;
    let h = nat_h * scale;
    Rect::from_xywh(x + (box_w - w) * 0.5, y + (box_h - h) * 0.5, w, h)
}

struct StaticHeaderFooterVars<'a> {
    date: &'a str,
    title: &'a str,
    url: &'a str,
    total_pages: &'a str,
}

enum PreparedMarginTemplate {
    Static(LaidOutBox, f32),
    StaticPicture(Picture),
    Dynamic(StyledNode),
}

/// Injects static template variables (`date`, `title`, `url`, `totalPages`) into the parsed DOM
/// and inserts placeholder text nodes for any `.pageNumber` elements.
/// Returns `(has_page_num, has_total_pages)`.
fn inject_static_template_vars(
    node: &mut DomNode,
    vars: &StaticHeaderFooterVars<'_>,
) -> (bool, bool) {
    if let DomNodeKind::Element(el) = &node.kind {
        if el.has_class("pageNumber") {
            node.children = vec![DomNode {
                kind: DomNodeKind::Text(String::new()),
                children: Vec::new(),
            }];
            return (true, false);
        }
        let is_total_pages = el.has_class("totalPages");
        let replacement = if is_total_pages {
            Some(vars.total_pages)
        } else if el.has_class("title") {
            Some(vars.title)
        } else if el.has_class("url") {
            Some(vars.url)
        } else if el.has_class("date") {
            Some(vars.date)
        } else {
            None
        };
        if let Some(val) = replacement {
            node.children = vec![DomNode {
                kind: DomNodeKind::Text(val.to_string()),
                children: Vec::new(),
            }];
            return (false, is_total_pages);
        }
    }
    let mut has_page_num = false;
    let mut has_total_pages = false;
    for ch in &mut node.children {
        let (pn, tp) = inject_static_template_vars(ch, vars);
        has_page_num |= pn;
        has_total_pages |= tp;
    }
    (has_page_num, has_total_pages)
}

fn update_page_number_in_styled(sn: &mut StyledNode, page_num: &str) {
    if let DomNodeKind::Element(el) = &sn.node.kind {
        if el.has_class("pageNumber") {
            if let Some(first) = sn.children.first_mut() {
                if let DomNodeKind::Text(ref mut t) = first.node.kind {
                    t.clear();
                    t.push_str(page_num);
                }
            }
            return;
        }
    }
    for ch in &mut sn.children {
        update_page_number_in_styled(ch, page_num);
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_margin_template(
    template_html: &str,
    vars: &StaticHeaderFooterVars<'_>,
    width: f32,
    height: f32,
    fonts: &FontRegistry,
    images: &HashMap<String, String>,
    image_cache: &mut ImageCache,
    print_background: bool,
    multi_page: bool,
    max_image_dpi: Option<f32>,
    pdfua: bool,
) -> PreparedMarginTemplate {
    let mut parsed = parse_html(template_html);
    let (has_page_num, has_total_pages) = inject_static_template_vars(&mut parsed.body, vars);

    // Chromium print header/footer templates default to ~10px sans-serif and border-box sizing.
    let mut sheets = vec![
        "* { box-sizing: border-box; } body { margin: 0; padding: 0; font-size: 10px; line-height: 1.2; color: #000000; }"
            .to_string(),
    ];
    sheets.extend(parsed.styles);

    let ctx = StyleContext {
        media_type: "print".to_string(),
        media_features: Vec::new(),
        viewport_width_px: width,
        viewport_height_px: height,
    };
    let styled = compute_styles_owned_with_html(
        parsed.body,
        parsed.html_element.as_ref(),
        &sheets,
        &ctx,
    );

    if has_page_num {
        PreparedMarginTemplate::Dynamic(styled.root)
    } else {
        let mut layout_out = compute_layout_with_cache(
            &styled.root,
            width,
            height,
            fonts,
            images,
            "",
            false,
            image_cache,
        );
        finalize_paint_tree(&mut layout_out.root);
        if multi_page && !has_total_pages {
            let v_offset = ((height - layout_out.total_height) * 0.5).max(0.0);
            let bounds = Rect::from_xywh(0.0, 0.0, width.max(1.0), height.max(1.0));
            let mut recorder = PictureRecorder::new();
            let rec_canvas = recorder.begin_recording(bounds, false);
            rec_canvas.translate((0.0, v_offset));
            let paint_ctx = PaintContext {
                fonts,
                images,
                print_background,
                tagged: false,
                slice_top: 0.0,
                slice_bottom: height,
                max_image_dpi,
                render_scale: 1.0,
                active_node_id: Cell::new(None),
                ua: None,
                pdfua,
            };
            paint_box(
                rec_canvas,
                &layout_out.root,
                &paint_ctx,
                true,
                pdf::node_id::NOTHING,
                false,
                false,
            );
            if let Some(pic) = recorder.finish_recording_as_picture(None) {
                return PreparedMarginTemplate::StaticPicture(pic);
            }
        }
        PreparedMarginTemplate::Static(layout_out.root, layout_out.total_height)
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_prepared_margin_template(
    canvas: &Canvas,
    prepared: &mut PreparedMarginTemplate,
    page_num: &str,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    fonts: &FontRegistry,
    images: &HashMap<String, String>,
    image_cache: &mut ImageCache,
    print_background: bool,
    max_image_dpi: Option<f32>,
    pdfua: bool,
) {
    canvas.save();
    canvas.clip_rect(Rect::from_xywh(x, y, width, height), ClipOp::Intersect, false);

    match prepared {
        PreparedMarginTemplate::StaticPicture(pic) => {
            let mat = Matrix::translate((x, y));
            canvas.draw_picture(pic, Some(&mat), None);
        }
        PreparedMarginTemplate::Static(root, total_height) => {
            let paint_ctx = PaintContext {
                fonts,
                images,
                print_background,
                tagged: false,
                slice_top: 0.0,
                slice_bottom: height,
                max_image_dpi,
                render_scale: 1.0,
                active_node_id: Cell::new(None),
                ua: None,
                pdfua,
            };
            let v_offset = ((height - *total_height) * 0.5).max(0.0);
            canvas.translate((x, y + v_offset));
            paint_box(canvas, root, &paint_ctx, true, pdf::node_id::NOTHING, false, false);
        }
        PreparedMarginTemplate::Dynamic(styled_root) => {
            let paint_ctx = PaintContext {
                fonts,
                images,
                print_background,
                tagged: false,
                slice_top: 0.0,
                slice_bottom: height,
                max_image_dpi,
                render_scale: 1.0,
                active_node_id: Cell::new(None),
                ua: None,
                pdfua,
            };
            update_page_number_in_styled(styled_root, page_num);
            let mut layout_out = compute_layout_with_cache(
                styled_root,
                width,
                height,
                fonts,
                images,
                "",
                false,
                image_cache,
            );
            finalize_paint_tree(&mut layout_out.root);
            let v_offset = ((height - layout_out.total_height) * 0.5).max(0.0);
            canvas.translate((x, y + v_offset));
            paint_box(
                canvas,
                &layout_out.root,
                &paint_ctx,
                true,
                pdf::node_id::NOTHING,
                false,
                false,
            );
        }
    }

    canvas.restore();
}

/// Whether a box paints anything of its own inside the page slice. A box that ends where the slice
/// starts, as before a forced page break, is left out: viewers draw the edge it shares with the
/// page clip as a line at the top of the next page.
fn paints_into_slice(b: &LaidOutBox, ctx: &PaintContext) -> bool {
    const EPS: f32 = 0.01;
    b.self_max_y > ctx.slice_top + EPS && b.self_min_y < ctx.slice_bottom - EPS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::PdfMetadataInput;

    #[test]
    fn object_fit_places_the_image_like_browsers() {
        // `(fit, natural size, expected size)` in a box of 80 x 40 at (10, 20).
        let cases = [
            (ObjectFit::Fill, (30.0, 30.0), (80.0, 40.0)),
            (ObjectFit::Contain, (20.0, 20.0), (40.0, 40.0)),
            (ObjectFit::Cover, (20.0, 20.0), (80.0, 80.0)),
            (ObjectFit::None, (30.0, 30.0), (30.0, 30.0)),
            (ObjectFit::None, (200.0, 100.0), (200.0, 100.0)),
            (ObjectFit::ScaleDown, (30.0, 30.0), (30.0, 30.0)),
            (ObjectFit::ScaleDown, (100.0, 100.0), (40.0, 40.0)),
        ];
        for (fit, (nat_w, nat_h), (w, h)) in cases {
            let r = compute_object_fit_rect(10.0, 20.0, 80.0, 40.0, nat_w, nat_h, fit);
            assert_eq!((r.width(), r.height()), (w, h), "{fit:?}");
            assert_eq!((r.center_x(), r.center_y()), (50.0, 40.0), "{fit:?}");
        }
    }

    #[test]
    fn boxes_that_end_at_a_page_break_are_not_painted_on_the_next_page() {
        let html = r#"<div style="height:20px;background:#000"></div><p style="margin:0">x</p>"#;
        let doc = crate::html::parse_html(html);
        let styled = crate::css::compute_styles(
            &doc.body,
            &["body { margin: 0 }".to_string()],
            &crate::css::StyleContext {
                media_type: "print".to_string(),
                media_features: Vec::new(),
                viewport_width_px: 400.0,
                viewport_height_px: 400.0,
            },
        );
        let fonts = FontRegistry::new();
        let images = HashMap::new();
        let mut out = crate::layout::compute_layout(&styled.root, 400.0, &fonts, &images, "en");
        finalize_paint_tree(&mut out.root);
        let block = &out.root.children[0];
        let ctx = |top: f32, bottom: f32| PaintContext {
            fonts: &fonts,
            images: &images,
            print_background: true,
            tagged: false,
            slice_top: top,
            slice_bottom: bottom,
            max_image_dpi: None,
            render_scale: 1.0,
            active_node_id: Cell::new(None),
            ua: None,
            pdfua: false,
        };
        assert!(paints_into_slice(block, &ctx(0.0, 20.0)));
        assert!(paints_into_slice(block, &ctx(19.0, 40.0)));
        assert!(!paints_into_slice(block, &ctx(20.0, 40.0)));
        assert!(!paints_into_slice(block, &ctx(-30.0, 0.0)));
    }

    #[test]
    fn extended_metadata_populates_pdf_info_fields() {
        let req = RenderRequest {
            html: "<html><head><title>HTML Fallback Title</title></head><body><h1>Doc</h1></body></html>"
                .to_string(),
            metadata: Some(PdfMetadataInput {
                title: Some("Quarterly Financial Report".to_string()),
                author: Some("Jane Doe".to_string()),
                subject: Some("Q4 Earnings Summary".to_string()),
                keywords: Some("finance, earnings, q4".to_string()),
                creator: Some("Acme Billing Engine".to_string()),
                pdfa: Some(PdfALevel::None),
                pdfua: None,
            }),
            ..RenderRequest::default()
        };
        let bytes = render_document(&req).expect("render should succeed");
        assert!(bytes.starts_with(b"%PDF-"));
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("Quarterly Financial Report"), "missing custom title");
        assert!(raw.contains("Jane Doe"), "missing author");
        assert!(raw.contains("Q4 Earnings Summary"), "missing subject");
        assert!(raw.contains("finance, earnings, q4"), "missing keywords");
        assert!(raw.contains("Acme Billing Engine"), "missing custom creator");
    }

    #[test]
    fn metadata_defaults_creator_and_falls_back_to_html_title() {
        let req = RenderRequest {
            html: "<html><head><title>Fallback HTML Title</title></head><body><p>Hello</p></body></html>"
                .to_string(),
            ..RenderRequest::default()
        };
        let bytes = render_document(&req).expect("render should succeed");
        assert!(bytes.starts_with(b"%PDF-"));
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("Fallback HTML Title"), "missing HTML fallback title");
        assert!(raw.contains("@pdfs/lambda-pdf"), "missing default creator");
    }

    #[test]
    fn pdfa_flag_emits_xmp_pdfa_metadata() {
        let req = RenderRequest {
            html: "<html><head><title>Archival Invoice</title></head><body><p>PDF/A-2b test</p></body></html>"
                .to_string(),
            metadata: Some(PdfMetadataInput {
                title: Some("Archival Invoice".to_string()),
                author: Some("Archive Bot".to_string()),
                pdfa: Some(PdfALevel::PdfA2b),
                ..PdfMetadataInput::default()
            }),
            ..RenderRequest::default()
        };
        let bytes = render_document(&req).expect("PDF/A render should succeed");
        assert!(bytes.starts_with(b"%PDF-"));
        let raw = String::from_utf8_lossy(&bytes);
        assert!(
            raw.contains("pdfaid:part") || raw.contains("OutputIntents"),
            "expected PDF/A XMP metadata or output intent in PDF bytes"
        );
    }

    #[test]
    fn multipage_picture_reuse_renders_thead_fixed_and_static_header() {
        let mut rows = String::new();
        for i in 1..=60 {
            rows.push_str(&format!(
                "<tr><td>Row {i}</td><td>Description for item {i}</td><td>${i}.00</td></tr>"
            ));
        }
        let html = format!(
            r#"<!doctype html>
            <html>
              <head>
                <style>
                  body {{ font-family: sans-serif; font-size: 12px; }}
                  .stamp {{ position: fixed; top: 8px; right: 8px; font-weight: bold; }}
                  table {{ width: 100%; border-collapse: collapse; }}
                  th, td {{ border: 1px solid #ccc; padding: 6px; }}
                </style>
              </head>
              <body>
                <div class="stamp">CONFIDENTIAL</div>
                <table>
                  <thead><tr><th>Item</th><th>Details</th><th>Amount</th></tr></thead>
                  <tbody>{rows}</tbody>
                </table>
              </body>
            </html>"#
        );

        let req = RenderRequest {
            html,
            width_px: 794.0,
            height_px: 600.0,
            margin_top_px: 40.0,
            margin_bottom_px: 40.0,
            margin_left_px: 24.0,
            margin_right_px: 24.0,
            print_background: true,
            display_header_footer: true,
            header_template: r#"<div style="font-size:9px;padding:4px 16px;">STATIC CORP HEADER</div>"#.to_string(),
            footer_template: r#"<div style="font-size:9px;padding:4px 16px;">Page <span class="pageNumber"></span> / <span class="totalPages"></span></div>"#.to_string(),
            ..RenderRequest::default()
        };

        let bytes = render_document(&req).expect("multi-page picture reuse render should succeed");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.len() > 2000, "expected substantial multi-page PDF");
        let raw = String::from_utf8_lossy(&bytes);
        let page_count = raw.matches("/Type /Page\n").count() + raw.matches("/Type /Page ").count();
        assert!(page_count >= 2, "expected >= 2 pages, got {page_count}");
    }

    #[test]
    fn outline_structure_element_headers_emits_heading_titles() {
        let req = RenderRequest {
            html: r#"<div><h1>Chapter 1</h1><h2>Section 1.1</h2><p>Body paragraph</p></div>"#
                .to_string(),
            tagged: true,
            outline: true,
            ..RenderRequest::default()
        };
        let bytes = render_document(&req).expect("outline render should succeed");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("/Outlines"), "missing /Outlines dictionary");
        assert!(
            raw.contains("(Chapter 1)"),
            "expected heading title 'Chapter 1' in PDF outline"
        );
        assert!(
            raw.contains("(Section 1.1)"),
            "expected heading title 'Section 1.1' in PDF outline"
        );
        assert!(
            !raw.contains("/Title (P)"),
            "paragraph tag names should not appear as outline titles"
        );
    }

    #[test]
    fn dangerous_link_schemes_and_nul_bytes_are_filtered() {
        assert_eq!(
            sanitize_link_href("https://example.com/docs"),
            Some(SanitizedLink::Uri("https://example.com/docs"))
        );
        assert_eq!(
            sanitize_link_href("HTTP://example.com"),
            Some(SanitizedLink::Uri("HTTP://example.com"))
        );
        assert_eq!(
            sanitize_link_href("mailto:support@example.com"),
            Some(SanitizedLink::Uri("mailto:support@example.com"))
        );
        assert_eq!(
            sanitize_link_href("tel:+15551234567"),
            Some(SanitizedLink::Uri("tel:+15551234567"))
        );
        assert_eq!(
            sanitize_link_href("#section-2"),
            Some(SanitizedLink::Destination("section-2"))
        );

        assert_eq!(sanitize_link_href("javascript:alert(1)"), None);
        assert_eq!(sanitize_link_href("JaVaScRiPt:alert(1)"), None);
        assert_eq!(sanitize_link_href("file:///etc/passwd"), None);
        assert_eq!(sanitize_link_href("data:text/html,<script>alert(1)</script>"), None);
        assert_eq!(sanitize_link_href("vbscript:msgbox(1)"), None);
        assert_eq!(sanitize_link_href("https://example.com/\0evil"), None);
        assert_eq!(sanitize_link_href("#bad\0anchor"), None);

        let req = RenderRequest {
            html: r#"<html><body>
                <p><a href="javascript:alert(1)">XSS</a></p>
                <p><a href="file:///etc/passwd">Local</a></p>
                <p><a href="data:text/html,hi">Data</a></p>
                <p><a href="vbscript:evil">VB</a></p>
                <p><a href="https://safe.example.com/ok">Safe</a></p>
            </body></html>"#
                .to_string(),
            ..RenderRequest::default()
        };
        let bytes = render_document(&req).expect("render should succeed");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("https://safe.example.com/ok"), "safe URI must be preserved");
        assert!(!raw.contains("javascript:alert"), "javascript: URI must be stripped");
        assert!(!raw.contains("file:///etc/passwd"), "file: URI must be stripped");
        assert!(!raw.contains("vbscript:evil"), "vbscript: URI must be stripped");
    }

    #[test]
    fn pdfua_accessibility_tags_and_true_form_xobject_dedup() {
        // 1. PDF/UA-1 test
        let ua_req = RenderRequest {
            html: r#"<html lang="en"><body>
                <h1>Accessible Report</h1>
                <p lang="fr">Bonjour le monde</p>
                <ul><li>First item</li><li>Second item</li></ul>
                <table>
                    <tr><th colspan="2">Summary</th></tr>
                    <tr><td rowspan="2">A</td><td>B</td></tr>
                    <tr><td>C</td></tr>
                </table>
                <svg width="40" height="40" viewBox="0 0 40 40"><title>Red Box</title><rect width="40" height="40" fill="red"/></svg>
                <img alt="" src="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><rect width='10' height='10'/></svg>"/>
                <hr/>
            </body></html>"#
                .to_string(),
            metadata: Some(PdfMetadataInput {
                pdfua: Some(true),
                ..Default::default()
            }),
            ..RenderRequest::default()
        };
        let ua_bytes = render_document(&ua_req).expect("PDF/UA render should succeed");
        let ua_raw = String::from_utf8_lossy(&ua_bytes);
        assert!(ua_raw.contains("pdfuaid:part>1<"), "missing pdfuaid:part");
        assert!(ua_raw.contains("/DisplayDocTitle true"), "missing DisplayDocTitle");
        assert!(ua_raw.contains("/Tabs /S"), "missing /Tabs /S");
        assert!(ua_raw.contains("/S /Lbl"), "missing /Lbl list label");
        assert!(ua_raw.contains("/S /LBody"), "missing /LBody list body");
        assert!(
            ua_raw.contains("/ColSpan 2"),
            "missing /ColSpan 2; StructElem objects:\n{}",
            ua_raw
                .split("endobj")
                .filter(|s| s.contains("/StructElem"))
                .collect::<Vec<_>>()
                .join("\n---")
        );
        assert!(ua_raw.contains("/RowSpan 2"), "missing /RowSpan 2");
        assert!(ua_raw.contains("/BBox ["), "missing Figure /BBox");
        assert!(ua_raw.contains("/Lang (fr)"), "missing per-element /Lang (fr)");
        assert!(ua_raw.contains("/Alt (Red Box)"), "missing SVG <title> /Alt fallback");

        // 2. Multi-page static header + position:fixed emits genuine /Subtype /Form XObjects
        let mut rows = String::new();
        for i in 1..=60 {
            rows.push_str(&format!("<p style=\"height:40px;\">Line {i}</p>"));
        }
        let form_req = RenderRequest {
            html: format!(
                "<html><body><div style=\"position:fixed;top:0;right:0;font-size:10px;\">WATERMARK</div>{rows}</body></html>"
            ),
            display_header_footer: true,
            header_template: "<div style=\"font-size:9px;\">SHARED FORM HEADER</div>".to_string(),
            footer_template: "<div style=\"font-size:9px;\">Page <span class=\"pageNumber\"></span></div>".to_string(),
            margin_top_px: 48.0,
            margin_bottom_px: 48.0,
            ..RenderRequest::default()
        };
        let form_bytes = render_document(&form_req).expect("multi-page form render should succeed");
        let form_raw = String::from_utf8_lossy(&form_bytes);
        assert!(form_raw.contains("/Subtype /Form"), "expected genuine /Subtype /Form XObject");
        assert!(form_raw.contains("/Fm0 "), "expected /Fm0 Form XObject reference");
    }

    /// The padding of `<a>` around a `<mark>` stays transparent, and the yellow of the mark only
    /// covers its own text.
    #[test]
    fn outer_inline_padding_is_not_painted_with_the_inner_background() {
        let html = r#"<p><a style="padding:0 20px"><mark style="background:#ff0">x</mark></a></p>"#;
        let ctx = StyleContext {
            media_type: "print".to_string(),
            media_features: Vec::new(),
            viewport_width_px: 200.0,
            viewport_height_px: 100.0,
        };
        let doc = parse_html(html);
        let css = "body { margin: 0; font-size: 16px; } p { margin: 0; }".to_string();
        let styled = crate::css::compute_styles(&doc.body, &[css], &ctx);
        let fonts = FontRegistry::new();
        let layout = compute_layout_with_cache(
            &styled.root,
            200.0,
            100.0,
            &fonts,
            &HashMap::new(),
            "en",
            false,
            &mut ImageCache::new(),
        );
        fn first_line(b: &LaidOutBox) -> Option<&LaidOutLine> {
            match &b.content {
                BoxContent::InlineText(il) if !il.lines.is_empty() => Some(&il.lines[0]),
                _ => b.children.iter().find_map(first_line),
            }
        }
        let line = first_line(&layout.root).expect("a line of text");
        let mark = line.runs.iter().find(|r| r.text == "x").expect("the run of the mark");
        let text_w = mark.width - mark.inline_pad.left - mark.inline_pad.right;
        assert!(mark.inline_pad.left >= 20.0 && mark.inline_pad.right >= 20.0);

        let mut surface = surfaces::raster_n32_premul((200, 40)).unwrap();
        surface.canvas().clear(Color::WHITE);
        let images = HashMap::new();
        let paint_ctx = PaintContext {
            fonts: &fonts,
            images: &images,
            print_background: true,
            tagged: false,
            slice_top: 0.0,
            slice_bottom: 100.0,
            max_image_dpi: None,
            render_scale: 1.0,
            active_node_id: Cell::new(None),
            ua: None,
            pdfua: false,
        };
        paint_inline_line(surface.canvas(), 0.0, 0.0, line, &paint_ctx, 0, false);
        let info = skia_safe::ImageInfo::new(
            (200, 1),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Premul,
            None,
        );
        let mut row = vec![0u8; 200 * 4];
        // A row above the glyph, inside the background.
        let y = (line.baseline - mark.ascent * 0.8) as i32;
        assert!(surface.read_pixels(&info, &mut row, 200 * 4, (0, y)));
        let is_yellow = |p: &[u8]| p[0] > 200 && p[1] > 200 && p[2] < 80;
        let yellow: Vec<usize> =
            row.chunks(4).enumerate().filter(|(_, p)| is_yellow(p)).map(|(i, _)| i).collect();
        let (first, last) = (yellow[0] as f32, *yellow.last().unwrap() as f32);
        assert!((first - (mark.x + 20.0)).abs() <= 1.5, "yellow starts at {first}");
        assert!((last + 1.0 - first - text_w).abs() <= 2.0, "yellow is {} wide", last + 1.0 - first);
    }
}
