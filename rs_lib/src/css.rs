use std::collections::HashMap;
use skia_safe::Color;

use crate::html::{DomNode, DomNodeKind, ElementData};
use crate::request::MediaFeatureInput;

const MAX_VAR_DEPTH: usize = 16;
const MAX_CALC_DEPTH: usize = 32;
const DEFAULT_ROOT_FONT_SIZE: f32 = 16.0;

// ---------------------------------------------------------------------------
// Public style types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    Table,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    ListItem,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Auto,
    Px(f32),
    Percent(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxSizing {
    ContentBox,
    BorderBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderSide {
    pub width: f32,
    pub style: BorderStyle,
    pub color: Color,
}

impl Default for BorderSide {
    fn default() -> Self {
        Self {
            width: 0.0,
            style: BorderStyle::None,
            color: Color::BLACK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeSizes {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeLengths {
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
}

impl Default for EdgeLengths {
    fn default() -> Self {
        Self {
            top: Length::Px(0.0),
            right: Length::Px(0.0),
            bottom: Length::Px(0.0),
            left: Length::Px(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexWrap {
    NoWrap,
    Wrap,
    WrapReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignItems {
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JustifyContent {
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
    Super,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    Visible,
    Hidden,
    Clip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakValue {
    Auto,
    Always,
    Avoid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectFit {
    Fill,
    Contain,
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyleType {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderCollapse {
    Separate,
    Collapse,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub color: Color,
    pub position: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    pub angle_deg: f32,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotate_deg: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate_deg: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GridTrack {
    Px(f32),
    Fr(f32),
    Percent(f32),
    Auto,
    MinMax(Box<GridTrack>, Box<GridTrack>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub box_sizing: BoxSizing,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub margin: EdgeLengths,
    pub padding: EdgeSizes,
    pub border_top: BorderSide,
    pub border_right: BorderSide,
    pub border_bottom: BorderSide,
    pub border_left: BorderSide,
    pub border_radius: [f32; 4],
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
    pub z_index: i32,
    pub opacity: f32,
    pub visibility_hidden: bool,
    pub overflow: Overflow,
    pub background_color: Option<Color>,
    pub background_gradient: Option<LinearGradient>,
    pub background_image_url: Option<String>,
    pub box_shadows: Vec<BoxShadow>,
    pub transform: Option<Transform2D>,
    pub print_color_adjust_exact: bool,
    pub color: Color,
    pub font_family: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_italic: bool,
    pub line_height: f32,
    pub text_align: TextAlign,
    pub text_underline: bool,
    pub text_line_through: bool,
    pub text_transform: TextTransform,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub white_space: WhiteSpace,
    pub vertical_align: VerticalAlign,
    pub list_style_type: ListStyleType,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub align_self: Option<AlignItems>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Length,
    pub row_gap: f32,
    pub column_gap: f32,
    pub grid_template_columns: Vec<GridTrack>,
    pub grid_template_rows: Vec<GridTrack>,
    pub grid_column_span: u16,
    pub grid_row_span: u16,
    pub border_collapse: BorderCollapse,
    pub border_spacing: f32,
    pub object_fit: ObjectFit,
    pub break_before: BreakValue,
    pub break_after: BreakValue,
    pub break_inside: BreakValue,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: Display::Inline,
            position: Position::Static,
            box_sizing: BoxSizing::ContentBox,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            margin: EdgeLengths::default(),
            padding: EdgeSizes::default(),
            border_top: BorderSide::default(),
            border_right: BorderSide::default(),
            border_bottom: BorderSide::default(),
            border_left: BorderSide::default(),
            border_radius: [0.0; 4],
            top: Length::Auto,
            right: Length::Auto,
            bottom: Length::Auto,
            left: Length::Auto,
            z_index: 0,
            opacity: 1.0,
            visibility_hidden: false,
            overflow: Overflow::Visible,
            background_color: None,
            background_gradient: None,
            background_image_url: None,
            box_shadows: Vec::new(),
            transform: None,
            print_color_adjust_exact: false,
            color: Color::BLACK,
            font_family: vec!["sans-serif".to_string()],
            font_size: DEFAULT_ROOT_FONT_SIZE,
            font_weight: 400,
            font_italic: false,
            line_height: DEFAULT_ROOT_FONT_SIZE * 1.2,
            text_align: TextAlign::Left,
            text_underline: false,
            text_line_through: false,
            text_transform: TextTransform::None,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            white_space: WhiteSpace::Normal,
            vertical_align: VerticalAlign::Baseline,
            list_style_type: ListStyleType::Disc,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            align_self: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            row_gap: 0.0,
            column_gap: 0.0,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_column_span: 1,
            grid_row_span: 1,
            border_collapse: BorderCollapse::Separate,
            border_spacing: 2.0,
            object_fit: ObjectFit::Fill,
            break_before: BreakValue::Auto,
            break_after: BreakValue::Auto,
            break_inside: BreakValue::Auto,
        }
    }
}

impl ComputedStyle {
    fn inherit_from(parent: &ComputedStyle) -> Self {
        Self {
            color: parent.color,
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_italic: parent.font_italic,
            line_height: parent.line_height,
            text_align: parent.text_align,
            text_underline: parent.text_underline,
            text_line_through: parent.text_line_through,
            text_transform: parent.text_transform,
            letter_spacing: parent.letter_spacing,
            word_spacing: parent.word_spacing,
            white_space: parent.white_space,
            list_style_type: parent.list_style_type,
            visibility_hidden: parent.visibility_hidden,
            border_collapse: parent.border_collapse,
            border_spacing: parent.border_spacing,
            print_color_adjust_exact: parent.print_color_adjust_exact,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageRule {
    pub width_px: Option<f32>,
    pub height_px: Option<f32>,
    pub landscape: Option<bool>,
    pub margin_top: Option<f32>,
    pub margin_right: Option<f32>,
    pub margin_bottom: Option<f32>,
    pub margin_left: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceRule {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub data_base64: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyledNode {
    pub node: DomNode,
    pub style: ComputedStyle,
    pub children: Vec<StyledNode>,
}

#[derive(Debug, Clone)]
pub struct StyleContext {
    pub media_type: String,
    pub media_features: Vec<MediaFeatureInput>,
    pub viewport_width_px: f32,
    pub viewport_height_px: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyleOutput {
    pub root: StyledNode,
    pub page_rule: PageRule,
    pub font_faces: Vec<FontFaceRule>,
}

// ---------------------------------------------------------------------------
// Internal AST & Cascade types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Specificity(u8, u16, u16, u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    Ua = 0,
    Presentational = 1,
    Author = 2,
}

#[derive(Debug, Clone)]
struct Declaration {
    name: String,
    value: String,
    important: bool,
}

#[derive(Debug, Clone)]
struct StyleRule {
    selectors: Vec<Selector>,
    declarations: Vec<Declaration>,
    origin: Origin,
    order: usize,
}

#[derive(Debug, Clone)]
struct Selector {
    parts: Vec<(Option<Combinator>, CompoundSelector)>,
    specificity: Specificity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
    AdjacentSibling,
    GeneralSibling,
}

#[derive(Debug, Clone, Default)]
struct CompoundSelector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<AttrSelector>,
    pseudos: Vec<PseudoSelector>,
}

#[derive(Debug, Clone)]
struct AttrSelector {
    name: String,
    op: Option<AttrOp>,
    value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrOp {
    Eq,
    Prefix,
    Suffix,
    Contains,
    DashMatch,
    WordMatch,
}

#[derive(Debug, Clone)]
enum PseudoSelector {
    Root,
    FirstChild,
    LastChild,
    NthChild(i32, i32), // (a, b) for an + b
    Not(Box<CompoundSelector>),
    Unsupported,
}

struct AncestorEntry<'a> {
    element: &'a ElementData,
    siblings: &'a [DomNode],
    child_index: usize,
}

#[derive(Debug, Clone, Copy)]
enum LineHeightHint {
    Ratio(f32),
    AbsolutePx(f32),
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn compute_styles(body: &DomNode, stylesheets: &[String], ctx: &StyleContext) -> StyleOutput {
    let mut rules = Vec::new();
    let mut order = 0usize;

    // 1. User-agent stylesheet.
    let mut ua_page = PageRule::default();
    let mut ua_fonts = Vec::new();
    parse_stylesheet(UA_CSS, Origin::Ua, ctx, &mut order, &mut rules, &mut ua_page, &mut ua_fonts);

    // 2. Author stylesheets.
    let mut page_rule = PageRule::default();
    let mut font_faces = Vec::new();
    for sheet in stylesheets {
        parse_stylesheet(
            sheet,
            Origin::Author,
            ctx,
            &mut order,
            &mut rules,
            &mut page_rule,
            &mut font_faces,
        );
    }

    // 3. Build styled tree recursively.
    let root_style = ComputedStyle::default();
    let root_vars = HashMap::new();
    let root_lh = LineHeightHint::Ratio(1.2);
    let top_slice = std::slice::from_ref(body);
    let root = style_node(
        body,
        top_slice,
        0,
        &[],
        &root_style,
        root_lh,
        &root_vars,
        DEFAULT_ROOT_FONT_SIZE,
        &rules,
        ctx,
        &mut order,
    );

    StyleOutput {
        root,
        page_rule,
        font_faces,
    }
}

const UA_CSS: &str = r#"
html, body, div, section, article, header, footer, main, nav, aside,
figure, figcaption, blockquote, pre, hr, ul, ol, li, dl, dt, dd,
h1, h2, h3, h4, h5, h6, p, form, fieldset, address {
    display: block;
}
head, title, meta, link, style, script, noscript, template {
    display: none;
}
body {
    margin: 8px;
}
h1 { font-size: 32px; font-weight: bold; margin: 21.44px 0; }
h2 { font-size: 24px; font-weight: bold; margin: 19.92px 0; }
h3 { font-size: 18.72px; font-weight: bold; margin: 18.72px 0; }
h4 { font-size: 16px; font-weight: bold; margin: 21.28px 0; }
h5 { font-size: 13.28px; font-weight: bold; margin: 22.18px 0; }
h6 { font-size: 10.72px; font-weight: bold; margin: 24.98px 0; }
p { margin: 16px 0; }
blockquote { margin: 16px 40px; }
ul { list-style-type: disc; margin: 16px 0; padding-left: 40px; }
ol { list-style-type: decimal; margin: 16px 0; padding-left: 40px; }
li { display: list-item; }
b, strong { font-weight: bold; }
i, em { font-style: italic; }
u { text-decoration: underline; }
s, del { text-decoration: line-through; }
code, kbd, samp { font-family: monospace; }
pre { font-family: monospace; white-space: pre; margin: 16px 0; }
small { font-size: 0.8333em; }
sup { vertical-align: super; font-size: 0.8333em; }
sub { vertical-align: sub; font-size: 0.8333em; }
mark { background-color: yellow; color: black; }
a { color: #0000ee; text-decoration: underline; }
hr { border-top: 1px solid #ccc; margin: 8px 0; }
table { display: table; border-collapse: separate; border-spacing: 2px; }
thead { display: table-header-group; vertical-align: middle; }
tbody { display: table-row-group; vertical-align: middle; }
tfoot { display: table-footer-group; vertical-align: middle; }
tr { display: table-row; vertical-align: middle; }
th, td { display: table-cell; vertical-align: middle; padding: 1px; }
th { font-weight: bold; text-align: center; }
span, img, br { display: inline; }
"#;

// ---------------------------------------------------------------------------
// Recursive tree styling
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn style_node(
    node: &DomNode,
    siblings: &[DomNode],
    child_index: usize,
    ancestors: &[AncestorEntry<'_>],
    parent_style: &ComputedStyle,
    parent_lh: LineHeightHint,
    parent_vars: &HashMap<String, String>,
    root_font_size: f32,
    rules: &[StyleRule],
    ctx: &StyleContext,
    order: &mut usize,
) -> StyledNode {
    let el = match &node.kind {
        DomNodeKind::Text(_) => {
            let mut style = ComputedStyle::inherit_from(parent_style);
            style.display = Display::Inline;
            return StyledNode {
                node: DomNode {
                    kind: node.kind.clone(),
                    children: Vec::new(),
                },
                style,
                children: Vec::new(),
            };
        }
        DomNodeKind::Element(el) => el,
    };

    // Collect matched declarations with cascade priority key.
    // Key: (important, origin_or_inline, specificity, source_order)
    // Presentational HTML attrs have origin=1, UA=0, Author=2, Inline=3 (encoded via specificity.0 = 1).
    let mut matched: Vec<((bool, u8, Specificity, usize), &str, &str)> = Vec::new();
    let inline_decls;

    for rule in rules {
        if let Some(best_spec) = rule
            .selectors
            .iter()
            .filter(|sel| selector_matches(sel, el, siblings, child_index, ancestors))
            .map(|sel| sel.specificity)
            .max()
        {
            for decl in &rule.declarations {
                matched.push((
                    (decl.important, rule.origin as u8, best_spec, rule.order),
                    decl.name.as_str(),
                    decl.value.as_str(),
                ));
            }
        }
    }

    // HTML presentational attributes (lowest author priority, above UA, below author CSS).
    let pres_decls = presentational_declarations(el);
    let mut pres_order = *order;
    for decl in &pres_decls {
        pres_order += 1;
        matched.push((
            (false, Origin::Presentational as u8, Specificity(0, 0, 0, 0), pres_order),
            decl.name.as_str(),
            decl.value.as_str(),
        ));
    }

    // Inline `style="..."` attribute.
    if let Some(style_attr) = el.attr("style") {
        inline_decls = parse_declarations(style_attr);
        for decl in &inline_decls {
            *order += 1;
            matched.push((
                (decl.important, Origin::Author as u8, Specificity(1, 0, 0, 0), *order),
                decl.name.as_str(),
                decl.value.as_str(),
            ));
        }
    }

    // Sort ascending so later entries override earlier ones.
    matched.sort_by_key(|(key, _, _)| *key);

    // Phase A: custom properties (--*).
    let mut vars = parent_vars.clone();
    let mut normal_decls: Vec<(&str, &str)> = Vec::with_capacity(matched.len());
    for (_, name, val) in &matched {
        if name.starts_with("--") {
            let resolved = resolve_vars(val, &vars, 0);
            vars.insert((*name).to_string(), resolved);
        } else {
            normal_decls.push((*name, *val));
        }
    }

    let mut style = ComputedStyle::inherit_from(parent_style);
    // Reset non-inherited list_style_type default if not inside list, though it inherits per CSS.
    if el.tag == "body" && ancestors.is_empty() {
        style.display = Display::Block;
    }
    let mut lh_hint = parent_lh;

    // Phase B: resolve font-size first so `em` units on this element use its own font-size.
    let mut font_size_resolved = style.font_size;
    for &(name, raw_val) in &normal_decls {
        let val = resolve_vars(raw_val, &vars, 0);
        if name == "font-size" {
            if let Some(fs) = parse_font_size(
                &val,
                parent_style.font_size,
                root_font_size,
                ctx.viewport_width_px,
                ctx.viewport_height_px,
            ) {
                font_size_resolved = fs;
            }
        } else if name == "font" {
            if let Some(fs) = extract_font_shorthand_size(
                &val,
                parent_style.font_size,
                root_font_size,
                ctx.viewport_width_px,
                ctx.viewport_height_px,
            ) {
                font_size_resolved = fs;
            }
        }
    }
    style.font_size = font_size_resolved;
    let next_root_fs = if el.tag == "html" {
        style.font_size
    } else {
        root_font_size
    };

    // Phase C: resolve `color` before other properties so `currentColor` uses this element's color.
    for &(name, raw_val) in &normal_decls {
        if name == "color" {
            let val = resolve_vars(raw_val, &vars, 0);
            let trimmed = val.trim();
            if trimmed.eq_ignore_ascii_case("inherit") {
                style.color = parent_style.color;
            } else if trimmed.eq_ignore_ascii_case("initial") {
                style.color = Color::BLACK;
            } else if let Some(c) = parse_color(trimmed, parent_style.color) {
                style.color = c;
            }
        }
    }

    // Phase D: apply all remaining declarations in cascade order.
    let vw = ctx.viewport_width_px;
    let vh = ctx.viewport_height_px;
    for &(name, raw_val) in &normal_decls {
        if name == "font-size" || name == "color" {
            continue;
        }
        let val = resolve_vars(raw_val, &vars, 0);
        apply_declaration(
            name,
            &val,
            &mut style,
            &mut lh_hint,
            parent_style,
            parent_lh,
            next_root_fs,
            vw,
            vh,
        );
    }

    // Finalize line-height from hint and element's computed font-size.
    style.line_height = match lh_hint {
        LineHeightHint::Ratio(r) => style.font_size * r,
        LineHeightHint::AbsolutePx(px) => px,
    };

    // Zero border widths whose computed style is `none`.
    finalize_border_side(&mut style.border_top);
    finalize_border_side(&mut style.border_right);
    finalize_border_side(&mut style.border_bottom);
    finalize_border_side(&mut style.border_left);

    // Recurse into children.
    let mut next_ancestors = Vec::with_capacity(ancestors.len() + 1);
    next_ancestors.extend(ancestors.iter().map(|a| AncestorEntry {
        element: a.element,
        siblings: a.siblings,
        child_index: a.child_index,
    }));
    next_ancestors.push(AncestorEntry {
        element: el,
        siblings,
        child_index,
    });

    let mut styled_children = Vec::with_capacity(node.children.len());
    for (idx, child) in node.children.iter().enumerate() {
        styled_children.push(style_node(
            child,
            &node.children,
            idx,
            &next_ancestors,
            &style,
            lh_hint,
            &vars,
            next_root_fs,
            rules,
            ctx,
            order,
        ));
    }

    StyledNode {
        node: DomNode {
            kind: node.kind.clone(),
            children: Vec::new(),
        },
        style,
        children: styled_children,
    }
}

fn finalize_border_side(side: &mut BorderSide) {
    if side.style == BorderStyle::None {
        side.width = 0.0;
    }
}

fn presentational_declarations(el: &ElementData) -> Vec<Declaration> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Declaration>, name: &str, value: String| {
        out.push(Declaration {
            name: name.to_string(),
            value,
            important: false,
        });
    };

    if let Some(bg) = el.attr("bgcolor") {
        let t = bg.trim();
        if !t.is_empty() {
            push(&mut out, "background-color", t.to_string());
        }
    }
    if let Some(align) = el.attr("align") {
        let t = align.trim().to_ascii_lowercase();
        if matches!(t.as_str(), "left" | "center" | "right" | "justify") {
            push(&mut out, "text-align", t);
        }
    }
    if let Some(valign) = el.attr("valign") {
        let t = valign.trim().to_ascii_lowercase();
        if matches!(t.as_str(), "top" | "middle" | "bottom" | "baseline") {
            push(&mut out, "vertical-align", t);
        }
    }
    if let Some(w) = el.attr("width") {
        let t = w.trim();
        if !t.is_empty() {
            let val = if t.bytes().all(|b| b.is_ascii_digit()) {
                format!("{t}px")
            } else {
                t.to_string()
            };
            push(&mut out, "width", val);
        }
    }
    if let Some(h) = el.attr("height") {
        let t = h.trim();
        if !t.is_empty() {
            let val = if t.bytes().all(|b| b.is_ascii_digit()) {
                format!("{t}px")
            } else {
                t.to_string()
            };
            push(&mut out, "height", val);
        }
    }
    if el.tag == "table" {
        if let Some(b) = el.attr("border") {
            if let Ok(n) = b.trim().parse::<f32>() {
                if n > 0.0 {
                    push(&mut out, "border", format!("{n}px solid #808080"));
                }
            }
        }
        if let Some(cs) = el.attr("cellspacing") {
            let t = cs.trim();
            if let Ok(n) = t.parse::<f32>() {
                push(&mut out, "border-spacing", format!("{n}px"));
            }
        }
    }
    if matches!(el.tag.as_str(), "td" | "th") {
        if let Some(cs) = el.attr("colspan") {
            if let Ok(n) = cs.trim().parse::<u16>() {
                if n > 0 {
                    push(&mut out, "grid-column", format!("span {n}"));
                }
            }
        }
        if let Some(rs) = el.attr("rowspan") {
            if let Ok(n) = rs.trim().parse::<u16>() {
                if n > 0 {
                    push(&mut out, "grid-row", format!("span {n}"));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Stylesheet parsing (comments, @media, @page, @font-face, rules)
// ---------------------------------------------------------------------------

fn strip_css_comments(input: &str) -> String {
    if !input.contains("/*") {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut quote: Option<u8> = None;

    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&input[i..i + ch_len]);
            if b == b'\\' && i + 1 < len {
                let next_len = input[i + 1..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&input[i + 1..i + 1 + next_len]);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += ch_len;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&input[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn parse_stylesheet(
    input: &str,
    origin: Origin,
    ctx: &StyleContext,
    order: &mut usize,
    out_rules: &mut Vec<StyleRule>,
    page_rule: &mut PageRule,
    font_faces: &mut Vec<FontFaceRule>,
) {
    let cleaned = strip_css_comments(input);
    parse_css_block(&cleaned, origin, ctx, order, out_rules, page_rule, font_faces);
}

fn parse_css_block(
    input: &str,
    origin: Origin,
    ctx: &StyleContext,
    order: &mut usize,
    out_rules: &mut Vec<StyleRule>,
    page_rule: &mut PageRule,
    font_faces: &mut Vec<FontFaceRule>,
) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // Skip whitespace.
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }

        // At-rule
        if bytes[i] == b'@' {
            let header_start = i + 1;
            let mut quote: Option<u8> = None;
            let mut j = header_start;
            while j < len {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == b'\\' && j + 1 < len {
                        j += 2;
                        continue;
                    }
                    if b == q {
                        quote = None;
                    }
                    j += 1;
                    continue;
                }
                match b {
                    b'"' | b'\'' => {
                        quote = Some(b);
                        j += 1;
                    }
                    b'{' | b';' => break,
                    _ => j += 1,
                }
            }
            if j >= len {
                break;
            }
            let header = input[header_start..j].trim();
            if bytes[j] == b';' {
                i = j + 1;
                continue;
            }
            let (block, next_i) = read_balanced_braces(input, j);
            i = next_i;

            let (at_name, at_args) = split_at_header(header);
            if at_name.eq_ignore_ascii_case("media") {
                if eval_media_query_list(at_args, ctx) {
                    parse_css_block(block, origin, ctx, order, out_rules, page_rule, font_faces);
                }
            } else if at_name.eq_ignore_ascii_case("page") {
                apply_page_rule(block, page_rule, ctx);
            } else if at_name.eq_ignore_ascii_case("font-face") {
                if let Some(ff) = parse_font_face(block) {
                    font_faces.push(ff);
                }
            } else if at_name.eq_ignore_ascii_case("supports") {
                parse_css_block(block, origin, ctx, order, out_rules, page_rule, font_faces);
            }
            continue;
        }

        // Regular rule: selector list { declarations }
        let sel_start = i;
        let mut quote: Option<u8> = None;
        let mut j = sel_start;
        while j < len {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == b'\\' && j + 1 < len {
                    j += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
                j += 1;
                continue;
            }
            match b {
                b'"' | b'\'' => {
                    quote = Some(b);
                    j += 1;
                }
                b'{' => break,
                _ => j += 1,
            }
        }
        if j >= len {
            break;
        }
        let sel_str = input[sel_start..j].trim();
        let (decl_str, next_i) = read_balanced_braces(input, j);
        i = next_i;

        let selectors = parse_selector_list(sel_str);
        if selectors.is_empty() {
            continue;
        }
        let declarations = parse_declarations(decl_str);
        if declarations.is_empty() {
            continue;
        }
        *order += 1;
        out_rules.push(StyleRule {
            selectors,
            declarations,
            origin,
            order: *order,
        });
    }
}

fn split_at_header(header: &str) -> (&str, &str) {
    let idx = header
        .find(|c: char| c.is_ascii_whitespace() || c == '(')
        .unwrap_or(header.len());
    (header[..idx].trim(), header[idx..].trim())
}

fn read_balanced_braces(input: &str, open_idx: usize) -> (&str, usize) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    if open_idx >= len || bytes[open_idx] != b'{' {
        return ("", open_idx);
    }
    let mut depth = 1usize;
    let mut quote: Option<u8> = None;
    let mut i = open_idx + 1;

    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < len {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return (&input[open_idx + 1..i], i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (&input[open_idx + 1..], len)
}

fn parse_declarations(input: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for raw_decl in split_top_level(input, b';') {
        let trimmed = raw_decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(colon_idx) = trimmed.find(':') else {
            continue;
        };
        let raw_name = trimmed[..colon_idx].trim();
        let raw_val = trimmed[colon_idx + 1..].trim();
        if raw_name.is_empty() || raw_val.is_empty() {
            continue;
        }
        let name = if raw_name.starts_with("--") {
            raw_name.to_string()
        } else {
            raw_name.to_ascii_lowercase()
        };
        let (value, important) = strip_important(raw_val);
        out.push(Declaration {
            name,
            value: value.to_string(),
            important,
        });
    }
    out
}

fn strip_important(val: &str) -> (&str, bool) {
    let trimmed = val.trim_end();
    if let Some(bang_idx) = trimmed.rfind('!') {
        let after = trimmed[bang_idx + 1..].trim();
        if after.eq_ignore_ascii_case("important") {
            return (trimmed[..bang_idx].trim_end(), true);
        }
    }
    (trimmed, false)
}

// ---------------------------------------------------------------------------
// @media evaluation
// ---------------------------------------------------------------------------

fn eval_media_query_list(query: &str, ctx: &StyleContext) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    split_top_level(trimmed, b',')
        .iter()
        .any(|q| eval_single_media_query(q.trim(), ctx))
}

fn eval_single_media_query(query: &str, ctx: &StyleContext) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut negated = false;
    let mut rest = query;

    let first_tok = rest.split_ascii_whitespace().next().unwrap_or("");
    if first_tok.eq_ignore_ascii_case("not") {
        negated = true;
        rest = rest[first_tok.len()..].trim_start();
    } else if first_tok.eq_ignore_ascii_case("only") {
        rest = rest[first_tok.len()..].trim_start();
    }

    // Split on top-level `and` clauses (keeping parenthesized expressions intact).
    let mut result = true;
    for clause in split_media_and(rest) {
        let c = clause.trim();
        if c.is_empty() {
            continue;
        }
        if c.starts_with('(') && c.ends_with(')') {
            if !eval_media_feature(&c[1..c.len() - 1], ctx) {
                result = false;
                break;
            }
        } else {
            let media = c.to_ascii_lowercase();
            let active = ctx.media_type.to_ascii_lowercase();
            let matches_type = media == "all" || media == active;
            if !matches_type {
                result = false;
                break;
            }
        }
    }

    if negated {
        !result
    } else {
        result
    }
}

fn split_media_and(input: &str) -> Vec<&str> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut parts = Vec::new();
    let mut paren = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;

    while i < len {
        match bytes[i] {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            _ if paren == 0 && i + 3 <= len && bytes[i..i + 3].eq_ignore_ascii_case(b"and") => {
                let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b')';
                let next_ok =
                    i + 3 == len || bytes[i + 3].is_ascii_whitespace() || bytes[i + 3] == b'(';
                if prev_ok && next_ok {
                    parts.push(&input[start..i]);
                    start = i + 3;
                    i += 3;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&input[start..]);
    parts
}

fn eval_media_feature(expr: &str, ctx: &StyleContext) -> bool {
    let trimmed = expr.trim();
    let Some(colon) = trimmed.find(':') else {
        let name = trimmed.to_ascii_lowercase();
        return ctx
            .media_features
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&name));
    };
    let name = trimmed[..colon].trim().to_ascii_lowercase();
    let val = trimmed[colon + 1..].trim();

    match name.as_str() {
        "min-width" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| ctx.viewport_width_px + 0.01 >= px),
        "max-width" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| ctx.viewport_width_px - 0.01 <= px),
        "min-height" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| ctx.viewport_height_px + 0.01 >= px),
        "max-height" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| ctx.viewport_height_px - 0.01 <= px),
        "orientation" => {
            if val.eq_ignore_ascii_case("landscape") {
                ctx.viewport_width_px > ctx.viewport_height_px
            } else if val.eq_ignore_ascii_case("portrait") {
                ctx.viewport_height_px >= ctx.viewport_width_px
            } else {
                false
            }
        }
        "prefers-color-scheme" => ctx
            .media_features
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case("prefers-color-scheme"))
            .map_or(val.eq_ignore_ascii_case("light"), |f| {
                f.value.eq_ignore_ascii_case(val)
            }),
        "prefers-reduced-motion" => ctx
            .media_features
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case("prefers-reduced-motion"))
            .map_or(val.eq_ignore_ascii_case("no-preference"), |f| {
                f.value.eq_ignore_ascii_case(val)
            }),
        other => ctx
            .media_features
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(other))
            .map_or(false, |f| f.value.eq_ignore_ascii_case(val)),
    }
}

// ---------------------------------------------------------------------------
// @page and @font-face
// ---------------------------------------------------------------------------

fn apply_page_rule(block: &str, page: &mut PageRule, ctx: &StyleContext) {
    for decl in parse_declarations(block) {
        let val = decl.value.trim();
        match decl.name.as_str() {
            "size" => {
                let tokens: Vec<&str> = val.split_ascii_whitespace().collect();
                let mut orient: Option<bool> = None;
                let mut dims: Option<(f32, f32)> = None;
                let mut lengths: Vec<f32> = Vec::new();

                for tok in tokens {
                    if tok.eq_ignore_ascii_case("landscape") {
                        orient = Some(true);
                    } else if tok.eq_ignore_ascii_case("portrait") {
                        orient = Some(false);
                    } else if tok.eq_ignore_ascii_case("auto") {
                        // leave unset
                    } else if let Some(paper) = named_paper_size_px(tok) {
                        dims = Some(paper);
                    } else if let Some(px) = parse_length_px(
                        tok,
                        DEFAULT_ROOT_FONT_SIZE,
                        DEFAULT_ROOT_FONT_SIZE,
                        ctx.viewport_width_px,
                        ctx.viewport_height_px,
                    ) {
                        lengths.push(px);
                    }
                }

                if let Some(land) = orient {
                    page.landscape = Some(land);
                }
                if let Some((mut w, mut h)) = dims {
                    if orient == Some(true) && w < h {
                        std::mem::swap(&mut w, &mut h);
                    } else if orient == Some(false) && w > h {
                        std::mem::swap(&mut w, &mut h);
                    }
                    page.width_px = Some(w);
                    page.height_px = Some(h);
                } else if lengths.len() == 1 {
                    page.width_px = Some(lengths[0]);
                    page.height_px = Some(lengths[0]);
                } else if lengths.len() >= 2 {
                    page.width_px = Some(lengths[0]);
                    page.height_px = Some(lengths[1]);
                }
            }
            "margin" => {
                let vals = parse_4_edge_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
                if let Some([t, r, b, l]) = vals {
                    page.margin_top = Some(t);
                    page.margin_right = Some(r);
                    page.margin_bottom = Some(b);
                    page.margin_left = Some(l);
                }
            }
            "margin-top" => {
                page.margin_top = parse_length_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
            }
            "margin-right" => {
                page.margin_right = parse_length_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
            }
            "margin-bottom" => {
                page.margin_bottom = parse_length_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
            }
            "margin-left" => {
                page.margin_left = parse_length_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
            }
            _ => {}
        }
    }
}

fn named_paper_size_px(name: &str) -> Option<(f32, f32)> {
    const MM_TO_PX: f32 = 96.0 / 25.4;
    Some(match name.to_ascii_lowercase().as_str() {
        "letter" => (8.5 * 96.0, 11.0 * 96.0),
        "legal" => (8.5 * 96.0, 14.0 * 96.0),
        "tabloid" => (11.0 * 96.0, 17.0 * 96.0),
        "ledger" => (17.0 * 96.0, 11.0 * 96.0),
        "a0" => (841.0 * MM_TO_PX, 1189.0 * MM_TO_PX),
        "a1" => (594.0 * MM_TO_PX, 841.0 * MM_TO_PX),
        "a2" => (420.0 * MM_TO_PX, 594.0 * MM_TO_PX),
        "a3" => (297.0 * MM_TO_PX, 420.0 * MM_TO_PX),
        "a4" => (210.0 * MM_TO_PX, 297.0 * MM_TO_PX),
        "a5" => (148.0 * MM_TO_PX, 210.0 * MM_TO_PX),
        "a6" => (105.0 * MM_TO_PX, 148.0 * MM_TO_PX),
        _ => return None,
    })
}

fn parse_font_face(block: &str) -> Option<FontFaceRule> {
    let mut family = String::new();
    let mut weight = 400u16;
    let mut italic = false;
    let mut data_base64 = None;

    for decl in parse_declarations(block) {
        let val = decl.value.trim();
        match decl.name.as_str() {
            "font-family" => {
                family = unquote(val).to_string();
            }
            "font-weight" => {
                if let Some(w) = parse_font_weight(val, 400) {
                    weight = w;
                }
            }
            "font-style" => {
                italic = val.eq_ignore_ascii_case("italic") || val.eq_ignore_ascii_case("oblique");
            }
            "src" => {
                if let Some(b64) = extract_data_url_base64(val) {
                    data_base64 = Some(b64);
                }
            }
            _ => {}
        }
    }

    if family.is_empty() {
        return None;
    }
    Some(FontFaceRule {
        family,
        weight,
        italic,
        data_base64,
    })
}

fn extract_data_url_base64(src: &str) -> Option<String> {
    for part in split_top_level(src, b',') {
        let p = part.trim();
        if let Some(url_inner) = extract_func_arg(p, "url") {
            let unq = unquote(url_inner.trim());
            if unq
                .as_bytes()
                .get(..5)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"data:"))
            {
                if let Some(marker) = find_ascii_ci(unq, ";base64,") {
                    let b64 = unq[marker + 8..].trim();
                    if !b64.is_empty() {
                        return Some(b64.to_string());
                    }
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Selector parsing & matching
// ---------------------------------------------------------------------------

fn parse_selector_list(input: &str) -> Vec<Selector> {
    split_top_level(input, b',')
        .into_iter()
        .filter_map(|s| parse_selector(s.trim()))
        .collect()
}

fn parse_selector(input: &str) -> Option<Selector> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut parts: Vec<(Option<Combinator>, CompoundSelector)> = Vec::new();
    let mut pending_comb: Option<Combinator> = None;

    while i < len {
        // Consume whitespace and combinators.
        let mut saw_ws = false;
        while i < len && bytes[i].is_ascii_whitespace() {
            saw_ws = true;
            i += 1;
        }
        if i >= len {
            break;
        }
        if !parts.is_empty() {
            match bytes[i] {
                b'>' => {
                    pending_comb = Some(Combinator::Child);
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
                b'+' => {
                    pending_comb = Some(Combinator::AdjacentSibling);
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
                b'~' => {
                    pending_comb = Some(Combinator::GeneralSibling);
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
                _ if saw_ws => {
                    pending_comb = Some(Combinator::Descendant);
                }
                _ => {}
            }
        }
        if i >= len {
            break;
        }

        let (compound, next_i) = parse_compound_selector(input, i)?;
        if next_i == i {
            return None;
        }
        let comb = if parts.is_empty() {
            None
        } else {
            Some(pending_comb.unwrap_or(Combinator::Descendant))
        };
        parts.push((comb, compound));
        pending_comb = None;
        i = next_i;
    }

    if parts.is_empty() {
        return None;
    }

    let mut ids = 0u16;
    let mut classes = 0u16;
    let mut tags = 0u16;
    for (_, c) in &parts {
        add_compound_specificity(c, &mut ids, &mut classes, &mut tags);
    }

    Some(Selector {
        parts,
        specificity: Specificity(0, ids, classes, tags),
    })
}

fn add_compound_specificity(c: &CompoundSelector, ids: &mut u16, cls: &mut u16, tags: &mut u16) {
    if c.tag.is_some() {
        *tags = tags.saturating_add(1);
    }
    if c.id.is_some() {
        *ids = ids.saturating_add(1);
    }
    *cls = cls.saturating_add(c.classes.len() as u16);
    *cls = cls.saturating_add(c.attrs.len() as u16);
    for p in &c.pseudos {
        match p {
            PseudoSelector::Not(inner) => add_compound_specificity(inner, ids, cls, tags),
            PseudoSelector::Root
            | PseudoSelector::FirstChild
            | PseudoSelector::LastChild
            | PseudoSelector::NthChild(_, _)
            | PseudoSelector::Unsupported => {
                *cls = cls.saturating_add(1);
            }
        }
    }
}

fn parse_compound_selector(input: &str, start: usize) -> Option<(CompoundSelector, usize)> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = start;
    let mut sel = CompoundSelector::default();
    let mut matched_any = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~' | b',' | b')') {
            break;
        }
        match b {
            b'*' => {
                matched_any = true;
                i += 1;
            }
            b'.' => {
                i += 1;
                let (ident, next_i) = read_css_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                sel.classes.push(ident.to_string());
                matched_any = true;
                i = next_i;
            }
            b'#' => {
                i += 1;
                let (ident, next_i) = read_css_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                sel.id = Some(ident.to_string());
                matched_any = true;
                i = next_i;
            }
            b'[' => {
                let (attr, next_i) = parse_attr_selector(input, i)?;
                sel.attrs.push(attr);
                matched_any = true;
                i = next_i;
            }
            b':' => {
                // Skip pseudo-element `::before` etc. (mark unsupported so it doesn't falsely match).
                if i + 1 < len && bytes[i + 1] == b':' {
                    i += 2;
                    let (_, next_i) = read_css_ident(input, i);
                    i = next_i;
                    sel.pseudos.push(PseudoSelector::Unsupported);
                    matched_any = true;
                } else {
                    i += 1;
                    let (name, next_i) = read_css_ident(input, i);
                    i = next_i;
                    if i < len && bytes[i] == b'(' {
                        let (arg, after_paren) = read_balanced_parens(input, i);
                        i = after_paren;
                        let pseudo = if name.eq_ignore_ascii_case("nth-child") {
                            match parse_an_plus_b(arg) {
                                Some((a, b)) => PseudoSelector::NthChild(a, b),
                                None => PseudoSelector::Unsupported,
                            }
                        } else if name.eq_ignore_ascii_case("not") {
                            match parse_compound_selector(arg.trim(), 0) {
                                Some((inner, _)) => PseudoSelector::Not(Box::new(inner)),
                                None => PseudoSelector::Unsupported,
                            }
                        } else {
                            PseudoSelector::Unsupported
                        };
                        sel.pseudos.push(pseudo);
                    } else {
                        let pseudo = if name.eq_ignore_ascii_case("first-child") {
                            PseudoSelector::FirstChild
                        } else if name.eq_ignore_ascii_case("last-child") {
                            PseudoSelector::LastChild
                        } else if name.eq_ignore_ascii_case("root") {
                            PseudoSelector::Root
                        } else {
                            PseudoSelector::Unsupported
                        };
                        sel.pseudos.push(pseudo);
                    }
                    matched_any = true;
                }
            }
            _ => {
                let (ident, next_i) = read_css_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                sel.tag = Some(ident.to_ascii_lowercase());
                matched_any = true;
                i = next_i;
            }
        }
    }

    if matched_any {
        Some((sel, i))
    } else {
        None
    }
}

fn read_css_ident(input: &str, start: usize) -> (&str, usize) {
    let bytes = input.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80 {
            i += 1;
        } else {
            break;
        }
    }
    (&input[start..i], i)
}

fn read_balanced_parens(input: &str, open_idx: usize) -> (&str, usize) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    if open_idx >= len || bytes[open_idx] != b'(' {
        return ("", open_idx);
    }
    let mut depth = 1usize;
    let mut quote: Option<u8> = None;
    let mut i = open_idx + 1;
    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < len {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return (&input[open_idx + 1..i], i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (&input[open_idx + 1..], len)
}

fn parse_attr_selector(input: &str, start: usize) -> Option<(AttrSelector, usize)> {
    let bytes = input.as_bytes();
    let close = bytes[start + 1..].iter().position(|&b| b == b']')? + start + 1;
    let inner = input[start + 1..close].trim();
    if inner.is_empty() {
        return None;
    }

    let (name_part, rest) = if let Some(eq_idx) = inner.find('=') {
        let mut op_start = eq_idx;
        let op = if eq_idx > 0 {
            match inner.as_bytes()[eq_idx - 1] {
                b'^' => {
                    op_start -= 1;
                    AttrOp::Prefix
                }
                b'$' => {
                    op_start -= 1;
                    AttrOp::Suffix
                }
                b'*' => {
                    op_start -= 1;
                    AttrOp::Contains
                }
                b'|' => {
                    op_start -= 1;
                    AttrOp::DashMatch
                }
                b'~' => {
                    op_start -= 1;
                    AttrOp::WordMatch
                }
                _ => AttrOp::Eq,
            }
        } else {
            AttrOp::Eq
        };
        (
            inner[..op_start].trim().to_ascii_lowercase(),
            Some((op, unquote(inner[eq_idx + 1..].trim()).to_string())),
        )
    } else {
        (inner.to_ascii_lowercase(), None)
    };

    let (op, value) = match rest {
        Some((o, v)) => (Some(o), Some(v)),
        None => (None, None),
    };

    Some((
        AttrSelector {
            name: name_part,
            op,
            value,
        },
        close + 1,
    ))
}

fn parse_an_plus_b(raw: &str) -> Option<(i32, i32)> {
    let s: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if s == "odd" {
        return Some((2, 1));
    }
    if s == "even" {
        return Some((2, 0));
    }
    if let Some(n_idx) = s.find('n') {
        let a_str = &s[..n_idx];
        let a = match a_str {
            "" | "+" => 1,
            "-" => -1,
            other => other.parse::<i32>().ok()?,
        };
        let b_str = &s[n_idx + 1..];
        let b = if b_str.is_empty() {
            0
        } else {
            b_str.parse::<i32>().ok()?
        };
        Some((a, b))
    } else {
        let b = s.parse::<i32>().ok()?;
        Some((0, b))
    }
}

fn selector_matches(
    sel: &Selector,
    el: &ElementData,
    siblings: &[DomNode],
    child_index: usize,
    ancestors: &[AncestorEntry<'_>],
) -> bool {
    let mut part_idx = sel.parts.len();
    if part_idx == 0 {
        return false;
    }
    part_idx -= 1;

    if !compound_matches(&sel.parts[part_idx].1, el, siblings, child_index, ancestors.is_empty()) {
        return false;
    }

    let mut cur_anc_len = ancestors.len();
    let mut cur_siblings = siblings;
    let mut cur_child_idx = child_index;

    while part_idx > 0 {
        let comb = sel.parts[part_idx].0.unwrap_or(Combinator::Descendant);
        let prev_compound = &sel.parts[part_idx - 1].1;
        part_idx -= 1;

        match comb {
            Combinator::Child => {
                if cur_anc_len == 0 {
                    return false;
                }
                let parent = &ancestors[cur_anc_len - 1];
                if !compound_matches(
                    prev_compound,
                    parent.element,
                    parent.siblings,
                    parent.child_index,
                    cur_anc_len == 1,
                ) {
                    return false;
                }
                cur_anc_len -= 1;
                cur_siblings = parent.siblings;
                cur_child_idx = parent.child_index;
            }
            Combinator::Descendant => {
                let mut found = false;
                while cur_anc_len > 0 {
                    let parent = &ancestors[cur_anc_len - 1];
                    let is_root = cur_anc_len == 1;
                    cur_anc_len -= 1;
                    if compound_matches(
                        prev_compound,
                        parent.element,
                        parent.siblings,
                        parent.child_index,
                        is_root,
                    ) {
                        cur_siblings = parent.siblings;
                        cur_child_idx = parent.child_index;
                        found = true;
                        break;
                    }
                }
                if !found {
                    return false;
                }
            }
            Combinator::AdjacentSibling => {
                let prev = prev_element_sibling(cur_siblings, cur_child_idx);
                let Some((p_el, p_idx)) = prev else {
                    return false;
                };
                if !compound_matches(prev_compound, p_el, cur_siblings, p_idx, cur_anc_len == 0) {
                    return false;
                }
                cur_child_idx = p_idx;
            }
            Combinator::GeneralSibling => {
                let mut idx = cur_child_idx;
                let mut found = false;
                while let Some((p_el, p_idx)) = prev_element_sibling(cur_siblings, idx) {
                    if compound_matches(prev_compound, p_el, cur_siblings, p_idx, cur_anc_len == 0) {
                        cur_child_idx = p_idx;
                        found = true;
                        break;
                    }
                    idx = p_idx;
                }
                if !found {
                    return false;
                }
            }
        }
    }

    true
}

fn prev_element_sibling(siblings: &[DomNode], child_index: usize) -> Option<(&ElementData, usize)> {
    let mut i = child_index;
    while i > 0 {
        i -= 1;
        if let DomNodeKind::Element(ref el) = siblings[i].kind {
            return Some((el, i));
        }
    }
    None
}

fn element_position(siblings: &[DomNode], child_index: usize) -> (i32, i32) {
    let mut pos = 0i32;
    let mut total = 0i32;
    for (idx, n) in siblings.iter().enumerate() {
        if matches!(n.kind, DomNodeKind::Element(_)) {
            total += 1;
            if idx == child_index {
                pos = total;
            }
        }
    }
    (pos, total)
}

fn compound_matches(
    sel: &CompoundSelector,
    el: &ElementData,
    siblings: &[DomNode],
    child_index: usize,
    is_root: bool,
) -> bool {
    if let Some(ref tag) = sel.tag {
        if &el.tag != tag {
            return false;
        }
    }
    if let Some(ref id) = sel.id {
        if el.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for cls in &sel.classes {
        if !el.has_class(cls) {
            return false;
        }
    }
    for attr in &sel.attrs {
        let Some(actual) = el.attr(&attr.name) else {
            return false;
        };
        if let (Some(op), Some(expected)) = (attr.op, attr.value.as_deref()) {
            let ok = match op {
                AttrOp::Eq => actual == expected,
                AttrOp::Prefix => !expected.is_empty() && actual.starts_with(expected),
                AttrOp::Suffix => !expected.is_empty() && actual.ends_with(expected),
                AttrOp::Contains => !expected.is_empty() && actual.contains(expected),
                AttrOp::DashMatch => {
                    actual == expected
                        || (actual.starts_with(expected)
                            && actual.as_bytes().get(expected.len()) == Some(&b'-'))
                }
                AttrOp::WordMatch => actual.split_ascii_whitespace().any(|w| w == expected),
            };
            if !ok {
                return false;
            }
        }
    }
    for pseudo in &sel.pseudos {
        match pseudo {
            PseudoSelector::Root => {
                if !is_root {
                    return false;
                }
            }
            PseudoSelector::FirstChild => {
                let (pos, _) = element_position(siblings, child_index);
                if pos != 1 {
                    return false;
                }
            }
            PseudoSelector::LastChild => {
                let (pos, total) = element_position(siblings, child_index);
                if pos != total {
                    return false;
                }
            }
            PseudoSelector::NthChild(a, b) => {
                let (pos, _) = element_position(siblings, child_index);
                if pos <= 0 {
                    return false;
                }
                if *a == 0 {
                    if pos != *b {
                        return false;
                    }
                } else {
                    let diff = pos - *b;
                    if diff % *a != 0 || diff / *a < 0 {
                        return false;
                    }
                }
            }
            PseudoSelector::Not(inner) => {
                if compound_matches(inner, el, siblings, child_index, is_root) {
                    return false;
                }
            }
            PseudoSelector::Unsupported => return false,
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Custom property var() resolution
// ---------------------------------------------------------------------------

fn resolve_vars(input: &str, vars: &HashMap<String, String>, depth: usize) -> String {
    if depth >= MAX_VAR_DEPTH || !contains_ascii_ci(input, "var(") {
        return input.to_string();
    }

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if i + 4 <= len && bytes[i..i + 4].eq_ignore_ascii_case(b"var(") {
            let prev_ident = i > 0
                && (bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'-'
                    || bytes[i - 1] == b'_');
            if !prev_ident {
                let (inner, after) = read_balanced_parens(input, i + 3);
                let (name, fallback) = match inner.find(',') {
                    Some(c) => (inner[..c].trim(), Some(inner[c + 1..].trim())),
                    None => (inner.trim(), None),
                };
                if let Some(val) = vars.get(name) {
                    out.push_str(&resolve_vars(val, vars, depth + 1));
                } else if let Some(fb) = fallback {
                    out.push_str(&resolve_vars(fb, vars, depth + 1));
                }
                i = after;
                continue;
            }
        }
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&input[i..i + ch_len]);
        i += ch_len;
    }

    out
}

// ---------------------------------------------------------------------------
// Property application
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn apply_declaration(
    name: &str,
    raw_val: &str,
    style: &mut ComputedStyle,
    lh_hint: &mut LineHeightHint,
    parent: &ComputedStyle,
    parent_lh: LineHeightHint,
    root_fs: f32,
    vw: f32,
    vh: f32,
) {
    let val = raw_val.trim();
    if val.is_empty() {
        return;
    }
    let fs = style.font_size;
    let cc = style.color;

    match name {
        "display" => {
            style.display = match val.to_ascii_lowercase().as_str() {
                "block" => Display::Block,
                "inline" => Display::Inline,
                "inline-block" => Display::InlineBlock,
                "flex" => Display::Flex,
                "inline-flex" => Display::InlineFlex,
                "grid" => Display::Grid,
                "table" => Display::Table,
                "table-row-group" => Display::TableRowGroup,
                "table-header-group" => Display::TableHeaderGroup,
                "table-footer-group" => Display::TableFooterGroup,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                "list-item" => Display::ListItem,
                "none" => Display::None,
                _ => style.display,
            };
        }
        "position" => {
            style.position = match val.to_ascii_lowercase().as_str() {
                "static" => Position::Static,
                "relative" => Position::Relative,
                "absolute" | "fixed" => Position::Absolute,
                _ => style.position,
            };
        }
        "box-sizing" => {
            style.box_sizing = match val.to_ascii_lowercase().as_str() {
                "border-box" => BoxSizing::BorderBox,
                "content-box" => BoxSizing::ContentBox,
                _ => style.box_sizing,
            };
        }
        "width" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.width = l;
            }
        }
        "height" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.height = l;
            }
        }
        "min-width" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.min_width = l;
            }
        }
        "min-height" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.min_height = l;
            }
        }
        "max-width" => {
            style.max_width = if val.eq_ignore_ascii_case("none") {
                Length::Auto
            } else {
                parse_length(val, fs, root_fs, vw, vh).unwrap_or(style.max_width)
            };
        }
        "max-height" => {
            style.max_height = if val.eq_ignore_ascii_case("none") {
                Length::Auto
            } else {
                parse_length(val, fs, root_fs, vw, vh).unwrap_or(style.max_height)
            };
        }
        "top" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.top = l;
            }
        }
        "right" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.right = l;
            }
        }
        "bottom" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.bottom = l;
            }
        }
        "left" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.left = l;
            }
        }
        "inset" => {
            if let Some([t, r, b, l]) = parse_4_edge_lengths(val, fs, root_fs, vw, vh) {
                style.top = t;
                style.right = r;
                style.bottom = b;
                style.left = l;
            }
        }
        "margin" => {
            if let Some([t, r, b, l]) = parse_4_edge_lengths(val, fs, root_fs, vw, vh) {
                style.margin = EdgeLengths {
                    top: t,
                    right: r,
                    bottom: b,
                    left: l,
                };
            }
        }
        "margin-top" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.top = l;
            }
        }
        "margin-right" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.right = l;
            }
        }
        "margin-bottom" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.bottom = l;
            }
        }
        "margin-left" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.left = l;
            }
        }
        "padding" => {
            if let Some([t, r, b, l]) = parse_4_edge_px(val, fs, root_fs, vw, vh) {
                style.padding = EdgeSizes {
                    top: t.max(0.0),
                    right: r.max(0.0),
                    bottom: b.max(0.0),
                    left: l.max(0.0),
                };
            }
        }
        "padding-top" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.padding.top = px.max(0.0);
            }
        }
        "padding-right" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.padding.right = px.max(0.0);
            }
        }
        "padding-bottom" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.padding.bottom = px.max(0.0);
            }
        }
        "padding-left" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.padding.left = px.max(0.0);
            }
        }
        "border" => {
            let side = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
            style.border_top = side;
            style.border_right = side;
            style.border_bottom = side;
            style.border_left = side;
        }
        "border-top" => {
            style.border_top = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-right" => {
            style.border_right = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-bottom" => {
            style.border_bottom = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-left" => {
            style.border_left = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-width" => {
            let toks = split_top_level_ws(val);
            let widths: Vec<f32> = toks
                .iter()
                .filter_map(|t| parse_border_width(t, fs, root_fs, vw, vh))
                .collect();
            if let Some([t, r, b, l]) = expand_4(&widths) {
                style.border_top.width = t;
                style.border_right.width = r;
                style.border_bottom.width = b;
                style.border_left.width = l;
            }
        }
        "border-top-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_top.width = w;
            }
        }
        "border-right-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_right.width = w;
            }
        }
        "border-bottom-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_bottom.width = w;
            }
        }
        "border-left-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_left.width = w;
            }
        }
        "border-style" => {
            let styles: Vec<BorderStyle> = split_top_level_ws(val)
                .iter()
                .filter_map(|t| parse_border_style(t))
                .collect();
            if let Some([t, r, b, l]) = expand_4(&styles) {
                style.border_top.style = t;
                style.border_right.style = r;
                style.border_bottom.style = b;
                style.border_left.style = l;
            }
        }
        "border-top-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_top.style = s;
            }
        }
        "border-right-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_right.style = s;
            }
        }
        "border-bottom-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_bottom.style = s;
            }
        }
        "border-left-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_left.style = s;
            }
        }
        "border-color" => {
            let colors: Vec<Color> = split_top_level_ws(val)
                .iter()
                .filter_map(|t| parse_color(t, cc))
                .collect();
            if let Some([t, r, b, l]) = expand_4(&colors) {
                style.border_top.color = t;
                style.border_right.color = r;
                style.border_bottom.color = b;
                style.border_left.color = l;
            }
        }
        "border-top-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_top.color = c;
            }
        }
        "border-right-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_right.color = c;
            }
        }
        "border-bottom-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_bottom.color = c;
            }
        }
        "border-left-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_left.color = c;
            }
        }
        "border-radius" => {
            // Take horizontal radii if `/` is present.
            let part = val.split('/').next().unwrap_or(val);
            if let Some([tl, tr, br, bl]) = parse_4_edge_px(part, fs, root_fs, vw, vh) {
                style.border_radius = [tl.max(0.0), tr.max(0.0), br.max(0.0), bl.max(0.0)];
            }
        }
        "border-top-left-radius" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.border_radius[0] = px.max(0.0);
            }
        }
        "border-top-right-radius" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.border_radius[1] = px.max(0.0);
            }
        }
        "border-bottom-right-radius" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.border_radius[2] = px.max(0.0);
            }
        }
        "border-bottom-left-radius" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.border_radius[3] = px.max(0.0);
            }
        }
        "z-index" => {
            if val.eq_ignore_ascii_case("auto") {
                style.z_index = 0;
            } else if let Ok(z) = val.parse::<i32>() {
                style.z_index = z;
            }
        }
        "opacity" => {
            if let Ok(op) = val.parse::<f32>() {
                style.opacity = op.clamp(0.0, 1.0);
            }
        }
        "visibility" => {
            style.visibility_hidden = match val.to_ascii_lowercase().as_str() {
                "hidden" | "collapse" => true,
                "visible" => false,
                "inherit" => parent.visibility_hidden,
                _ => style.visibility_hidden,
            };
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            style.overflow = match val.to_ascii_lowercase().as_str() {
                "hidden" | "scroll" | "auto" => Overflow::Hidden,
                "clip" => Overflow::Clip,
                "visible" => Overflow::Visible,
                _ => style.overflow,
            };
        }
        "background" => {
            apply_background_shorthand(val, style, cc);
        }
        "background-color" => {
            if val.eq_ignore_ascii_case("transparent") {
                style.background_color = None;
            } else if let Some(c) = parse_color(val, cc) {
                style.background_color = Some(c);
            }
        }
        "background-image" => {
            if val.eq_ignore_ascii_case("none") {
                style.background_gradient = None;
                style.background_image_url = None;
            } else if let Some(g) = parse_linear_gradient(val, cc) {
                style.background_gradient = Some(g);
                style.background_image_url = None;
            } else if let Some(url) = extract_func_arg(val, "url") {
                style.background_image_url = Some(unquote(url.trim()).to_string());
                style.background_gradient = None;
            }
        }
        "box-shadow" => {
            if val.eq_ignore_ascii_case("none") {
                style.box_shadows.clear();
            } else {
                style.box_shadows = parse_box_shadows(val, fs, root_fs, vw, vh, cc);
            }
        }
        "transform" => {
            if val.eq_ignore_ascii_case("none") {
                style.transform = None;
            } else {
                style.transform = parse_transform(val, fs, root_fs, vw, vh);
            }
        }
        "print-color-adjust" | "-webkit-print-color-adjust" => {
            style.print_color_adjust_exact = val.eq_ignore_ascii_case("exact");
        }
        "font" => {
            apply_font_shorthand(val, style, lh_hint, parent.font_size, root_fs, vw, vh);
        }
        "font-family" => {
            let fams: Vec<String> = split_top_level(val, b',')
                .into_iter()
                .map(|s| unquote(s.trim()).to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !fams.is_empty() {
                style.font_family = fams;
            }
        }
        "font-weight" => {
            if val.eq_ignore_ascii_case("inherit") {
                style.font_weight = parent.font_weight;
            } else if let Some(w) = parse_font_weight(val, parent.font_weight) {
                style.font_weight = w;
            }
        }
        "font-style" => {
            style.font_italic = match val.to_ascii_lowercase().as_str() {
                "italic" | "oblique" => true,
                "normal" => false,
                "inherit" => parent.font_italic,
                _ => style.font_italic,
            };
        }
        "line-height" => {
            let low = val.to_ascii_lowercase();
            if low == "normal" {
                *lh_hint = LineHeightHint::Ratio(1.2);
            } else if low == "inherit" {
                *lh_hint = parent_lh;
            } else if let Ok(unitless) = val.parse::<f32>() {
                *lh_hint = LineHeightHint::Ratio(unitless.max(0.0));
            } else if let Some(pct_str) = val.strip_suffix('%') {
                if let Ok(p) = pct_str.trim().parse::<f32>() {
                    *lh_hint = LineHeightHint::AbsolutePx((fs * p / 100.0).max(0.0));
                }
            } else if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                *lh_hint = LineHeightHint::AbsolutePx(px.max(0.0));
            }
        }
        "text-align" => {
            style.text_align = match val.to_ascii_lowercase().as_str() {
                "left" | "start" => TextAlign::Left,
                "center" => TextAlign::Center,
                "right" | "end" => TextAlign::Right,
                "justify" => TextAlign::Justify,
                "inherit" => parent.text_align,
                _ => style.text_align,
            };
        }
        "text-decoration" | "text-decoration-line" => {
            let mut saw_none = false;
            let mut under = false;
            let mut strike = false;
            for tok in split_top_level_ws(val) {
                match tok.to_ascii_lowercase().as_str() {
                    "none" => saw_none = true,
                    "underline" => under = true,
                    "line-through" => strike = true,
                    _ => {}
                }
            }
            if saw_none {
                style.text_underline = false;
                style.text_line_through = false;
            } else if under || strike {
                style.text_underline = under;
                style.text_line_through = strike;
            }
        }
        "text-transform" => {
            style.text_transform = match val.to_ascii_lowercase().as_str() {
                "none" => TextTransform::None,
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                "inherit" => parent.text_transform,
                _ => style.text_transform,
            };
        }
        "letter-spacing" => {
            if val.eq_ignore_ascii_case("normal") {
                style.letter_spacing = 0.0;
            } else if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.letter_spacing = px;
            }
        }
        "word-spacing" => {
            if val.eq_ignore_ascii_case("normal") {
                style.word_spacing = 0.0;
            } else if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.word_spacing = px;
            }
        }
        "white-space" => {
            style.white_space = match val.to_ascii_lowercase().as_str() {
                "normal" => WhiteSpace::Normal,
                "nowrap" => WhiteSpace::NoWrap,
                "pre" => WhiteSpace::Pre,
                "pre-wrap" => WhiteSpace::PreWrap,
                "pre-line" => WhiteSpace::PreLine,
                "inherit" => parent.white_space,
                _ => style.white_space,
            };
        }
        "vertical-align" => {
            style.vertical_align = match val.to_ascii_lowercase().as_str() {
                "baseline" => VerticalAlign::Baseline,
                "top" | "text-top" => VerticalAlign::Top,
                "middle" => VerticalAlign::Middle,
                "bottom" | "text-bottom" => VerticalAlign::Bottom,
                "super" => VerticalAlign::Super,
                "sub" => VerticalAlign::Sub,
                _ => style.vertical_align,
            };
        }
        "list-style" | "list-style-type" => {
            for tok in split_top_level_ws(val) {
                match tok.to_ascii_lowercase().as_str() {
                    "none" => style.list_style_type = ListStyleType::None,
                    "disc" => style.list_style_type = ListStyleType::Disc,
                    "circle" => style.list_style_type = ListStyleType::Circle,
                    "square" => style.list_style_type = ListStyleType::Square,
                    "decimal" => style.list_style_type = ListStyleType::Decimal,
                    "lower-alpha" | "lower-latin" => {
                        style.list_style_type = ListStyleType::LowerAlpha
                    }
                    "upper-alpha" | "upper-latin" => {
                        style.list_style_type = ListStyleType::UpperAlpha
                    }
                    "lower-roman" => style.list_style_type = ListStyleType::LowerRoman,
                    "upper-roman" => style.list_style_type = ListStyleType::UpperRoman,
                    _ => {}
                }
            }
        }
        "flex-direction" => {
            style.flex_direction = match val.to_ascii_lowercase().as_str() {
                "row" => FlexDirection::Row,
                "row-reverse" => FlexDirection::RowReverse,
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                _ => style.flex_direction,
            };
        }
        "flex-wrap" => {
            style.flex_wrap = match val.to_ascii_lowercase().as_str() {
                "nowrap" => FlexWrap::NoWrap,
                "wrap" => FlexWrap::Wrap,
                "wrap-reverse" => FlexWrap::WrapReverse,
                _ => style.flex_wrap,
            };
        }
        "justify-content" => {
            style.justify_content = match val.to_ascii_lowercase().as_str() {
                "flex-start" | "start" | "left" => JustifyContent::FlexStart,
                "flex-end" | "end" | "right" => JustifyContent::FlexEnd,
                "center" => JustifyContent::Center,
                "space-between" => JustifyContent::SpaceBetween,
                "space-around" => JustifyContent::SpaceAround,
                "space-evenly" => JustifyContent::SpaceEvenly,
                _ => style.justify_content,
            };
        }
        "align-items" => {
            if let Some(a) = parse_align_item(val) {
                style.align_items = a;
            }
        }
        "align-self" => {
            style.align_self = if val.eq_ignore_ascii_case("auto") {
                None
            } else {
                parse_align_item(val).or(style.align_self)
            };
        }
        "flex" => {
            apply_flex_shorthand(val, style, fs, root_fs, vw, vh);
        }
        "flex-grow" => {
            if let Ok(g) = val.parse::<f32>() {
                style.flex_grow = g.max(0.0);
            }
        }
        "flex-shrink" => {
            if let Ok(s) = val.parse::<f32>() {
                style.flex_shrink = s.max(0.0);
            }
        }
        "flex-basis" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.flex_basis = l;
            }
        }
        "gap" | "grid-gap" => {
            let toks = split_top_level_ws(val);
            if toks.len() == 1 {
                if let Some(px) = parse_length_px(toks[0], fs, root_fs, vw, vh) {
                    let g = px.max(0.0);
                    style.row_gap = g;
                    style.column_gap = g;
                }
            } else if toks.len() >= 2 {
                if let Some(rg) = parse_length_px(toks[0], fs, root_fs, vw, vh) {
                    style.row_gap = rg.max(0.0);
                }
                if let Some(cg) = parse_length_px(toks[1], fs, root_fs, vw, vh) {
                    style.column_gap = cg.max(0.0);
                }
            }
        }
        "row-gap" | "grid-row-gap" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.row_gap = px.max(0.0);
            }
        }
        "column-gap" | "grid-column-gap" => {
            if let Some(px) = parse_length_px(val, fs, root_fs, vw, vh) {
                style.column_gap = px.max(0.0);
            }
        }
        "grid-template-columns" => {
            style.grid_template_columns = parse_grid_tracks(val, fs, root_fs, vw, vh);
        }
        "grid-template-rows" => {
            style.grid_template_rows = parse_grid_tracks(val, fs, root_fs, vw, vh);
        }
        "grid-column" => {
            if let Some(span) = parse_grid_span(val) {
                style.grid_column_span = span;
            }
        }
        "grid-row" => {
            if let Some(span) = parse_grid_span(val) {
                style.grid_row_span = span;
            }
        }
        "border-collapse" => {
            style.border_collapse = match val.to_ascii_lowercase().as_str() {
                "collapse" => BorderCollapse::Collapse,
                "separate" => BorderCollapse::Separate,
                "inherit" => parent.border_collapse,
                _ => style.border_collapse,
            };
        }
        "border-spacing" => {
            let first = split_top_level_ws(val).into_iter().next().unwrap_or(val);
            if let Some(px) = parse_length_px(first, fs, root_fs, vw, vh) {
                style.border_spacing = px.max(0.0);
            }
        }
        "object-fit" => {
            style.object_fit = match val.to_ascii_lowercase().as_str() {
                "contain" | "scale-down" => ObjectFit::Contain,
                "cover" => ObjectFit::Cover,
                "fill" => ObjectFit::Fill,
                _ => style.object_fit,
            };
        }
        "break-before" | "page-break-before" => {
            style.break_before = parse_break_value(val, style.break_before);
        }
        "break-after" | "page-break-after" => {
            style.break_after = parse_break_value(val, style.break_after);
        }
        "break-inside" | "page-break-inside" => {
            style.break_inside = parse_break_value(val, style.break_inside);
        }
        _ => {}
    }
}

fn parse_align_item(val: &str) -> Option<AlignItems> {
    Some(match val.to_ascii_lowercase().as_str() {
        "stretch" => AlignItems::Stretch,
        "flex-start" | "start" | "self-start" => AlignItems::FlexStart,
        "flex-end" | "end" | "self-end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        _ => return None,
    })
}

fn parse_break_value(val: &str, fallback: BreakValue) -> BreakValue {
    match val.to_ascii_lowercase().as_str() {
        "always" | "page" | "left" | "right" => BreakValue::Always,
        "avoid" | "avoid-page" => BreakValue::Avoid,
        "auto" => BreakValue::Auto,
        _ => fallback,
    }
}

fn parse_font_weight(val: &str, parent_weight: u16) -> Option<u16> {
    match val.to_ascii_lowercase().as_str() {
        "normal" => Some(400),
        "bold" => Some(700),
        "bolder" => Some((parent_weight + 300).min(900)),
        "lighter" => Some(parent_weight.saturating_sub(300).max(100)),
        _ => val.parse::<f32>().ok().map(|w| w.clamp(100.0, 900.0) as u16),
    }
}

fn parse_font_size(val: &str, parent_fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<f32> {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "xx-small" => return Some(9.0),
        "x-small" => return Some(10.0),
        "small" => return Some(13.0),
        "medium" => return Some(16.0),
        "large" => return Some(18.0),
        "x-large" => return Some(24.0),
        "xx-large" => return Some(32.0),
        "smaller" => return Some((parent_fs * 0.8333).max(1.0)),
        "larger" => return Some(parent_fs * 1.2),
        "inherit" => return Some(parent_fs),
        _ => {}
    }
    if let Some(pct) = low.strip_suffix('%') {
        return pct
            .trim()
            .parse::<f32>()
            .ok()
            .map(|p| (parent_fs * p / 100.0).max(0.0));
    }
    parse_length_px(&low, parent_fs, root_fs, vw, vh).map(|px| px.max(0.0))
}

fn extract_font_shorthand_size(
    val: &str,
    parent_fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<f32> {
    for tok in split_top_level_ws(val) {
        let size_part = tok.split('/').next().unwrap_or(tok);
        if let Some(fs) = parse_font_size(size_part, parent_fs, root_fs, vw, vh) {
            // Skip plain weight numbers like `700` without units.
            if size_part.bytes().all(|b| b.is_ascii_digit()) && size_part != "0" {
                continue;
            }
            return Some(fs);
        }
    }
    None
}

fn apply_font_shorthand(
    val: &str,
    style: &mut ComputedStyle,
    lh_hint: &mut LineHeightHint,
    parent_fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) {
    style.font_weight = 400;
    style.font_italic = false;
    *lh_hint = LineHeightHint::Ratio(1.2);
    let tokens = split_top_level_ws(val);
    let mut size_idx = None;
    for (idx, tok) in tokens.iter().enumerate() {
        let low = tok.to_ascii_lowercase();
        if low == "italic" || low == "oblique" {
            style.font_italic = true;
            continue;
        }
        if low == "bold" || low == "bolder" || low == "lighter" {
            if let Some(w) = parse_font_weight(&low, style.font_weight) {
                style.font_weight = w;
            }
            continue;
        }
        if low.bytes().all(|b| b.is_ascii_digit()) && low != "0" {
            if let Some(w) = parse_font_weight(&low, style.font_weight) {
                style.font_weight = w;
            }
            continue;
        }
        if low == "normal" || low == "small-caps" {
            continue;
        }
        // Check size or size/line-height.
        let mut slash = tok.splitn(2, '/');
        let size_part = slash.next().unwrap_or(tok);
        if parse_font_size(size_part, parent_fs, root_fs, vw, vh).is_some() {
            if let Some(lh_part) = slash.next() {
                if lh_part.eq_ignore_ascii_case("normal") {
                    *lh_hint = LineHeightHint::Ratio(1.2);
                } else if let Ok(r) = lh_part.parse::<f32>() {
                    *lh_hint = LineHeightHint::Ratio(r.max(0.0));
                } else if let Some(px) = parse_length_px(lh_part, style.font_size, root_fs, vw, vh)
                {
                    *lh_hint = LineHeightHint::AbsolutePx(px.max(0.0));
                }
            }
            size_idx = Some(idx);
            break;
        }
    }
    if let Some(idx) = size_idx {
        if idx + 1 < tokens.len() {
            let fam_str = tokens[idx + 1..].join(" ");
            let fams: Vec<String> = split_top_level(&fam_str, b',')
                .into_iter()
                .map(|s| unquote(s.trim()).to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !fams.is_empty() {
                style.font_family = fams;
            }
        }
    }
}

fn apply_flex_shorthand(
    val: &str,
    style: &mut ComputedStyle,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "none" => {
            style.flex_grow = 0.0;
            style.flex_shrink = 0.0;
            style.flex_basis = Length::Auto;
            return;
        }
        "auto" => {
            style.flex_grow = 1.0;
            style.flex_shrink = 1.0;
            style.flex_basis = Length::Auto;
            return;
        }
        "initial" => {
            style.flex_grow = 0.0;
            style.flex_shrink = 1.0;
            style.flex_basis = Length::Auto;
            return;
        }
        _ => {}
    }

    let toks = split_top_level_ws(val);
    let mut nums = Vec::new();
    let mut basis = None;
    for tok in toks {
        if let Ok(n) = tok.parse::<f32>() {
            nums.push(n.max(0.0));
        } else if let Some(l) = parse_length(tok, fs, root_fs, vw, vh) {
            basis = Some(l);
        }
    }
    match nums.len() {
        1 => {
            style.flex_grow = nums[0];
            style.flex_shrink = 1.0;
            style.flex_basis = basis.unwrap_or(Length::Percent(0.0));
        }
        2 => {
            style.flex_grow = nums[0];
            style.flex_shrink = nums[1];
            style.flex_basis = basis.unwrap_or(Length::Percent(0.0));
        }
        _ => {
            if let Some(b) = basis {
                style.flex_grow = 1.0;
                style.flex_shrink = 1.0;
                style.flex_basis = b;
            }
        }
    }
}

fn apply_background_shorthand(val: &str, style: &mut ComputedStyle, cc: Color) {
    let low = val.trim().to_ascii_lowercase();
    if low == "none" || low == "transparent" {
        style.background_color = None;
        style.background_gradient = None;
        style.background_image_url = None;
        return;
    }

    // Reset layers on shorthand.
    let mut found_color = None;
    let mut found_grad = None;
    let mut found_url = None;

    for tok in split_top_level_ws(val) {
        if let Some(g) = parse_linear_gradient(tok, cc) {
            found_grad = Some(g);
        } else if let Some(url) = extract_func_arg(tok, "url") {
            found_url = Some(unquote(url.trim()).to_string());
        } else if let Some(c) = parse_color(tok, cc) {
            found_color = Some(c);
        }
    }

    style.background_gradient = found_grad;
    style.background_image_url = found_url;
    style.background_color = match found_color {
        Some(c) if c.a() == 0 => None,
        Some(c) => Some(c),
        None => None,
    };
}

// ---------------------------------------------------------------------------
// Borders
// ---------------------------------------------------------------------------

fn parse_border_shorthand(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    cc: Color,
) -> BorderSide {
    let low = val.trim().to_ascii_lowercase();
    if low == "none" || low == "0" {
        return BorderSide::default();
    }
    let mut side = BorderSide {
        width: 3.0, // CSS initial medium border width
        style: BorderStyle::None,
        color: cc,
    };
    let mut has_width = false;

    for tok in split_top_level_ws(val) {
        if let Some(s) = parse_border_style(tok) {
            side.style = s;
        } else if let Some(w) = parse_border_width(tok, fs, root_fs, vw, vh) {
            side.width = w;
            has_width = true;
        } else if let Some(c) = parse_color(tok, cc) {
            side.color = c;
        }
    }
    if side.style == BorderStyle::None && !has_width {
        side.width = 0.0;
    }
    side
}

fn parse_border_style(val: &str) -> Option<BorderStyle> {
    Some(match val.to_ascii_lowercase().as_str() {
        "none" | "hidden" => BorderStyle::None,
        "solid" | "groove" | "ridge" | "inset" | "outset" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        _ => return None,
    })
}

fn parse_border_width(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<f32> {
    match val.to_ascii_lowercase().as_str() {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => parse_length_px(val, fs, root_fs, vw, vh).map(|w| w.max(0.0)),
    }
}

// ---------------------------------------------------------------------------
// Gradients, shadows, transforms, grid tracks
// ---------------------------------------------------------------------------

fn parse_linear_gradient(val: &str, cc: Color) -> Option<LinearGradient> {
    let inner = extract_func_arg(val.trim(), "linear-gradient")?;
    let args = split_top_level(inner, b',');
    if args.is_empty() {
        return None;
    }

    let mut angle_deg = 180.0f32; // default: to bottom
    let mut stop_start = 0usize;

    let first = args[0].trim();
    if let Some(a) = parse_gradient_direction(first) {
        angle_deg = a;
        stop_start = 1;
    }

    let mut stops = Vec::new();
    for raw_stop in &args[stop_start..] {
        let toks = split_top_level_ws(raw_stop.trim());
        if toks.is_empty() {
            continue;
        }
        let color = parse_color(toks[0], cc)?;
        let pos = toks.get(1).and_then(|p| {
            let s = p.trim();
            s.strip_suffix('%')
                .and_then(|n| n.trim().parse::<f32>().ok())
                .map(|pct| (pct / 100.0).clamp(0.0, 1.0))
        });
        stops.push(GradientStop {
            color,
            position: pos,
        });
    }

    if stops.is_empty() {
        return None;
    }
    Some(LinearGradient { angle_deg, stops })
}

fn parse_gradient_direction(s: &str) -> Option<f32> {
    let low = s.to_ascii_lowercase();
    if let Some(deg) = parse_angle_deg(&low) {
        return Some(deg);
    }
    let rest = low.strip_prefix("to ")?.trim();
    Some(match rest {
        "top" => 0.0,
        "right" => 90.0,
        "bottom" => 180.0,
        "left" => 270.0,
        "top right" | "right top" => 45.0,
        "bottom right" | "right bottom" => 135.0,
        "bottom left" | "left bottom" => 225.0,
        "top left" | "left top" => 315.0,
        _ => return None,
    })
}

fn parse_angle_deg(s: &str) -> Option<f32> {
    let low = s.trim().to_ascii_lowercase();
    if let Some(v) = low.strip_suffix("deg") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = low.strip_suffix("rad") {
        v.trim().parse::<f32>().ok().map(|r| r.to_degrees())
    } else if let Some(v) = low.strip_suffix("turn") {
        v.trim().parse::<f32>().ok().map(|t| t * 360.0)
    } else if let Some(v) = low.strip_suffix("grad") {
        v.trim().parse::<f32>().ok().map(|g| g * 0.9)
    } else {
        None
    }
}

fn parse_box_shadows(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    cc: Color,
) -> Vec<BoxShadow> {
    let mut out = Vec::new();
    for layer in split_top_level(val, b',') {
        let mut inset = false;
        let mut color = cc;
        let mut lens = Vec::new();

        for tok in split_top_level_ws(layer.trim()) {
            if tok.eq_ignore_ascii_case("inset") {
                inset = true;
            } else if let Some(px) = parse_length_px(tok, fs, root_fs, vw, vh) {
                lens.push(px);
            } else if let Some(c) = parse_color(tok, cc) {
                color = c;
            }
        }
        if lens.len() >= 2 {
            out.push(BoxShadow {
                offset_x: lens[0],
                offset_y: lens[1],
                blur: lens.get(2).copied().unwrap_or(0.0).max(0.0),
                spread: lens.get(3).copied().unwrap_or(0.0),
                color,
                inset,
            });
        }
    }
    out
}

fn parse_transform(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<Transform2D> {
    let mut t = Transform2D::default();
    let mut found = false;

    for tok in split_top_level_ws(val) {
        if let Some(arg) = extract_func_arg(tok, "translate") {
            let parts = split_top_level(arg, b',');
            if let Some(x) = parts
                .first()
                .and_then(|s| parse_length_px(s.trim(), fs, root_fs, vw, vh))
            {
                t.translate_x += x;
                found = true;
            }
            if let Some(y) = parts
                .get(1)
                .and_then(|s| parse_length_px(s.trim(), fs, root_fs, vw, vh))
            {
                t.translate_y += y;
            }
        } else if let Some(arg) = extract_func_arg(tok, "translatex") {
            if let Some(x) = parse_length_px(arg.trim(), fs, root_fs, vw, vh) {
                t.translate_x += x;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "translatey") {
            if let Some(y) = parse_length_px(arg.trim(), fs, root_fs, vw, vh) {
                t.translate_y += y;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "scale") {
            let parts = split_top_level(arg, b',');
            if let Some(sx) = parts.first().and_then(|s| s.trim().parse::<f32>().ok()) {
                let sy = parts
                    .get(1)
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .unwrap_or(sx);
                t.scale_x *= sx;
                t.scale_y *= sy;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "scalex") {
            if let Some(sx) = arg.trim().parse::<f32>().ok() {
                t.scale_x *= sx;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "scaley") {
            if let Some(sy) = arg.trim().parse::<f32>().ok() {
                t.scale_y *= sy;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "rotate") {
            if let Some(deg) = parse_angle_deg(arg.trim()) {
                t.rotate_deg += deg;
                found = true;
            }
        }
    }

    found.then_some(t)
}

fn parse_grid_tracks(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Vec<GridTrack> {
    if val.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for tok in split_top_level_ws(val) {
        if let Some(inner) = extract_func_arg(tok, "repeat") {
            let parts = split_top_level(inner, b',');
            if parts.len() >= 2 {
                if let Ok(count) = parts[0].trim().parse::<usize>() {
                    let count = count.min(64);
                    let repeated = parse_grid_tracks(parts[1].trim(), fs, root_fs, vw, vh);
                    for _ in 0..count {
                        out.extend(repeated.iter().cloned());
                    }
                }
            }
        } else if let Some(track) = parse_single_grid_track(tok, fs, root_fs, vw, vh) {
            out.push(track);
        }
    }
    out
}

fn parse_single_grid_track(tok: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<GridTrack> {
    let t = tok.trim();
    if let Some(inner) = extract_func_arg(t, "minmax") {
        let parts = split_top_level(inner, b',');
        if parts.len() >= 2 {
            let a = parse_single_grid_track(parts[0].trim(), fs, root_fs, vw, vh)?;
            let b = parse_single_grid_track(parts[1].trim(), fs, root_fs, vw, vh)?;
            return Some(GridTrack::MinMax(Box::new(a), Box::new(b)));
        }
        return None;
    }
    if t.eq_ignore_ascii_case("auto")
        || t.eq_ignore_ascii_case("min-content")
        || t.eq_ignore_ascii_case("max-content")
    {
        return Some(GridTrack::Auto);
    }
    if let Some(fr_str) = t.strip_suffix("fr") {
        return fr_str.trim().parse::<f32>().ok().map(GridTrack::Fr);
    }
    if let Some(pct_str) = t.strip_suffix('%') {
        return pct_str.trim().parse::<f32>().ok().map(GridTrack::Percent);
    }
    parse_length_px(t, fs, root_fs, vw, vh).map(GridTrack::Px)
}

fn parse_grid_span(val: &str) -> Option<u16> {
    let low = val.trim().to_ascii_lowercase();
    if let Some(idx) = low.find("span") {
        let after = low[idx + 4..].trim();
        let num_tok = after.split_ascii_whitespace().next()?;
        return num_tok.parse::<u16>().ok().filter(|&n| n > 0);
    }
    // Check `start / span N` handled above; fallback to `start / end`.
    if let Some(slash) = low.find('/') {
        let a = low[..slash].trim().parse::<i32>().ok()?;
        let b = low[slash + 1..].trim().parse::<i32>().ok()?;
        let diff = (b - a).unsigned_abs() as u16;
        if diff > 0 {
            return Some(diff);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Lengths & calc()
// ---------------------------------------------------------------------------

fn parse_length(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<Length> {
    let t = val.trim();
    if t.eq_ignore_ascii_case("auto") {
        return Some(Length::Auto);
    }
    if let Some(inner) = extract_func_arg(t, "calc") {
        // Support pure-px or pure-percent calc expressions.
        if let Some(px) = eval_calc(inner, fs, root_fs, vw, vh, 0) {
            return Some(Length::Px(px));
        }
        return None;
    }
    if let Some(pct_str) = t.strip_suffix('%') {
        return pct_str.trim().parse::<f32>().ok().map(Length::Percent);
    }
    parse_length_px(t, fs, root_fs, vw, vh).map(Length::Px)
}

pub fn parse_length_px(
    input: &str,
    font_size: f32,
    root_font_size: f32,
    vw: f32,
    vh: f32,
) -> Option<f32> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(inner) = extract_func_arg(s, "calc") {
        return eval_calc(inner, font_size, root_font_size, vw, vh, 0);
    }
    if s == "0" || s == "+0" || s == "-0" {
        return Some(0.0);
    }

    let lower = s.to_ascii_lowercase();
    let unit_start = lower
        .bytes()
        .position(|b| b.is_ascii_alphabetic() || b == b'%')
        .unwrap_or(lower.len());
    let num_str = lower[..unit_start].trim();
    let unit = lower[unit_start..].trim();
    let num: f32 = num_str.parse().ok()?;

    let factor = match unit {
        "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "em" => font_size,
        "rem" => root_font_size,
        "vw" => vw / 100.0,
        "vh" => vh / 100.0,
        "vmin" => vw.min(vh) / 100.0,
        "vmax" => vw.max(vh) / 100.0,
        "" if num == 0.0 => 1.0,
        _ => return None,
    };
    Some(num * factor)
}

fn eval_calc(expr: &str, fs: f32, root_fs: f32, vw: f32, vh: f32, depth: usize) -> Option<f32> {
    if depth >= MAX_CALC_DEPTH {
        return None;
    }
    let mut parser = CalcParser {
        input: expr,
        pos: 0,
        fs,
        root_fs,
        vw,
        vh,
        depth,
    };
    let val = parser.parse_add_sub()?;
    parser.skip_ws();
    if parser.pos == parser.input.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

struct CalcParser<'a> {
    input: &'a str,
    pos: usize,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    depth: usize,
}

impl<'a> CalcParser<'a> {
    fn skip_ws(&mut self) {
        let bytes = self.input.as_bytes();
        while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn parse_add_sub(&mut self) -> Option<f32> {
        let mut left = self.parse_mul_div()?;
        loop {
            let before = self.pos;
            self.skip_ws();
            let op = match self.peek() {
                Some(b'+') => b'+',
                Some(b'-') => b'-',
                _ => {
                    self.pos = before;
                    break;
                }
            };
            self.pos += 1;
            let right = self.parse_mul_div()?;
            if op == b'+' {
                left += right;
            } else {
                left -= right;
            }
        }
        Some(left)
    }

    fn parse_mul_div(&mut self) -> Option<f32> {
        let mut left = self.parse_primary()?;
        loop {
            self.skip_ws();
            let op = match self.peek() {
                Some(b'*') => b'*',
                Some(b'/') => b'/',
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_primary()?;
            if op == b'*' {
                left *= right;
            } else {
                if right == 0.0 {
                    return None;
                }
                left /= right;
            }
        }
        Some(left)
    }

    fn parse_primary(&mut self) -> Option<f32> {
        self.skip_ws();
        if self.peek() == Some(b'(') {
            self.pos += 1;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }

        // Nested calc(...)
        let rest = &self.input[self.pos..];
        if rest
            .as_bytes()
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"calc("))
        {
            let (inner, after) = read_balanced_parens(self.input, self.pos + 4);
            self.pos = after;
            return eval_calc(
                inner,
                self.fs,
                self.root_fs,
                self.vw,
                self.vh,
                self.depth + 1,
            );
        }

        // Signed number + optional unit.
        let bytes = self.input.as_bytes();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || b == b'.' {
                if b.is_ascii_digit() {
                    saw_digit = true;
                }
                self.pos += 1;
            } else {
                break;
            }
        }
        if !saw_digit {
            return None;
        }
        let num_end = self.pos;
        while self.pos < bytes.len() && bytes[self.pos].is_ascii_alphabetic() {
            self.pos += 1;
        }
        let unit = &self.input[num_end..self.pos];
        if unit.is_empty() {
            self.input[start..num_end].parse::<f32>().ok()
        } else {
            parse_length_px(
                &self.input[start..self.pos],
                self.fs,
                self.root_fs,
                self.vw,
                self.vh,
            )
        }
    }
}

fn expand_4<T: Copy>(vals: &[T]) -> Option<[T; 4]> {
    match vals.len() {
        1 => Some([vals[0], vals[0], vals[0], vals[0]]),
        2 => Some([vals[0], vals[1], vals[0], vals[1]]),
        3 => Some([vals[0], vals[1], vals[2], vals[1]]),
        4.. => Some([vals[0], vals[1], vals[2], vals[3]]),
        _ => None,
    }
}

fn parse_4_edge_px(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<[f32; 4]> {
    let vals: Vec<f32> = split_top_level_ws(val)
        .iter()
        .filter_map(|t| parse_length_px(t, fs, root_fs, vw, vh))
        .collect();
    expand_4(&vals)
}

fn parse_4_edge_lengths(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<[Length; 4]> {
    let vals: Vec<Length> = split_top_level_ws(val)
        .iter()
        .filter_map(|t| parse_length(t, fs, root_fs, vw, vh))
        .collect();
    expand_4(&vals)
}

// ---------------------------------------------------------------------------
// Colors (#hex, rgb/rgba, hsl/hsla, 148 CSS named colors, transparent, currentColor)
// ---------------------------------------------------------------------------

pub fn parse_color(input: &str, current_color: Color) -> Option<Color> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if low == "transparent" {
        return Some(Color::from_argb(0, 0, 0, 0));
    }
    if low == "currentcolor" {
        return Some(current_color);
    }
    if let Some(hex) = low.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    if let Some(inner) = extract_func_arg(&low, "rgb").or_else(|| extract_func_arg(&low, "rgba")) {
        return parse_rgb_func(inner);
    }
    if let Some(inner) = extract_func_arg(&low, "hsl").or_else(|| extract_func_arg(&low, "hsla")) {
        return parse_hsl_func(inner);
    }
    named_css_color(&low)
}

fn parse_hex_color(hex: &str) -> Option<Color> {
    let b = hex.as_bytes();
    let hex_digit = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let pair = |hi: u8, lo: u8| -> Option<u8> { Some((hex_digit(hi)? << 4) | hex_digit(lo)?) };

    match b.len() {
        3 => Some(Color::from_rgb(
            pair(b[0], b[0])?,
            pair(b[1], b[1])?,
            pair(b[2], b[2])?,
        )),
        4 => Some(Color::from_argb(
            pair(b[3], b[3])?,
            pair(b[0], b[0])?,
            pair(b[1], b[1])?,
            pair(b[2], b[2])?,
        )),
        6 => Some(Color::from_rgb(
            pair(b[0], b[1])?,
            pair(b[2], b[3])?,
            pair(b[4], b[5])?,
        )),
        8 => Some(Color::from_argb(
            pair(b[6], b[7])?,
            pair(b[0], b[1])?,
            pair(b[2], b[3])?,
            pair(b[4], b[5])?,
        )),
        _ => None,
    }
}

fn parse_rgb_func(inner: &str) -> Option<Color> {
    let (channels_str, alpha_str) = if inner.contains(',') {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() < 3 {
            return None;
        }
        return Some(Color::from_argb(
            parts.get(3).and_then(|a| parse_alpha(a)).unwrap_or(255),
            parse_rgb_channel(parts[0])?,
            parse_rgb_channel(parts[1])?,
            parse_rgb_channel(parts[2])?,
        ));
    } else if let Some(slash) = inner.find('/') {
        (&inner[..slash], Some(inner[slash + 1..].trim()))
    } else {
        (inner, None)
    };

    let ch: Vec<&str> = channels_str.split_ascii_whitespace().collect();
    if ch.len() < 3 {
        return None;
    }
    Some(Color::from_argb(
        alpha_str.and_then(parse_alpha).unwrap_or(255),
        parse_rgb_channel(ch[0])?,
        parse_rgb_channel(ch[1])?,
        parse_rgb_channel(ch[2])?,
    ))
}

fn parse_rgb_channel(s: &str) -> Option<u8> {
    if let Some(p) = s.strip_suffix('%') {
        let v = p.trim().parse::<f32>().ok()?;
        Some(((v / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8)
    } else {
        let v = s.trim().parse::<f32>().ok()?;
        Some(v.clamp(0.0, 255.0).round() as u8)
    }
}

fn parse_alpha(s: &str) -> Option<u8> {
    let t = s.trim();
    let v = if let Some(p) = t.strip_suffix('%') {
        p.trim().parse::<f32>().ok()? / 100.0
    } else {
        t.parse::<f32>().ok()?
    };
    Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn parse_hsl_func(inner: &str) -> Option<Color> {
    let (parts, alpha) = if inner.contains(',') {
        let p: Vec<&str> = inner.split(',').map(str::trim).collect();
        if p.len() < 3 {
            return None;
        }
        let a = p.get(3).and_then(|x| parse_alpha(x)).unwrap_or(255);
        (vec![p[0], p[1], p[2]], a)
    } else {
        let (main, a_str) = match inner.find('/') {
            Some(idx) => (&inner[..idx], Some(inner[idx + 1..].trim())),
            None => (inner, None),
        };
        let p: Vec<&str> = main.split_ascii_whitespace().collect();
        if p.len() < 3 {
            return None;
        }
        let a = a_str.and_then(parse_alpha).unwrap_or(255);
        (p, a)
    };

    let h_deg = parse_angle_deg(parts[0]).or_else(|| parts[0].parse::<f32>().ok())?;
    let h = h_deg.rem_euclid(360.0) / 360.0;
    let s = (parts[1].strip_suffix('%')?.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0);
    let l = (parts[2].strip_suffix('%')?.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0);

    let (r, g, b) = hsl_to_rgb(h, s, l);
    Some(Color::from_argb(
        alpha,
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    ))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

fn named_css_color(name: &str) -> Option<Color> {
    let rgb: u32 = match name {
        // Basic & grays
        "black" => 0x000000,
        "silver" => 0xc0c0c0,
        "gray" | "grey" => 0x808080,
        "white" => 0xffffff,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "dimgray" | "dimgrey" => 0x696969,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "gainsboro" => 0xdcdcdc,
        "whitesmoke" => 0xf5f5f5,
        "slategray" | "slategrey" => 0x708090,
        "lightslategray" | "lightslategrey" => 0x778899,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        // Reds & pinks
        "maroon" => 0x800000,
        "red" => 0xff0000,
        "darkred" => 0x8b0000,
        "firebrick" => 0xb22222,
        "crimson" => 0xdc143c,
        "indianred" => 0xcd5c5c,
        "lightcoral" => 0xf08080,
        "salmon" => 0xfa8072,
        "darksalmon" => 0xe9967a,
        "lightsalmon" => 0xffa07a,
        "coral" => 0xff7f50,
        "tomato" => 0xff6347,
        "orangered" => 0xff4500,
        "pink" => 0xffc0cb,
        "lightpink" => 0xffb6c1,
        "hotpink" => 0xff69b4,
        "deeppink" => 0xff1493,
        "palevioletred" => 0xdb7093,
        "mediumvioletred" => 0xc71585,
        "fuchsia" | "magenta" => 0xff00ff,
        // Oranges & browns
        "orange" => 0xffa500,
        "darkorange" => 0xff8c00,
        "brown" => 0xa52a2a,
        "sienna" => 0xa0522d,
        "saddlebrown" => 0x8b4513,
        "chocolate" => 0xd2691e,
        "peru" => 0xcd853f,
        "sandybrown" => 0xf4a460,
        "burlywood" => 0xdeb887,
        "tan" => 0xd2b48c,
        "rosybrown" => 0xbc8f8f,
        "navajowhite" => 0xffdead,
        "wheat" => 0xf5deb3,
        "bisque" => 0xffe4c4,
        "blanchedalmond" => 0xffebcd,
        "moccasin" => 0xffe4b5,
        "peachpuff" => 0xffdab9,
        // Yellows
        "yellow" => 0xffff00,
        "gold" => 0xffd700,
        "lightyellow" => 0xffffe0,
        "lemonchiffon" => 0xfffacd,
        "lightgoldenrodyellow" => 0xfafad2,
        "papayawhip" => 0xffefd5,
        "palegoldenrod" => 0xeee8aa,
        "khaki" => 0xf0e68c,
        "darkkhaki" => 0xbdb76b,
        "goldenrod" => 0xdaa520,
        "darkgoldenrod" => 0xb8860b,
        // Greens
        "olive" => 0x808000,
        "olivedrab" => 0x6b8e23,
        "darkolivegreen" => 0x556b2f,
        "yellowgreen" => 0x9acd32,
        "lawngreen" => 0x7cfc00,
        "chartreuse" => 0x7fff00,
        "greenyellow" => 0xadff2f,
        "lime" => 0x00ff00,
        "limegreen" => 0x32cd32,
        "green" => 0x008000,
        "darkgreen" => 0x006400,
        "forestgreen" => 0x228b22,
        "seagreen" => 0x2e8b57,
        "mediumseagreen" => 0x3cb371,
        "darkseagreen" => 0x8fbc8f,
        "lightgreen" => 0x90ee90,
        "palegreen" => 0x98fb98,
        "springgreen" => 0x00ff7f,
        "mediumspringgreen" => 0x00fa9a,
        "mediumaquamarine" => 0x66cdaa,
        "aquamarine" => 0x7fffd4,
        // Cyans & teals
        "teal" => 0x008080,
        "darkcyan" => 0x008b8b,
        "aqua" | "cyan" => 0x00ffff,
        "lightcyan" => 0xe0ffff,
        "paleturquoise" => 0xafeeee,
        "turquoise" => 0x40e0d0,
        "mediumturquoise" => 0x48d1cc,
        "darkturquoise" => 0x00ced1,
        "cadetblue" => 0x5f9ea0,
        "lightseagreen" => 0x20b2aa,
        "powderblue" => 0xb0e0e6,
        // Blues
        "navy" => 0x000080,
        "darkblue" => 0x00008b,
        "mediumblue" => 0x0000cd,
        "blue" => 0x0000ff,
        "royalblue" => 0x4169e1,
        "cornflowerblue" => 0x6495ed,
        "dodgerblue" => 0x1e90ff,
        "deepskyblue" => 0x00bfff,
        "lightskyblue" => 0x87cefa,
        "skyblue" => 0x87ceeb,
        "lightblue" => 0xadd8e6,
        "steelblue" => 0x4682b4,
        "lightsteelblue" => 0xb0c4de,
        "midnightblue" => 0x191970,
        // Purples & violets
        "purple" => 0x800080,
        "darkmagenta" => 0x8b008b,
        "indigo" => 0x4b0082,
        "rebeccapurple" => 0x663399,
        "darkviolet" => 0x9400d3,
        "darkorchid" => 0x9932cc,
        "mediumorchid" => 0xba55d3,
        "orchid" => 0xda70d6,
        "violet" => 0xee82ee,
        "plum" => 0xdda0dd,
        "thistle" => 0xd8bfd8,
        "lavender" => 0xe6e6fa,
        "mediumpurple" => 0x9370db,
        "blueviolet" => 0x8a2be2,
        "slateblue" => 0x6a5acd,
        "darkslateblue" => 0x483d8b,
        "mediumslateblue" => 0x7b68ee,
        // Off-whites
        "snow" => 0xfffafa,
        "honeydew" => 0xf0fff0,
        "mintcream" => 0xf5fffa,
        "azure" => 0xf0ffff,
        "aliceblue" => 0xf0f8ff,
        "ghostwhite" => 0xf8f8ff,
        "seashell" => 0xfff5ee,
        "beige" => 0xf5f5dc,
        "oldlace" => 0xfdf5e6,
        "floralwhite" => 0xfffaf0,
        "ivory" => 0xfffff0,
        "antiquewhite" => 0xfaebd7,
        "linen" => 0xfaf0e6,
        "lavenderblush" => 0xfff0f5,
        "mistyrose" => 0xffe4e1,
        "cornsilk" => 0xfff8dc,
        _ => return None,
    };
    Some(Color::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    ))
}

// ---------------------------------------------------------------------------
// Small string/token helpers
// ---------------------------------------------------------------------------

fn split_top_level(input: &str, delim: u8) -> Vec<&str> {
    let bytes = input.as_bytes();
    let mut parts = Vec::new();
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut start = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            _ if paren == 0 && b == delim => {
                parts.push(&input[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&input[start..]);
    parts
}

fn split_top_level_ws(input: &str) -> Vec<&str> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut parts = Vec::new();
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let start = i;
        while i < len {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' => paren += 1,
                b')' => paren = paren.saturating_sub(1),
                _ if paren == 0 && b.is_ascii_whitespace() => break,
                _ => {}
            }
            i += 1;
        }
        if i > start {
            parts.push(&input[start..i]);
        }
    }
    parts
}

fn extract_func_arg<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let t = s.trim();
    let prefix_len = name.len();
    if t.len() <= prefix_len + 1 {
        return None;
    }
    if !t.is_char_boundary(prefix_len) || !t[..prefix_len].eq_ignore_ascii_case(name) {
        return None;
    }
    if t.as_bytes().get(prefix_len) != Some(&b'(') {
        return None;
    }
    let (inner, after) = read_balanced_parens(t, prefix_len);
    if after == t.len() {
        Some(inner)
    } else {
        None
    }
}

fn unquote(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    find_ascii_ci(haystack, needle).is_some()
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    hb.windows(nb.len()).position(|w| w.eq_ignore_ascii_case(nb))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse_html;

    fn default_ctx(media_type: &str) -> StyleContext {
        StyleContext {
            media_type: media_type.to_string(),
            media_features: Vec::new(),
            viewport_width_px: 800.0,
            viewport_height_px: 600.0,
        }
    }

    #[test]
    fn parses_colors_all_formats() {
        let cc = Color::from_rgb(10, 20, 30);
        assert_eq!(parse_color("#f0a", cc), Some(Color::from_rgb(0xff, 0x00, 0xaa)));
        assert_eq!(
            parse_color("#f0a8", cc),
            Some(Color::from_argb(0x88, 0xff, 0x00, 0xaa))
        );
        assert_eq!(
            parse_color("#112233", cc),
            Some(Color::from_rgb(0x11, 0x22, 0x33))
        );
        assert_eq!(
            parse_color("#11223380", cc),
            Some(Color::from_argb(0x80, 0x11, 0x22, 0x33))
        );
        assert_eq!(
            parse_color("rgb(255, 0, 128)", cc),
            Some(Color::from_rgb(255, 0, 128))
        );
        assert_eq!(
            parse_color("rgba(0, 128, 255, 0.5)", cc),
            Some(Color::from_argb(128, 0, 128, 255))
        );
        assert_eq!(
            parse_color("rgb(255 0 0 / 50%)", cc),
            Some(Color::from_argb(128, 255, 0, 0))
        );
        assert_eq!(
            parse_color("hsl(0, 100%, 50%)", cc),
            Some(Color::from_rgb(255, 0, 0))
        );
        assert_eq!(
            parse_color("hsla(120 100% 50% / 1)", cc),
            Some(Color::from_rgb(0, 255, 0))
        );
        assert_eq!(parse_color("rebeccapurple", cc), Some(Color::from_rgb(0x66, 0x33, 0x99)));
        assert_eq!(parse_color("transparent", cc), Some(Color::from_argb(0, 0, 0, 0)));
        assert_eq!(parse_color("currentColor", cc), Some(cc));
    }

    #[test]
    fn resolves_specificity_important_and_inline() {
        let doc = parse_html(
            r#"<div id="hero" class="box"><p class="msg" style="color: green">Hi</p></div>"#,
        );
        let css = r#"
            p { color: red !important; }
            #hero .msg { color: blue; }
            div > p.msg { color: yellow; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let p = &out.root.children[0].children[0];
        assert_eq!(p.style.color, Color::from_rgb(255, 0, 0));
    }

    #[test]
    fn supports_combinators_attrs_and_structural_pseudos() {
        let doc = parse_html(
            r#"<div data-kind="card-primary"><ul><li>One</li><li>Two</li><li>Three</li></ul><p>A</p><p>B</p></div>"#,
        );
        let css = r#"
            div[data-kind^="card"] > ul > li:first-child { color: red; }
            li:nth-child(2n) { color: green; }
            li:last-child { color: blue; }
            ul + p { font-weight: bold; }
            p:not(.skip) { font-style: italic; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        let ul = &div.children[0];
        assert_eq!(ul.children[0].style.color, Color::from_rgb(255, 0, 0));
        assert_eq!(ul.children[1].style.color, Color::from_rgb(0, 128, 0));
        assert_eq!(ul.children[2].style.color, Color::from_rgb(0, 0, 255));
        assert_eq!(div.children[1].style.font_weight, 700);
        assert!(div.children[1].style.font_italic);
        assert!(div.children[2].style.font_italic);
    }

    #[test]
    fn evaluates_media_queries() {
        let doc = parse_html("<p>Test</p>");
        let css = r#"
            @media screen { p { color: blue; } }
            @media print and (min-width: 700px) { p { color: black; font-size: 14px; } }
            @media print and (max-width: 500px) { p { color: red; } }
            @media (prefers-color-scheme: dark) { p { background-color: #111; } }
        "#;
        let mut ctx = default_ctx("print");
        ctx.media_features.push(MediaFeatureInput {
            name: "prefers-color-scheme".to_string(),
            value: "dark".to_string(),
        });
        let out = compute_styles(&doc.body, &[css.to_string()], &ctx);
        let p = &out.root.children[0];
        assert_eq!(p.style.color, Color::BLACK);
        assert_eq!(p.style.font_size, 14.0);
        assert_eq!(p.style.background_color, Some(Color::from_rgb(0x11, 0x11, 0x11)));
    }

    #[test]
    fn parses_page_and_font_face_rules() {
        let doc = parse_html("<p>Hi</p>");
        let css = r#"
            @page { size: A4 landscape; margin: 10mm 20mm; }
            @font-face {
                font-family: "Custom Sans";
                font-weight: 700;
                font-style: italic;
                src: url("data:font/ttf;base64,AAEAAA==");
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        assert_eq!(out.page_rule.landscape, Some(true));
        assert!(out.page_rule.width_px.unwrap() > out.page_rule.height_px.unwrap());
        assert!((out.page_rule.margin_top.unwrap() - (10.0 * 96.0 / 25.4)).abs() < 0.1);
        assert!((out.page_rule.margin_left.unwrap() - (20.0 * 96.0 / 25.4)).abs() < 0.1);
        assert_eq!(out.font_faces.len(), 1);
        assert_eq!(out.font_faces[0].family, "Custom Sans");
        assert_eq!(out.font_faces[0].weight, 700);
        assert!(out.font_faces[0].italic);
        assert_eq!(out.font_faces[0].data_base64.as_deref(), Some("AAEAAA=="));
    }

    #[test]
    fn resolves_custom_properties_and_calc() {
        let doc = parse_html(r#"<div class="parent"><span class="child">Hi</span></div>"#);
        let css = r#"
            :root { --brand: #0033cc; }
            .parent { --accent: #ff5500; --pad: 10px; }
            .child {
                color: var(--accent);
                background-color: var(--missing, var(--brand));
                padding-left: calc(var(--pad) * 2 + 4px);
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let span = &out.root.children[0].children[0];
        assert_eq!(span.style.color, Color::from_rgb(0xff, 0x55, 0x00));
        assert_eq!(span.style.background_color, Some(Color::from_rgb(0x00, 0x33, 0xcc)));
        assert_eq!(span.style.padding.left, 24.0);
    }

    #[test]
    fn parses_gradient_shadow_transform_and_grid_repeat() {
        let doc = parse_html("<div class=\"g\"></div>");
        let css = r#"
            .g {
                display: grid;
                grid-template-columns: repeat(3, 1fr) minmax(100px, 2fr);
                grid-column: span 2;
                background: linear-gradient(45deg, #000 0%, #fff 100%);
                box-shadow: 2px 4px 8px 1px rgba(0, 0, 0, 0.25), inset 0 1px 0 #fff;
                transform: translate(10px, 20px) scale(2) rotate(15deg);
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        assert_eq!(div.style.display, Display::Grid);
        assert_eq!(div.style.grid_template_columns.len(), 4);
        assert_eq!(div.style.grid_template_columns[0], GridTrack::Fr(1.0));
        assert!(matches!(div.style.grid_template_columns[3], GridTrack::MinMax(_, _)));
        assert_eq!(div.style.grid_column_span, 2);

        let grad = div.style.background_gradient.as_ref().unwrap();
        assert_eq!(grad.angle_deg, 45.0);
        assert_eq!(grad.stops.len(), 2);
        assert_eq!(grad.stops[0].position, Some(0.0));
        assert_eq!(grad.stops[1].position, Some(1.0));

        assert_eq!(div.style.box_shadows.len(), 2);
        assert_eq!(div.style.box_shadows[0].offset_x, 2.0);
        assert_eq!(div.style.box_shadows[0].blur, 8.0);
        assert!(div.style.box_shadows[1].inset);

        let tf = div.style.transform.unwrap();
        assert_eq!(tf.translate_x, 10.0);
        assert_eq!(tf.translate_y, 20.0);
        assert_eq!(tf.scale_x, 2.0);
        assert_eq!(tf.scale_y, 2.0);
        assert_eq!(tf.rotate_deg, 15.0);
    }

    #[test]
    fn supports_shorthands_and_inheritance() {
        let doc = parse_html(r#"<div class="p"><span>Hi</span></div>"#);
        let css = r#"
            .p {
                font-size: 20px;
                margin: 10px 20px;
                padding: 5px 10px 15px;
                border: 2px dashed #333;
                border-radius: 4px 8px;
                flex: 1 0 50%;
                gap: 8px 12px;
                page-break-inside: avoid;
                -webkit-print-color-adjust: exact;
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        let span = &div.children[0];
        assert_eq!(div.style.margin.top, Length::Px(10.0));
        assert_eq!(div.style.margin.right, Length::Px(20.0));
        assert_eq!(div.style.padding.bottom, 15.0);
        assert_eq!(div.style.padding.left, 10.0);
        assert_eq!(div.style.border_top.width, 2.0);
        assert_eq!(div.style.border_top.style, BorderStyle::Dashed);
        assert_eq!(div.style.border_radius, [4.0, 8.0, 4.0, 8.0]);
        assert_eq!(div.style.flex_grow, 1.0);
        assert_eq!(div.style.flex_shrink, 0.0);
        assert_eq!(div.style.flex_basis, Length::Percent(50.0));
        assert_eq!(div.style.row_gap, 8.0);
        assert_eq!(div.style.column_gap, 12.0);
        assert_eq!(div.style.break_inside, BreakValue::Avoid);
        assert!(div.style.print_color_adjust_exact);
        assert_eq!(span.style.font_size, 20.0);
    }

    #[test]
    fn presentational_attrs_below_author_css() {
        let doc = parse_html(
            r##"<table border="1" cellspacing="4"><td bgcolor="#ff0000" align="right" colspan="2">Cell</td></table>"##,
        );
        let css = "td { text-align: left; }";
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let table = &out.root.children[0];
        assert_eq!(table.style.border_top.width, 1.0);
        assert_eq!(table.style.border_spacing, 4.0);
        let td = &table.children[0];
        assert_eq!(td.style.background_color, Some(Color::from_rgb(0xff, 0, 0)));
        assert_eq!(td.style.text_align, TextAlign::Left);
        assert_eq!(td.style.grid_column_span, 2);
    }
}
