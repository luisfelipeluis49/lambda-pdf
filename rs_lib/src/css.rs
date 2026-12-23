use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use skia_safe::Color;

use crate::html::{ClassAttr, DomNode, DomNodeKind, ElementData};
use crate::request::MediaFeatureInput;

const MAX_VAR_DEPTH: usize = 16;
const MAX_CALC_DEPTH: usize = 32;
const MAX_NESTING_DEPTH: usize = 16;
const MAX_COLOR_MIX_DEPTH: usize = 8;
const DEFAULT_ROOT_FONT_SIZE: f32 = 16.0;

static DEFAULT_FONT_FAMILY: OnceLock<Arc<[String]>> = OnceLock::new();

fn default_font_family() -> Arc<[String]> {
    DEFAULT_FONT_FAMILY
        .get_or_init(|| Arc::from(vec!["sans-serif".to_string()]))
        .clone()
}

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
    TableCaption,
    TableColumn,
    TableColumnGroup,
    ListItem,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Auto,
    Px(f32),
    Percent(f32),
    Calc { px: f32, pct: f32 },
}

impl Length {
    #[inline]
    pub fn resolve_px(self, basis: f32) -> Option<f32> {
        match self {
            Length::Auto => None,
            Length::Px(v) => Some(v),
            Length::Percent(p) => Some(basis * (p / 100.0)),
            Length::Calc { px, pct } => Some(basis * (pct / 100.0) + px),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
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
    pub color: Option<Color>,
}

impl Default for BorderSide {
    fn default() -> Self {
        Self {
            width: 0.0,
            style: BorderStyle::None,
            color: None,
        }
    }
}

impl BorderSide {
    #[inline]
    pub fn resolved_color(self, current_color: Color) -> Color {
        self.color.unwrap_or(current_color)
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
    Start,
    End,
    Left,
    Center,
    Right,
    Justify,
}

impl TextAlign {
    /// Resolves logical `Start`/`End` into physical `Left`/`Right` based on writing direction.
    #[inline]
    pub fn resolve(self, direction: Direction) -> TextAlign {
        match (self, direction) {
            (TextAlign::Start, Direction::Ltr) => TextAlign::Left,
            (TextAlign::Start, Direction::Rtl) => TextAlign::Right,
            (TextAlign::End, Direction::Ltr) => TextAlign::Right,
            (TextAlign::End, Direction::Rtl) => TextAlign::Left,
            (other, _) => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnicodeBidi {
    Normal,
    Embed,
    Isolate,
    BidiOverride,
    IsolateOverride,
    Plaintext,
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
pub enum WordBreak {
    Normal,
    BreakAll,
    KeepAll,
    /// Legacy value: lines break as `normal`, intrinsic sizes behave as `overflow-wrap: anywhere`.
    BreakWord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowWrap {
    Normal,
    BreakWord,
    Anywhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontKerning {
    Auto,
    Normal,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FontVariantNumeric(pub u8);

impl FontVariantNumeric {
    pub const TABULAR_NUMS: u8 = 1 << 0;
    pub const PROPORTIONAL_NUMS: u8 = 1 << 1;
    pub const LINING_NUMS: u8 = 1 << 2;
    pub const OLDSTYLE_NUMS: u8 = 1 << 3;
    pub const SLASHED_ZERO: u8 = 1 << 4;

    #[inline]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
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
    /// `auto` or `scroll`: painted like `Hidden`, but the cut content was meant to be reachable.
    Scroll,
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
    None,
    ScaleDown,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialShape {
    Circle,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
    Explicit(f32, Option<f32>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    pub shape: RadialShape,
    pub size: RadialSize,
    pub center_x: Length,
    pub center_y: Length,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackgroundImage {
    LinearGradient(LinearGradient),
    RadialGradient(RadialGradient),
    Url(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackgroundSize {
    Auto,
    Cover,
    Contain,
    Explicit(Length, Length),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackgroundPosition {
    pub x: Length,
    pub y: Length,
}

impl Default for BackgroundPosition {
    fn default() -> Self {
        Self {
            x: Length::Percent(0.0),
            y: Length::Percent(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundRepeat {
    Repeat,
    NoRepeat,
    RepeatX,
    RepeatY,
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
    pub translate_x_pct: f32,
    pub translate_y_pct: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotate_deg: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            translate_x: 0.0,
            translate_y: 0.0,
            translate_x_pct: 0.0,
            translate_y_pct: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate_deg: 0.0,
        }
    }
}

impl Transform2D {
    #[inline]
    pub fn resolved_translate(&self, box_w: f32, box_h: f32) -> (f32, f32) {
        (
            self.translate_x + box_w * (self.translate_x_pct / 100.0),
            self.translate_y + box_h * (self.translate_y_pct / 100.0),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    Line(i16),
    Span(u16),
}

#[derive(Debug, Clone, PartialEq)]
pub enum GridTrack {
    Px(f32),
    Fr(f32),
    Percent(f32),
    Auto,
    MinMax(Box<GridTrack>, Box<GridTrack>),
    RepeatAuto { fit: bool, tracks: Vec<GridTrack> },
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
    pub padding: EdgeLengths,
    pub border_top: BorderSide,
    pub border_right: BorderSide,
    pub border_bottom: BorderSide,
    pub border_left: BorderSide,
    pub border_radius: [Length; 4],
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
    pub z_index: i32,
    pub opacity: f32,
    pub visibility_hidden: bool,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub text_overflow_ellipsis: bool,
    pub aspect_ratio: Option<f32>,
    pub background_color: Option<Color>,
    pub background_image: Option<BackgroundImage>,
    pub background_size: BackgroundSize,
    pub background_position: BackgroundPosition,
    pub background_repeat: BackgroundRepeat,
    pub content: Option<String>,
    pub box_shadows: Vec<BoxShadow>,
    pub transform: Option<Transform2D>,
    pub print_color_adjust_exact: bool,
    pub color: Color,
    pub font_family: Arc<[String]>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_italic: bool,
    pub line_height: f32,
    pub text_align: TextAlign,
    /// First-line indent; percentages refer to the block's own content-box width.
    pub text_indent: Length,
    pub direction: Direction,
    pub unicode_bidi: UnicodeBidi,
    pub text_underline: bool,
    pub text_line_through: bool,
    pub text_transform: TextTransform,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub white_space: WhiteSpace,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub font_variant_numeric: FontVariantNumeric,
    pub font_kerning: FontKerning,
    pub font_feature_settings: Option<Arc<[([u8; 4], u32)]>>,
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
    pub grid_column_start: GridLine,
    pub grid_column_end: GridLine,
    pub grid_row_start: GridLine,
    pub grid_row_end: GridLine,
    pub grid_column_span: u16,
    pub grid_row_span: u16,
    pub border_collapse: BorderCollapse,
    pub border_spacing: f32,
    pub table_layout_fixed: bool,
    pub object_fit: ObjectFit,
    pub break_before: BreakValue,
    pub break_after: BreakValue,
    pub break_inside: BreakValue,
    pub orphans: u16,
    pub widows: u16,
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
            padding: EdgeLengths::default(),
            border_top: BorderSide::default(),
            border_right: BorderSide::default(),
            border_bottom: BorderSide::default(),
            border_left: BorderSide::default(),
            border_radius: [Length::Px(0.0); 4],
            top: Length::Auto,
            right: Length::Auto,
            bottom: Length::Auto,
            left: Length::Auto,
            z_index: 0,
            opacity: 1.0,
            visibility_hidden: false,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            text_overflow_ellipsis: false,
            aspect_ratio: None,
            background_color: None,
            background_image: None,
            background_size: BackgroundSize::Auto,
            background_position: BackgroundPosition::default(),
            background_repeat: BackgroundRepeat::Repeat,
            content: None,
            box_shadows: Vec::new(),
            transform: None,
            print_color_adjust_exact: false,
            color: Color::BLACK,
            font_family: default_font_family(),
            font_size: DEFAULT_ROOT_FONT_SIZE,
            font_weight: 400,
            font_italic: false,
            line_height: DEFAULT_ROOT_FONT_SIZE * 1.2,
            text_align: TextAlign::Start,
            text_indent: Length::Px(0.0),
            direction: Direction::Ltr,
            unicode_bidi: UnicodeBidi::Normal,
            text_underline: false,
            text_line_through: false,
            text_transform: TextTransform::None,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            font_variant_numeric: FontVariantNumeric::default(),
            font_kerning: FontKerning::Auto,
            font_feature_settings: None,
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
            grid_column_start: GridLine::Auto,
            grid_column_end: GridLine::Auto,
            grid_row_start: GridLine::Auto,
            grid_row_end: GridLine::Auto,
            grid_column_span: 1,
            grid_row_span: 1,
            border_collapse: BorderCollapse::Separate,
            border_spacing: 2.0,
            table_layout_fixed: false,
            object_fit: ObjectFit::Fill,
            break_before: BreakValue::Auto,
            break_after: BreakValue::Auto,
            break_inside: BreakValue::Auto,
            orphans: 2,
            widows: 2,
        }
    }
}

impl ComputedStyle {
    fn inherit_from(parent: &ComputedStyle) -> Self {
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
            padding: EdgeLengths::default(),
            border_top: BorderSide::default(),
            border_right: BorderSide::default(),
            border_bottom: BorderSide::default(),
            border_left: BorderSide::default(),
            border_radius: [Length::Px(0.0); 4],
            top: Length::Auto,
            right: Length::Auto,
            bottom: Length::Auto,
            left: Length::Auto,
            z_index: 0,
            opacity: 1.0,
            visibility_hidden: parent.visibility_hidden,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            text_overflow_ellipsis: false,
            aspect_ratio: None,
            background_color: None,
            background_image: None,
            background_size: BackgroundSize::Auto,
            background_position: BackgroundPosition::default(),
            background_repeat: BackgroundRepeat::Repeat,
            content: None,
            box_shadows: Vec::new(),
            transform: None,
            print_color_adjust_exact: parent.print_color_adjust_exact,
            color: parent.color,
            font_family: Arc::clone(&parent.font_family),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_italic: parent.font_italic,
            line_height: parent.line_height,
            text_align: parent.text_align,
            text_indent: parent.text_indent,
            direction: parent.direction,
            unicode_bidi: UnicodeBidi::Normal,
            text_underline: parent.text_underline,
            text_line_through: parent.text_line_through,
            text_transform: parent.text_transform,
            letter_spacing: parent.letter_spacing,
            word_spacing: parent.word_spacing,
            white_space: parent.white_space,
            word_break: parent.word_break,
            overflow_wrap: parent.overflow_wrap,
            font_variant_numeric: parent.font_variant_numeric,
            font_kerning: parent.font_kerning,
            font_feature_settings: parent.font_feature_settings.clone(),
            vertical_align: VerticalAlign::Baseline,
            list_style_type: parent.list_style_type,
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
            grid_column_start: GridLine::Auto,
            grid_column_end: GridLine::Auto,
            grid_row_start: GridLine::Auto,
            grid_row_end: GridLine::Auto,
            grid_column_span: 1,
            grid_row_span: 1,
            border_collapse: parent.border_collapse,
            border_spacing: parent.border_spacing,
            table_layout_fixed: false,
            object_fit: ObjectFit::Fill,
            break_before: BreakValue::Auto,
            break_after: BreakValue::Auto,
            break_inside: BreakValue::Auto,
            orphans: parent.orphans,
            widows: parent.widows,
        }
    }

    fn for_text_child(parent: &ComputedStyle) -> Self {
        let mut s = Self::inherit_from(parent);
        s.unicode_bidi = parent.unicode_bidi;
        s
    }

    #[inline]
    pub fn has_opentype_features(&self) -> bool {
        !self.font_variant_numeric.is_empty()
            || self.font_kerning != FontKerning::Auto
            || self.font_feature_settings.is_some()
    }

    #[inline]
    pub fn clips_overflow(&self) -> bool {
        self.overflow_x != Overflow::Visible || self.overflow_y != Overflow::Visible
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MarginContentPart {
    Literal(String),
    PageNumber,
    TotalPages,
}

/// Shares equal computed styles between elements: a style is large, and most elements of a long
/// document (paragraphs, table cells) have one of a few. Only the last styles seen are compared,
/// so the cost per element stays constant.
#[derive(Default)]
pub struct StyleCache {
    recent: Vec<Arc<ComputedStyle>>,
    next: usize,
    /// `(parent, style of its text children)`. Holding the parent keeps its address unique.
    text_children: Vec<(Arc<ComputedStyle>, Arc<ComputedStyle>)>,
    next_text_child: usize,
}

impl StyleCache {
    const CAPACITY: usize = 32;

    /// Returns an earlier style equal to `style`, or `style` itself.
    #[inline(never)]
    pub fn share(&mut self, style: ComputedStyle) -> Arc<ComputedStyle> {
        if let Some(found) = self.recent.iter().find(|s| ***s == style) {
            return Arc::clone(found);
        }
        let style = Arc::new(style);
        put_in_ring(&mut self.recent, &mut self.next, Arc::clone(&style));
        style
    }

    /// Style of the text directly inside an element with style `parent`.
    #[inline(never)]
    fn text_child(&mut self, parent: &Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        if is_plain_inline_style(parent) {
            return Arc::clone(parent);
        }
        if let Some((_, child)) = self.text_children.iter().find(|(p, _)| Arc::ptr_eq(p, parent)) {
            return Arc::clone(child);
        }
        let child = self.share(ComputedStyle::for_text_child(parent));
        put_in_ring(
            &mut self.text_children,
            &mut self.next_text_child,
            (Arc::clone(parent), Arc::clone(&child)),
        );
        child
    }
}

fn put_in_ring<T>(ring: &mut Vec<T>, next: &mut usize, item: T) {
    if ring.len() < StyleCache::CAPACITY {
        ring.push(item);
    } else {
        ring[*next] = item;
        *next = (*next + 1) % StyleCache::CAPACITY;
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageMarginBox {
    pub content: Vec<MarginContentPart>,
    pub font_size: Option<f32>,
    pub color: Option<Color>,
    pub font_family: Option<Vec<String>>,
    pub font_weight: Option<u16>,
    pub font_style_italic: Option<bool>,
}

impl PageMarginBox {
    pub fn eval_text(&self, page_num: usize, total_pages: usize) -> String {
        let mut out = String::new();
        for part in &self.content {
            match part {
                MarginContentPart::Literal(s) => out.push_str(s),
                MarginContentPart::PageNumber => {
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{page_num}"));
                }
                MarginContentPart::TotalPages => {
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{total_pages}"));
                }
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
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
    pub top_left: Option<PageMarginBox>,
    pub top_center: Option<PageMarginBox>,
    pub top_right: Option<PageMarginBox>,
    pub bottom_left: Option<PageMarginBox>,
    pub bottom_center: Option<PageMarginBox>,
    pub bottom_right: Option<PageMarginBox>,
}

impl PageRule {
    pub fn merge_from(&mut self, other: &PageRule) {
        if other.width_px.is_some() {
            self.width_px = other.width_px;
        }
        if other.height_px.is_some() {
            self.height_px = other.height_px;
        }
        if other.landscape.is_some() {
            self.landscape = other.landscape;
        }
        if other.margin_top.is_some() {
            self.margin_top = other.margin_top;
        }
        if other.margin_right.is_some() {
            self.margin_right = other.margin_right;
        }
        if other.margin_bottom.is_some() {
            self.margin_bottom = other.margin_bottom;
        }
        if other.margin_left.is_some() {
            self.margin_left = other.margin_left;
        }
        if other.top_left.is_some() {
            self.top_left = other.top_left.clone();
        }
        if other.top_center.is_some() {
            self.top_center = other.top_center.clone();
        }
        if other.top_right.is_some() {
            self.top_right = other.top_right.clone();
        }
        if other.bottom_left.is_some() {
            self.bottom_left = other.bottom_left.clone();
        }
        if other.bottom_center.is_some() {
            self.bottom_center = other.bottom_center.clone();
        }
        if other.bottom_right.is_some() {
            self.bottom_right = other.bottom_right.clone();
        }
    }

    pub fn has_margin_boxes(&self) -> bool {
        [
            &self.top_left,
            &self.top_center,
            &self.top_right,
            &self.bottom_left,
            &self.bottom_center,
            &self.bottom_right,
        ]
        .iter()
        .any(|b| b.as_ref().is_some_and(|m| !m.is_empty()))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageRuleSet {
    pub default: PageRule,
    pub first: Option<PageRule>,
    pub left: Option<PageRule>,
    pub right: Option<PageRule>,
}

impl PageRuleSet {
    pub fn resolved_for_page(&self, page_index: usize) -> PageRule {
        let mut out = self.default.clone();
        let side = if page_index % 2 == 0 {
            self.right.as_ref()
        } else {
            self.left.as_ref()
        };
        if let Some(s) = side {
            out.merge_from(s);
        }
        if page_index == 0 {
            if let Some(ref f) = self.first {
                out.merge_from(f);
            }
        }
        out
    }

    pub fn has_page_specific_rules(&self) -> bool {
        self.first.is_some() || self.left.is_some() || self.right.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceRule {
    pub family: String,
    pub weight: u16,
    pub weight_max: u16,
    pub italic: bool,
    pub data_base64: Option<String>,
    pub unicode_ranges: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyledNode {
    pub node: DomNode,
    pub style: Arc<ComputedStyle>,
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
    pub page_rules: PageRuleSet,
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
    has_var: bool,
}

#[derive(Debug, Clone)]
struct StyleRule {
    selectors: Vec<Selector>,
    declarations: Vec<Declaration>,
    origin: Origin,
    layer: Option<u32>,
    order: usize,
}

#[derive(Default)]
struct LayerRegistry {
    names: HashMap<String, u32>,
    next_id: u32,
}

impl LayerRegistry {
    fn register_named(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.names.get(name) {
            id
        } else {
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            self.names.insert(name.to_string(), id);
            id
        }
    }

    fn register_anon(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }
}

#[derive(Debug, Clone)]
struct PropertyDef {
    initial_value: Option<String>,
    inherits: bool,
}

type CascadeKey = (bool, u8, u32, Specificity, usize);

#[inline]
fn cascade_key_rule(
    important: bool,
    origin: Origin,
    layer: Option<u32>,
    spec: Specificity,
    order: usize,
) -> CascadeKey {
    if !important {
        let layer_rank = match origin {
            Origin::Author => match layer {
                Some(id) => id,
                None => u32::MAX - 1,
            },
            _ => 0,
        };
        (false, origin as u8, layer_rank, spec, order)
    } else {
        // CSS Cascade Level 5: for `!important`, UA > Inline > Author layered (earlier beats later) > Author unlayered.
        let (origin_rank, layer_rank) = match origin {
            Origin::Ua => (2u8, u32::MAX),
            Origin::Author => match layer {
                Some(id) => (0u8, (u32::MAX - 1).saturating_sub(id)),
                None => (0u8, 0u32),
            },
            Origin::Presentational => (0u8, 0u32),
        };
        (true, origin_rank, layer_rank, spec, order)
    }
}

#[inline]
fn cascade_key_inline(important: bool, order: usize) -> CascadeKey {
    if !important {
        (false, Origin::Author as u8, u32::MAX, Specificity(1, 0, 0, 0), order)
    } else {
        (true, 1u8, u32::MAX, Specificity(1, 0, 0, 0), order)
    }
}

#[derive(Debug, Clone)]
struct Selector {
    parts: Vec<(Option<Combinator>, CompoundSelector)>,
    pseudo_element: Option<PseudoElement>,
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
    pseudo_element: Option<PseudoElement>,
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
struct RelativeSelector {
    combinator: Combinator,
    selector: Selector,
}

#[derive(Debug, Clone)]
enum PseudoSelector {
    Root,
    FirstChild,
    LastChild,
    NthChild(i32, i32), // (a, b) for an + b
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    Has(Vec<RelativeSelector>),
    Unsupported,
}

#[derive(Clone, Copy)]
enum SiblingSlice<'a> {
    Styled(&'a [StyledNode]),
    Dom(&'a [DomNode]),
}

struct AncestorLink<'a> {
    parent: Option<&'a AncestorLink<'a>>,
    element: &'a ElementData,
    prev_siblings: SiblingSlice<'a>,
    elem_pos: i32,
    elem_total: i32,
}

#[derive(Clone, Copy)]
struct MatchCtx<'a> {
    el: &'a ElementData,
    prev_siblings: SiblingSlice<'a>,
    elem_pos: i32,
    elem_total: i32,
    ancestors: Option<&'a AncestorLink<'a>>,
    children: Option<&'a [DomNode]>,
    next_siblings: Option<&'a [DomNode]>,
    allow_has: bool,
}

#[derive(Debug, Clone, Copy)]
enum LineHeightHint {
    Ratio(f32),
    AbsolutePx(f32),
}

struct IndexedSelector {
    rule_idx: usize,
    sel_idx: usize,
    specificity: Specificity,
    fast_match: bool,
}

#[derive(Default)]
struct SelectorBuckets {
    by_id: HashMap<String, Vec<IndexedSelector>>,
    by_class: HashMap<String, Vec<IndexedSelector>>,
    by_tag: HashMap<String, Vec<IndexedSelector>>,
    universal: Vec<IndexedSelector>,
    is_empty: bool,
}

impl SelectorBuckets {
    fn new() -> Self {
        Self {
            is_empty: true,
            ..Self::default()
        }
    }

    fn insert(&mut self, bucket: SelectorBucket, entry: IndexedSelector) {
        self.is_empty = false;
        match bucket {
            SelectorBucket::Id(id) => self.by_id.entry(id).or_default().push(entry),
            SelectorBucket::Class(cls) => self.by_class.entry(cls).or_default().push(entry),
            SelectorBucket::Tag(tag) => self.by_tag.entry(tag).or_default().push(entry),
            SelectorBucket::Universal => self.universal.push(entry),
        }
    }
}

struct RuleIndex {
    ua_rules: &'static [StyleRule],
    author_rules: Vec<StyleRule>,
    normal: SelectorBuckets,
    before: SelectorBuckets,
    after: SelectorBuckets,
}

impl RuleIndex {
    fn new(ua_rules: &'static [StyleRule], author_rules: Vec<StyleRule>) -> Self {
        let mut idx = Self {
            ua_rules,
            author_rules,
            normal: SelectorBuckets::new(),
            before: SelectorBuckets::new(),
            after: SelectorBuckets::new(),
        };
        let ua_len = ua_rules.len();
        for (rule_idx, rule) in ua_rules.iter().enumerate() {
            idx.index_rule(rule_idx, rule);
        }
        let author_len = idx.author_rules.len();
        for i in 0..author_len {
            let rule_idx = ua_len + i;
            let selectors_len = idx.author_rules[i].selectors.len();
            for sel_idx in 0..selectors_len {
                let (pseudo_el, bucket, entry) = {
                    let sel = &idx.author_rules[i].selectors[sel_idx];
                    let (b, e) = classify_selector_bucket(rule_idx, sel_idx, sel);
                    (sel.pseudo_element, b, e)
                };
                idx.insert_bucket(pseudo_el, bucket, entry);
            }
        }
        idx
    }

    fn index_rule(&mut self, rule_idx: usize, rule: &StyleRule) {
        for (sel_idx, sel) in rule.selectors.iter().enumerate() {
            let (bucket, entry) = classify_selector_bucket(rule_idx, sel_idx, sel);
            self.insert_bucket(sel.pseudo_element, bucket, entry);
        }
    }

    fn insert_bucket(
        &mut self,
        pseudo_el: Option<PseudoElement>,
        bucket: SelectorBucket,
        entry: IndexedSelector,
    ) {
        match pseudo_el {
            None => self.normal.insert(bucket, entry),
            Some(PseudoElement::Before) => self.before.insert(bucket, entry),
            Some(PseudoElement::After) => self.after.insert(bucket, entry),
        }
    }

    #[inline]
    fn get_rule(&self, rule_idx: usize) -> &StyleRule {
        let ua_len = self.ua_rules.len();
        if rule_idx < ua_len {
            &self.ua_rules[rule_idx]
        } else {
            &self.author_rules[rule_idx - ua_len]
        }
    }
}

enum SelectorBucket {
    Id(String),
    Class(String),
    Tag(String),
    Universal,
}

fn classify_selector_bucket(
    rule_idx: usize,
    sel_idx: usize,
    sel: &Selector,
) -> (SelectorBucket, IndexedSelector) {
    let single_part = sel.parts.len() == 1;
    let last = &sel.parts.last().unwrap().1;
    let (bucket, fast_match) = if let Some(ref id) = last.id {
        let fast = single_part
            && last.tag.is_none()
            && last.classes.is_empty()
            && last.attrs.is_empty()
            && last.pseudos.is_empty();
        (SelectorBucket::Id(id.clone()), fast)
    } else if let Some(first_cls) = last.classes.first() {
        let fast = single_part
            && last.tag.is_none()
            && last.classes.len() == 1
            && last.attrs.is_empty()
            && last.pseudos.is_empty();
        (SelectorBucket::Class(first_cls.clone()), fast)
    } else if let Some(ref tag) = last.tag {
        let fast = single_part && last.attrs.is_empty() && last.pseudos.is_empty();
        (SelectorBucket::Tag(tag.clone()), fast)
    } else {
        let fast = single_part && last.attrs.is_empty() && last.pseudos.is_empty();
        (SelectorBucket::Universal, fast)
    };
    (
        bucket,
        IndexedSelector {
            rule_idx,
            sel_idx,
            specificity: sel.specificity,
            fast_match,
        },
    )
}

#[derive(Clone, Copy)]
enum DeclRef {
    Rule(usize, usize),
    Pres(usize),
    Inline(usize),
}

struct StyleScratch {
    rule_hits: Vec<(usize, Specificity)>,
    matched: Vec<(CascadeKey, DeclRef)>,
    normal_decls: Vec<DeclRef>,
    pres_decls: Vec<Declaration>,
    inline_decls: Vec<Declaration>,
    styles: StyleCache,
}

impl StyleScratch {
    fn new() -> Self {
        Self {
            rule_hits: Vec::with_capacity(16),
            matched: Vec::with_capacity(32),
            normal_decls: Vec::with_capacity(32),
            pres_decls: Vec::with_capacity(4),
            inline_decls: Vec::with_capacity(8),
            styles: StyleCache::default(),
        }
    }
}

static UA_RULES: OnceLock<Vec<StyleRule>> = OnceLock::new();

fn get_ua_rules() -> &'static [StyleRule] {
    UA_RULES.get_or_init(|| {
        let mut rules = Vec::new();
        let mut order = 0usize;
        let mut ua_page = PageRuleSet::default();
        let mut ua_fonts = Vec::new();
        let mut ua_layers = LayerRegistry::default();
        let mut ua_props = HashMap::new();
        let dummy_ctx = StyleContext {
            media_type: String::new(),
            media_features: Vec::new(),
            viewport_width_px: 0.0,
            viewport_height_px: 0.0,
        };
        parse_stylesheet(
            UA_CSS,
            Origin::Ua,
            &dummy_ctx,
            &mut order,
            &mut rules,
            &mut ua_page,
            &mut ua_fonts,
            &mut ua_layers,
            &mut ua_props,
        );
        rules
    })
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

pub fn compute_styles(body: &DomNode, stylesheets: &[String], ctx: &StyleContext) -> StyleOutput {
    compute_styles_owned_with_html(body.clone(), None, stylesheets, ctx)
}

pub fn compute_styles_with_html(
    body: &DomNode,
    html_el: Option<&ElementData>,
    stylesheets: &[String],
    ctx: &StyleContext,
) -> StyleOutput {
    compute_styles_owned_with_html(body.clone(), html_el, stylesheets, ctx)
}

pub fn compute_styles_owned(
    body: DomNode,
    stylesheets: &[String],
    ctx: &StyleContext,
) -> StyleOutput {
    compute_styles_owned_with_html(body, None, stylesheets, ctx)
}

pub fn compute_styles_owned_with_html(
    body: DomNode,
    html_el: Option<&ElementData>,
    stylesheets: &[String],
    ctx: &StyleContext,
) -> StyleOutput {
    // 1. Cached user-agent stylesheet.
    let ua_rules = get_ua_rules();
    let mut order = ua_rules.len();

    // 2. Author stylesheets (sharing @layer order & @property definitions across sheets).
    let mut author_rules = Vec::new();
    let mut page_rules = PageRuleSet::default();
    let mut font_faces = Vec::new();
    let mut layers = LayerRegistry::default();
    let mut properties: HashMap<String, PropertyDef> = HashMap::new();
    for sheet in stylesheets {
        parse_stylesheet(
            sheet,
            Origin::Author,
            ctx,
            &mut order,
            &mut author_rules,
            &mut page_rules,
            &mut font_faces,
            &mut layers,
            &mut properties,
        );
    }

    let index = RuleIndex::new(ua_rules, author_rules);

    // 3. Seed @property initial values & track non-inherited custom properties.
    let mut initial_vars: HashMap<String, String> = HashMap::new();
    let mut non_inherited_props: HashMap<String, String> = HashMap::new();
    for (name, def) in &properties {
        if let Some(ref init_val) = def.initial_value {
            initial_vars.insert(name.clone(), init_val.clone());
            if !def.inherits {
                non_inherited_props.insert(name.clone(), init_val.clone());
            }
        }
    }

    // 4. Compute styles for the `<html>` root element so `html { font-size: ...; --var: ... }`
    //    and `:root { ... }` apply cleanly and update `1rem` for the entire document.
    let synth_html = ElementData {
        tag: "html".to_string(),
        id: None,
        classes: Vec::new(),
        class_attr: ClassAttr::None,
        attrs: Vec::new(),
        svg_xml: None,
    };
    let html_elem = html_el.unwrap_or(&synth_html);
    let mut scratch = StyleScratch::new();
    let (html_style, html_lh, html_child_vars) = compute_html_root_style(
        html_elem,
        std::slice::from_ref(&body),
        &initial_vars,
        &non_inherited_props,
        &index,
        ctx,
        &mut order,
        &mut scratch,
    );
    let root_font_size = html_style.font_size;
    let html_link = AncestorLink {
        parent: None,
        element: html_elem,
        prev_siblings: SiblingSlice::Dom(&[]),
        elem_pos: 1,
        elem_total: 1,
    };

    // 5. Build styled tree recursively from `<body>`, moving DomNodes directly without cloning.
    let mut root = style_node_owned(
        body,
        &[],
        &[],
        1,
        1,
        Some(&html_link),
        &html_style,
        html_lh,
        &html_child_vars,
        &non_inherited_props,
        root_font_size,
        &index,
        ctx,
        &mut order,
        &mut scratch,
    );

    // Per CSS Backgrounds: if `<body>` has no background-color, propagate `<html>`'s canvas background.
    if root.style.background_color.is_none() && html_style.background_color.is_some() {
        let mut s = (*root.style).clone();
        s.background_color = html_style.background_color;
        root.style = Arc::new(s);
    }

    let page_rule = page_rules.default.clone();
    StyleOutput {
        root,
        page_rule,
        page_rules,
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
    /* Browsers use 8px. This engine has always placed content at the page margins. */
    margin: 0;
}
h1, h2, h3, h4, h5, h6 { break-after: avoid; }
h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }
h2 { font-size: 1.5em; font-weight: bold; margin: 0.83em 0; }
h3 { font-size: 1.17em; font-weight: bold; margin: 1em 0; }
h4 { font-weight: bold; margin: 1.33em 0; }
h5 { font-size: 0.83em; font-weight: bold; margin: 1.67em 0; }
h6 { font-size: 0.67em; font-weight: bold; margin: 2.33em 0; }
p { margin: 1em 0; }
blockquote { margin: 1em 40px; }
ul { list-style-type: disc; margin: 1em 0; padding-left: 40px; }
ol { list-style-type: decimal; margin: 1em 0; padding-left: 40px; }
ul ul, ul ol, ol ul, ol ol { margin-top: 0; margin-bottom: 0; }
ul ul, ol ul { list-style-type: circle; }
ul ul ul, ul ol ul, ol ul ul, ol ol ul { list-style-type: square; }
li { display: list-item; }
dl { margin: 1em 0; }
dd { margin-left: 40px; }
figure { margin: 1em 40px; }
b, strong { font-weight: bold; }
i, em { font-style: italic; }
u { text-decoration: underline; }
s, del { text-decoration: line-through; }
code, kbd, samp { font-family: monospace; }
pre { font-family: monospace; white-space: pre; margin: 1em 0; }
small { font-size: 0.8333em; }
sup { vertical-align: super; font-size: 0.8333em; }
sub { vertical-align: sub; font-size: 0.8333em; }
mark { background-color: yellow; color: black; }
a { color: #0000ee; text-decoration: underline; }
hr { border-top: 1px solid #ccc; margin: 8px 0; }
table { display: table; border-collapse: separate; border-spacing: 2px; text-indent: 0; }
thead { display: table-header-group; vertical-align: middle; }
tbody { display: table-row-group; vertical-align: middle; }
tfoot { display: table-footer-group; vertical-align: middle; }
tr { display: table-row; vertical-align: middle; }
th, td { display: table-cell; vertical-align: middle; padding: 1px; }
th { font-weight: bold; text-align: center; }
span, img, svg, br { display: inline; }
bdo { unicode-bidi: bidi-override; }
bdi { unicode-bidi: isolate; }
caption { display: table-caption; text-align: center; }
colgroup { display: table-column-group; }
col { display: table-column; }
details, summary { display: block; }
details:not([open]) > :not(summary) { display: none; }
[hidden] { display: none !important; }
input, select, textarea, button, progress, meter { display: inline-block; box-sizing: border-box; font-size: 13.33px; }
input, select, textarea, button { text-indent: 0; }
input[type="hidden"] { display: none !important; }
button, input[type="button"], input[type="submit"], input[type="reset"] { padding: 2px 8px; border: 1px solid #767676; border-radius: 3px; background-color: #efefef; color: #000000; text-align: center; }
input[type="text"], input[type="email"], input[type="number"], input[type="date"], input[type="password"], input[type="search"], input[type="tel"], input[type="url"], input:not([type]), select, textarea { padding: 2px 6px; border: 1px solid #767676; border-radius: 2px; background-color: #ffffff; color: #000000; }
input[type="checkbox"], input[type="radio"] { width: 13px; height: 13px; margin: 2px 4px; vertical-align: middle; }
progress, meter { width: 160px; height: 14px; vertical-align: middle; }
"#;

// ---------------------------------------------------------------------------
// Recursive tree styling
// ---------------------------------------------------------------------------

#[inline]
fn resolve_decl_ref<'a>(
    dref: DeclRef,
    index: &'a RuleIndex,
    pres: &'a [Declaration],
    inline: &'a [Declaration],
) -> &'a Declaration {
    match dref {
        DeclRef::Rule(r, d) => &index.get_rule(r).declarations[d],
        DeclRef::Pres(i) => &pres[i],
        DeclRef::Inline(i) => &inline[i],
    }
}

#[inline]
fn maybe_resolve_vars<'a>(decl: &'a Declaration, vars: &HashMap<String, String>) -> Cow<'a, str> {
    if !decl.has_var {
        Cow::Borrowed(decl.value.as_str())
    } else {
        resolve_vars(&decl.value, vars, 0)
    }
}

#[inline]
fn is_plain_inline_style(s: &ComputedStyle) -> bool {
    s.display == Display::Inline
        && s.position == Position::Static
        && s.width == Length::Auto
        && s.height == Length::Auto
        && s.min_width == Length::Auto
        && s.min_height == Length::Auto
        && s.max_width == Length::Auto
        && s.max_height == Length::Auto
        && s.padding == EdgeLengths::default()
        && s.margin == EdgeLengths::default()
        && s.border_top.width == 0.0
        && s.border_right.width == 0.0
        && s.border_bottom.width == 0.0
        && s.border_left.width == 0.0
        && s.background_color.is_none()
        && s.background_image.is_none()
        && s.vertical_align == VerticalAlign::Baseline
        && (s.opacity - 1.0).abs() < 0.001
        && s.transform.is_none()
        && s.box_shadows.is_empty()
}

#[inline]
fn record_bucket_hits(
    entries: &[IndexedSelector],
    index: &RuleIndex,
    mctx: MatchCtx<'_>,
    rule_hits: &mut Vec<(usize, Specificity)>,
) {
    for entry in entries {
        let matches = entry.fast_match
            || selector_matches_ctx(
                &index.get_rule(entry.rule_idx).selectors[entry.sel_idx],
                mctx,
            );
        if matches {
            if let Some(existing) = rule_hits.iter_mut().find(|(r, _)| *r == entry.rule_idx) {
                if entry.specificity > existing.1 {
                    existing.1 = entry.specificity;
                }
            } else {
                rule_hits.push((entry.rule_idx, entry.specificity));
            }
        }
    }
}

#[inline]
fn probe_buckets(
    buckets: &SelectorBuckets,
    index: &RuleIndex,
    mctx: MatchCtx<'_>,
    rule_hits: &mut Vec<(usize, Specificity)>,
) {
    if buckets.is_empty {
        return;
    }
    let el = mctx.el;
    if let Some(ref id) = el.id {
        if let Some(entries) = buckets.by_id.get(id.as_str()) {
            record_bucket_hits(entries, index, mctx, rule_hits);
        }
    }
    for cls in &el.classes {
        if let Some(entries) = buckets.by_class.get(cls.as_str()) {
            record_bucket_hits(entries, index, mctx, rule_hits);
        }
    }
    if let Some(entries) = buckets.by_tag.get(el.tag.as_str()) {
        record_bucket_hits(entries, index, mctx, rule_hits);
    }
    if !buckets.universal.is_empty() {
        record_bucket_hits(&buckets.universal, index, mctx, rule_hits);
    }
}

fn build_child_vars<'a>(
    own_vars: &'a Option<HashMap<String, String>>,
    parent_vars: &'a HashMap<String, String>,
    non_inherited_props: &HashMap<String, String>,
) -> Cow<'a, HashMap<String, String>> {
    let active = own_vars.as_ref().unwrap_or(parent_vars);
    if non_inherited_props.is_empty() || own_vars.is_none() {
        return Cow::Borrowed(active);
    }
    let needs_reset = non_inherited_props
        .iter()
        .any(|(k, init_v)| active.get(k) != Some(init_v));
    if !needs_reset {
        return Cow::Borrowed(active);
    }
    let mut next = active.clone();
    for (k, init_v) in non_inherited_props {
        next.insert(k.clone(), init_v.clone());
    }
    Cow::Owned(next)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn compute_html_root_style(
    html_el: &ElementData,
    html_children: &[DomNode],
    initial_vars: &HashMap<String, String>,
    non_inherited_props: &HashMap<String, String>,
    index: &RuleIndex,
    ctx: &StyleContext,
    order: &mut usize,
    scratch: &mut StyleScratch,
) -> (Arc<ComputedStyle>, LineHeightHint, HashMap<String, String>) {
    let default_style = ComputedStyle::default();
    let default_lh = LineHeightHint::Ratio(1.2);

    scratch.rule_hits.clear();
    scratch.matched.clear();
    scratch.normal_decls.clear();
    scratch.pres_decls.clear();
    scratch.inline_decls.clear();

    let mctx = MatchCtx {
        el: html_el,
        prev_siblings: SiblingSlice::Dom(&[]),
        elem_pos: 1,
        elem_total: 1,
        ancestors: None,
        children: Some(html_children),
        next_siblings: Some(&[]),
        allow_has: true,
    };
    probe_buckets(&index.normal, index, mctx, &mut scratch.rule_hits);

    for &(rule_idx, best_spec) in &scratch.rule_hits {
        let rule = index.get_rule(rule_idx);
        for (decl_idx, decl) in rule.declarations.iter().enumerate() {
            scratch.matched.push((
                cascade_key_rule(decl.important, rule.origin, rule.layer, best_spec, rule.order),
                DeclRef::Rule(rule_idx, decl_idx),
            ));
        }
    }

    if !html_el.attrs.is_empty() {
        let style_attr = presentational_declarations_into(html_el, &mut scratch.pres_decls);
        let mut pres_order = *order;
        for i in 0..scratch.pres_decls.len() {
            pres_order += 1;
            scratch.matched.push((
                cascade_key_rule(
                    false,
                    Origin::Presentational,
                    None,
                    Specificity(0, 0, 0, 0),
                    pres_order,
                ),
                DeclRef::Pres(i),
            ));
        }
        if let Some(style_attr) = style_attr {
            parse_declarations_into(style_attr, &mut scratch.inline_decls);
            for (i, decl) in scratch.inline_decls.iter().enumerate() {
                *order += 1;
                scratch.matched.push((
                    cascade_key_inline(decl.important, *order),
                    DeclRef::Inline(i),
                ));
            }
        }
    }

    scratch.matched.sort_by_key(|(key, _)| *key);

    let mut own_vars: Option<HashMap<String, String>> = None;
    for &(_, dref) in &scratch.matched {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name.starts_with("--") {
            let map = own_vars.get_or_insert_with(|| initial_vars.clone());
            let resolved = maybe_resolve_vars(decl, map).into_owned();
            map.insert(decl.name.clone(), resolved);
        } else {
            scratch.normal_decls.push(dref);
        }
    }
    let active_vars: &HashMap<String, String> = own_vars.as_ref().unwrap_or(initial_vars);

    let mut style = ComputedStyle::default();
    let mut lh_hint = default_lh;
    let vw = ctx.viewport_width_px;
    let vh = ctx.viewport_height_px;

    let mut font_size_resolved = style.font_size;
    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) = parse_font_size(
                &val,
                DEFAULT_ROOT_FONT_SIZE,
                DEFAULT_ROOT_FONT_SIZE,
                vw,
                vh,
            ) {
                font_size_resolved = fs;
            }
        } else if decl.name == "font" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) = extract_font_shorthand_size(
                &val,
                DEFAULT_ROOT_FONT_SIZE,
                DEFAULT_ROOT_FONT_SIZE,
                vw,
                vh,
            ) {
                font_size_resolved = fs;
            }
        }
    }
    style.font_size = font_size_resolved;
    let root_fs = style.font_size;

    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "color" {
            let val = maybe_resolve_vars(decl, active_vars);
            let trimmed = val.trim();
            if trimmed.eq_ignore_ascii_case("inherit") || trimmed.eq_ignore_ascii_case("initial") {
                style.color = Color::BLACK;
            } else if let Some(c) = parse_color(trimmed, Color::BLACK) {
                style.color = c;
            }
        } else if decl.name == "direction" {
            let val = maybe_resolve_vars(decl, active_vars);
            apply_direction(val.trim(), &mut style, &default_style);
        }
    }

    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" || decl.name == "color" || decl.name == "direction" {
            continue;
        }
        let val = maybe_resolve_vars(decl, active_vars);
        apply_declaration(
            &decl.name,
            &val,
            &mut style,
            &mut lh_hint,
            &default_style,
            default_lh,
            root_fs,
            vw,
            vh,
            Some(html_el),
        );
    }

    style.line_height = match lh_hint {
        LineHeightHint::Ratio(r) => style.font_size * r,
        LineHeightHint::AbsolutePx(px) => px,
    };

    let child_vars = build_child_vars(&own_vars, initial_vars, non_inherited_props).into_owned();
    (Arc::new(style), lh_hint, child_vars)
}

#[inline]
fn apply_direction(val: &str, style: &mut ComputedStyle, parent: &ComputedStyle) {
    let mut kw_buf = [0u8; 32];
    style.direction = match lower_keyword(val, &mut kw_buf) {
        "ltr" => Direction::Ltr,
        "rtl" => Direction::Rtl,
        "inherit" => parent.direction,
        _ => style.direction,
    };
}

fn is_replaced_or_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "img" | "br" | "hr" | "svg" | "input" | "meta" | "link" | "head" | "script" | "style"
    )
}

/// Resolves a `::before` or `::after` pseudo-element for `el`, returning `Some(StyledNode)`
/// only when matched rules specify a non-`none`/`normal` `content` property and `display != none`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn resolve_pseudo_node(
    pseudo: PseudoElement,
    mctx: MatchCtx<'_>,
    host_style: &Arc<ComputedStyle>,
    host_lh: LineHeightHint,
    host_vars: &HashMap<String, String>,
    root_font_size: f32,
    index: &RuleIndex,
    ctx: &StyleContext,
    scratch: &mut StyleScratch,
) -> Option<StyledNode> {
    let el = mctx.el;
    let buckets = match pseudo {
        PseudoElement::Before => &index.before,
        PseudoElement::After => &index.after,
    };
    if buckets.is_empty {
        return None;
    }

    scratch.rule_hits.clear();
    scratch.matched.clear();
    scratch.normal_decls.clear();
    scratch.pres_decls.clear();
    scratch.inline_decls.clear();

    probe_buckets(buckets, index, mctx, &mut scratch.rule_hits);
    if scratch.rule_hits.is_empty() {
        return None;
    }

    for &(rule_idx, best_spec) in &scratch.rule_hits {
        let rule = index.get_rule(rule_idx);
        for (decl_idx, decl) in rule.declarations.iter().enumerate() {
            scratch.matched.push((
                cascade_key_rule(decl.important, rule.origin, rule.layer, best_spec, rule.order),
                DeclRef::Rule(rule_idx, decl_idx),
            ));
        }
    }
    scratch.matched.sort_by_key(|(key, _)| *key);

    let mut own_vars: Option<HashMap<String, String>> = None;
    for &(_, dref) in &scratch.matched {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name.starts_with("--") {
            let map = own_vars.get_or_insert_with(|| host_vars.clone());
            let resolved = maybe_resolve_vars(decl, map).into_owned();
            map.insert(decl.name.clone(), resolved);
        } else {
            scratch.normal_decls.push(dref);
        }
    }
    let active_vars: &HashMap<String, String> = own_vars.as_ref().unwrap_or(host_vars);

    let mut style = ComputedStyle::inherit_from(host_style);
    let mut lh_hint = host_lh;
    let vw = ctx.viewport_width_px;
    let vh = ctx.viewport_height_px;

    let mut font_size_resolved = style.font_size;
    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) = parse_font_size(&val, host_style.font_size, root_font_size, vw, vh) {
                font_size_resolved = fs;
            }
        } else if decl.name == "font" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) =
                extract_font_shorthand_size(&val, host_style.font_size, root_font_size, vw, vh)
            {
                font_size_resolved = fs;
            }
        }
    }
    style.font_size = font_size_resolved;

    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "color" {
            let val = maybe_resolve_vars(decl, active_vars);
            let trimmed = val.trim();
            if trimmed.eq_ignore_ascii_case("inherit") {
                style.color = host_style.color;
            } else if trimmed.eq_ignore_ascii_case("initial") {
                style.color = Color::BLACK;
            } else if let Some(c) = parse_color(trimmed, host_style.color) {
                style.color = c;
            }
        } else if decl.name == "direction" {
            let val = maybe_resolve_vars(decl, active_vars);
            apply_direction(val.trim(), &mut style, host_style);
        }
    }

    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" || decl.name == "color" || decl.name == "direction" {
            continue;
        }
        let val = maybe_resolve_vars(decl, active_vars);
        apply_declaration(
            &decl.name,
            &val,
            &mut style,
            &mut lh_hint,
            host_style,
            host_lh,
            root_font_size,
            vw,
            vh,
            Some(el),
        );
    }

    let text = style.content.clone()?;
    if style.display == Display::None {
        return None;
    }

    style.line_height = match lh_hint {
        LineHeightHint::Ratio(r) => style.font_size * r,
        LineHeightHint::AbsolutePx(px) => px,
    };
    finalize_border_side(&mut style.border_top);
    finalize_border_side(&mut style.border_right);
    finalize_border_side(&mut style.border_bottom);
    finalize_border_side(&mut style.border_left);

    let style_arc = scratch.styles.share(style);
    let children = if text.is_empty() {
        Vec::new()
    } else {
        let text_style = scratch.styles.text_child(&style_arc);
        vec![StyledNode {
            node: DomNode {
                kind: DomNodeKind::Text(text),
                children: Vec::new(),
            },
            style: text_style,
            children: Vec::new(),
        }]
    };

    let tag = match pseudo {
        PseudoElement::Before => "::before",
        PseudoElement::After => "::after",
    };

    Some(StyledNode {
        node: DomNode {
            kind: DomNodeKind::Element(ElementData {
                tag: tag.to_string(),
                id: None,
                classes: Vec::new(),
                class_attr: ClassAttr::None,
                attrs: Vec::new(),
                svg_xml: None,
            }),
            children: Vec::new(),
        },
        style: style_arc,
        children,
    })
}

#[allow(clippy::too_many_arguments)]
fn style_node_owned(
    mut node: DomNode,
    prev_siblings: &[StyledNode],
    next_siblings: &[DomNode],
    elem_pos: i32,
    elem_total: i32,
    ancestors: Option<&AncestorLink<'_>>,
    parent_style: &Arc<ComputedStyle>,
    parent_lh: LineHeightHint,
    parent_vars: &HashMap<String, String>,
    non_inherited_props: &HashMap<String, String>,
    root_font_size: f32,
    index: &RuleIndex,
    ctx: &StyleContext,
    order: &mut usize,
    scratch: &mut StyleScratch,
) -> StyledNode {
    if matches!(node.kind, DomNodeKind::Text(_)) {
        node.children.clear();
        let style = scratch.styles.text_child(parent_style);
        return StyledNode {
            node,
            style,
            children: Vec::new(),
        };
    }

    let raw_children = std::mem::take(&mut node.children);
    let DomNodeKind::Element(ref el) = node.kind else {
        unreachable!()
    };

    scratch.rule_hits.clear();
    scratch.matched.clear();
    scratch.normal_decls.clear();
    scratch.pres_decls.clear();
    scratch.inline_decls.clear();

    let mctx = MatchCtx {
        el,
        prev_siblings: SiblingSlice::Styled(prev_siblings),
        elem_pos,
        elem_total,
        ancestors,
        children: Some(&raw_children),
        next_siblings: Some(next_siblings),
        allow_has: true,
    };

    // Probe indexed rule buckets: id, classes, tag, universal.
    probe_buckets(&index.normal, index, mctx, &mut scratch.rule_hits);

    for &(rule_idx, best_spec) in &scratch.rule_hits {
        let rule = index.get_rule(rule_idx);
        for (decl_idx, decl) in rule.declarations.iter().enumerate() {
            scratch.matched.push((
                cascade_key_rule(decl.important, rule.origin, rule.layer, best_spec, rule.order),
                DeclRef::Rule(rule_idx, decl_idx),
            ));
        }
    }

    // HTML presentational attributes & inline `style="..."` (both live exclusively in `el.attrs`).
    let cell_table = if matches!(el.tag.as_str(), "td" | "th") {
        let mut link = ancestors;
        while let Some(l) = link.filter(|l| l.element.tag != "table") {
            link = l.parent;
        }
        link.map(|l| l.element)
    } else {
        None
    };
    if !el.attrs.is_empty() || cell_table.is_some() {
        if let Some(table) = cell_table {
            table_cell_declarations_into(table, &mut scratch.pres_decls);
        }
        let style_attr = presentational_declarations_into(el, &mut scratch.pres_decls);
        let mut pres_order = *order;
        for i in 0..scratch.pres_decls.len() {
            pres_order += 1;
            scratch.matched.push((
                cascade_key_rule(
                    false,
                    Origin::Presentational,
                    None,
                    Specificity(0, 0, 0, 0),
                    pres_order,
                ),
                DeclRef::Pres(i),
            ));
        }

        if let Some(style_attr) = style_attr {
            parse_declarations_into(style_attr, &mut scratch.inline_decls);
            for (i, decl) in scratch.inline_decls.iter().enumerate() {
                *order += 1;
                scratch.matched.push((
                    cascade_key_inline(decl.important, *order),
                    DeclRef::Inline(i),
                ));
            }
        }
    }

    // Sort ascending so later entries override earlier ones.
    scratch.matched.sort_by_key(|(key, _)| *key);

    // Phase A: custom properties (--*), copy-on-write over `parent_vars`.
    let mut own_vars: Option<HashMap<String, String>> = None;
    for &(_, dref) in &scratch.matched {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name.starts_with("--") {
            let map = own_vars.get_or_insert_with(|| parent_vars.clone());
            let resolved = maybe_resolve_vars(decl, map).into_owned();
            map.insert(decl.name.clone(), resolved);
        } else {
            scratch.normal_decls.push(dref);
        }
    }
    let active_vars: &HashMap<String, String> = own_vars.as_ref().unwrap_or(parent_vars);

    let mut style = ComputedStyle::inherit_from(parent_style);
    if el.tag == "body" && ancestors.is_none() {
        style.display = Display::Block;
    }
    let mut lh_hint = parent_lh;

    let vw = ctx.viewport_width_px;
    let vh = ctx.viewport_height_px;

    // Phase B: resolve font-size first so `em` units on this element use its own font-size.
    let mut font_size_resolved = style.font_size;
    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) = parse_font_size(&val, parent_style.font_size, root_font_size, vw, vh)
            {
                font_size_resolved = fs;
            }
        } else if decl.name == "font" {
            let val = maybe_resolve_vars(decl, active_vars);
            if let Some(fs) =
                extract_font_shorthand_size(&val, parent_style.font_size, root_font_size, vw, vh)
            {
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

    // Phase C: resolve `color` and `direction` before other properties so `currentColor`
    // and logical properties (`margin-inline-start`, etc.) see this element's computed values.
    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "color" {
            let val = maybe_resolve_vars(decl, active_vars);
            let trimmed = val.trim();
            if trimmed.eq_ignore_ascii_case("inherit") {
                style.color = parent_style.color;
            } else if trimmed.eq_ignore_ascii_case("initial") {
                style.color = Color::BLACK;
            } else if let Some(c) = parse_color(trimmed, parent_style.color) {
                style.color = c;
            }
        } else if decl.name == "direction" {
            let val = maybe_resolve_vars(decl, active_vars);
            apply_direction(val.trim(), &mut style, parent_style);
        }
    }

    // Phase D: apply all remaining declarations in cascade order.
    for &dref in &scratch.normal_decls {
        let decl = resolve_decl_ref(dref, index, &scratch.pres_decls, &scratch.inline_decls);
        if decl.name == "font-size" || decl.name == "color" || decl.name == "direction" {
            continue;
        }
        let val = maybe_resolve_vars(decl, active_vars);
        apply_declaration(
            &decl.name,
            &val,
            &mut style,
            &mut lh_hint,
            parent_style,
            parent_lh,
            next_root_fs,
            vw,
            vh,
            Some(el),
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

    let style_arc = scratch.styles.share(style);
    let child_vars_cow = build_child_vars(&own_vars, parent_vars, non_inherited_props);
    let child_vars: &HashMap<String, String> = child_vars_cow.as_ref();

    // Synthesize `::before` and `::after` pseudo-elements BEFORE consuming `raw_children` so
    // `:has(...)` on pseudo hosts works too, while structural pseudos on real children are unaffected.
    let (before_node, after_node) =
        if !is_replaced_or_void_tag(&el.tag) && style_arc.display != Display::None {
            let b = if !index.before.is_empty {
                resolve_pseudo_node(
                    PseudoElement::Before,
                    mctx,
                    &style_arc,
                    lh_hint,
                    child_vars,
                    next_root_fs,
                    index,
                    ctx,
                    scratch,
                )
            } else {
                None
            };
            let a = if !index.after.is_empty {
                resolve_pseudo_node(
                    PseudoElement::After,
                    mctx,
                    &style_arc,
                    lh_hint,
                    child_vars,
                    next_root_fs,
                    index,
                    ctx,
                    scratch,
                )
            } else {
                None
            };
            (b, a)
        } else {
            (None, None)
        };

    // Recurse into children.
    let extra_cap = usize::from(before_node.is_some()) + usize::from(after_node.is_some());
    let mut styled_children = Vec::with_capacity(raw_children.len() + extra_cap);
    if !raw_children.is_empty() {
        let child_elem_total = raw_children
            .iter()
            .filter(|c| matches!(c.kind, DomNodeKind::Element(_)))
            .count() as i32;
        let link = AncestorLink {
            parent: ancestors,
            element: el,
            prev_siblings: SiblingSlice::Styled(prev_siblings),
            elem_pos,
            elem_total,
        };
        let mut child_elem_pos = 0i32;

        let closed_details = el.tag == "details" && el.attr("open").is_none();
        let mut child_iter = raw_children.into_iter();
        while let Some(mut child) = child_iter.next() {
            if matches!(child.kind, DomNodeKind::Text(_)) {
                if closed_details {
                    continue;
                }
                child.children.clear();
                styled_children.push(StyledNode {
                    node: child,
                    style: scratch.styles.text_child(&style_arc),
                    children: Vec::new(),
                });
            } else {
                child_elem_pos += 1;
                let styled_child = style_node_owned(
                    child,
                    &styled_children,
                    child_iter.as_slice(),
                    child_elem_pos,
                    child_elem_total,
                    Some(&link),
                    &style_arc,
                    lh_hint,
                    child_vars,
                    non_inherited_props,
                    next_root_fs,
                    index,
                    ctx,
                    order,
                    scratch,
                );
                styled_children.push(styled_child);
            }
        }
    }

    if let Some(b) = before_node {
        styled_children.insert(0, b);
    }
    if let Some(a) = after_node {
        styled_children.push(a);
    }

    StyledNode {
        node,
        style: style_arc,
        children: styled_children,
    }
}

fn finalize_border_side(side: &mut BorderSide) {
    if side.style == BorderStyle::None {
        side.width = 0.0;
    }
}

/// Number in a table's `border` attribute; `<table border>` means 1.
fn table_border_attr(table: &ElementData) -> Option<f32> {
    let v = table.attr("border")?.trim();
    if v.is_empty() {
        return Some(1.0);
    }
    v.parse::<f32>().ok().filter(|n| *n > 0.0)
}

/// What the `cellpadding` and `border` attributes of a table give its cells.
fn table_cell_declarations_into(table: &ElementData, out: &mut Vec<Declaration>) {
    let mut push = |name: &str, value: String| {
        out.push(Declaration {
            name: name.to_string(),
            value,
            important: false,
            has_var: false,
        });
    };
    if let Some(pad) = table.attr("cellpadding").and_then(|v| v.trim().parse::<f32>().ok()) {
        push("padding", format!("{}px", pad.max(0.0)));
    }
    if table_border_attr(table).is_some() {
        push("border", "1px solid #808080".to_string());
    }
}

fn presentational_declarations_into<'a>(
    el: &'a ElementData,
    out: &mut Vec<Declaration>,
) -> Option<&'a str> {
    let mut style_attr: Option<&'a str> = None;
    let is_table = el.tag == "table";
    let is_cell = matches!(el.tag.as_str(), "td" | "th");
    let mut push = |name: &str, value: String| {
        out.push(Declaration {
            name: name.to_string(),
            value,
            important: false,
            has_var: false,
        });
    };

    for (k, v) in &el.attrs {
        match k.as_str() {
            "style" => {
                if style_attr.is_none() {
                    style_attr = Some(v.as_str());
                }
            }
            "bgcolor" => {
                let t = v.trim();
                if !t.is_empty() {
                    push("background-color", t.to_string());
                }
            }
            // A table's `align` places the table, not its text.
            "align" if is_table => {
                let t = v.trim();
                if t.eq_ignore_ascii_case("center") || t.eq_ignore_ascii_case("right") {
                    push("margin-left", "auto".to_string());
                }
                if t.eq_ignore_ascii_case("center") {
                    push("margin-right", "auto".to_string());
                }
            }
            "align" => {
                let t = v.trim();
                if t.eq_ignore_ascii_case("left")
                    || t.eq_ignore_ascii_case("center")
                    || t.eq_ignore_ascii_case("right")
                    || t.eq_ignore_ascii_case("justify")
                {
                    push("text-align", t.to_ascii_lowercase());
                }
            }
            "dir" => {
                let t = v.trim();
                if t.eq_ignore_ascii_case("rtl") {
                    push("direction", "rtl".to_string());
                } else if t.eq_ignore_ascii_case("ltr") {
                    push("direction", "ltr".to_string());
                } else if t.eq_ignore_ascii_case("auto") {
                    push("unicode-bidi", "plaintext".to_string());
                }
            }
            // List marker types; `type="a"` and `type="A"` differ, so case matters for `<ol>`.
            "type" if matches!(el.tag.as_str(), "ol" | "ul" | "li") => {
                let t = v.trim();
                let list_style = match t {
                    "1" => "decimal",
                    "a" => "lower-alpha",
                    "A" => "upper-alpha",
                    "i" => "lower-roman",
                    "I" => "upper-roman",
                    _ if t.eq_ignore_ascii_case("disc") => "disc",
                    _ if t.eq_ignore_ascii_case("circle") => "circle",
                    _ if t.eq_ignore_ascii_case("square") => "square",
                    _ if t.eq_ignore_ascii_case("none") => "none",
                    _ => "",
                };
                if !list_style.is_empty() {
                    push("list-style-type", list_style.to_string());
                }
            }
            "valign" => {
                let t = v.trim();
                if t.eq_ignore_ascii_case("top")
                    || t.eq_ignore_ascii_case("middle")
                    || t.eq_ignore_ascii_case("bottom")
                    || t.eq_ignore_ascii_case("baseline")
                {
                    push("vertical-align", t.to_ascii_lowercase());
                }
            }
            "width" => {
                let t = v.trim();
                if !t.is_empty() {
                    let val = if t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                        format!("{t}px")
                    } else {
                        t.to_string()
                    };
                    push("width", val);
                }
            }
            "height" => {
                let t = v.trim();
                if !t.is_empty() {
                    let val = if t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                        format!("{t}px")
                    } else {
                        t.to_string()
                    };
                    push("height", val);
                }
            }
            "border" if is_table => {
                if let Some(n) = table_border_attr(el) {
                    push("border", format!("{n}px solid #808080"));
                }
            }
            "cellspacing" if is_table => {
                if let Ok(n) = v.trim().parse::<f32>() {
                    push("border-spacing", format!("{n}px"));
                }
            }
            "colspan" if is_cell => {
                if let Ok(n) = v.trim().parse::<u16>() {
                    if n > 0 {
                        push("grid-column", format!("span {n}"));
                    }
                }
            }
            "rowspan" if is_cell => {
                if let Ok(n) = v.trim().parse::<u16>() {
                    if n > 0 {
                        push("grid-row", format!("span {n}"));
                    }
                }
            }
            _ => {}
        }
    }
    style_attr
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

#[allow(clippy::too_many_arguments)]
fn parse_stylesheet(
    input: &str,
    origin: Origin,
    ctx: &StyleContext,
    order: &mut usize,
    out_rules: &mut Vec<StyleRule>,
    page_rules: &mut PageRuleSet,
    font_faces: &mut Vec<FontFaceRule>,
    layers: &mut LayerRegistry,
    properties: &mut HashMap<String, PropertyDef>,
) {
    let cleaned = strip_css_comments(input);
    let mut parser = StylesheetParser {
        origin,
        ctx,
        order,
        out_rules,
        page_rules,
        font_faces,
        layers,
        properties,
    };
    parser.parse_block(&cleaned, None, None, 0);
}

struct StylesheetParser<'a> {
    origin: Origin,
    ctx: &'a StyleContext,
    order: &'a mut usize,
    out_rules: &'a mut Vec<StyleRule>,
    page_rules: &'a mut PageRuleSet,
    font_faces: &'a mut Vec<FontFaceRule>,
    layers: &'a mut LayerRegistry,
    properties: &'a mut HashMap<String, PropertyDef>,
}

impl<'a> StylesheetParser<'a> {
    fn resolve_layer_name(prefix: Option<&str>, name: &str) -> String {
        match prefix {
            Some(p) if !p.is_empty() => format!("{p}.{name}"),
            _ => name.to_string(),
        }
    }

    fn emit_rule(&mut self, sel_str: &str, declarations: Vec<Declaration>, layer: Option<u32>) {
        if declarations.is_empty() {
            return;
        }
        let selectors = parse_selector_list(sel_str);
        if selectors.is_empty() {
            return;
        }
        *self.order += 1;
        self.out_rules.push(StyleRule {
            selectors,
            declarations,
            origin: self.origin,
            layer,
            order: *self.order,
        });
    }

    fn parse_block(
        &mut self,
        input: &str,
        layer: Option<u32>,
        layer_prefix: Option<&str>,
        depth: usize,
    ) {
        if depth > MAX_NESTING_DEPTH {
            return;
        }
        let bytes = input.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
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
                    if b == b'\\' && j + 1 < len {
                        j += 1 + char_len_at(input, j + 1);
                        continue;
                    }
                    if let Some(q) = quote {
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
                let (at_name, at_args) = split_at_header(header);
                if bytes[j] == b';' {
                    if at_name.eq_ignore_ascii_case("layer") {
                        for raw_name in split_top_level(at_args, b',') {
                            let lname = raw_name.trim();
                            if !lname.is_empty() {
                                let full = Self::resolve_layer_name(layer_prefix, lname);
                                self.layers.register_named(&full);
                            }
                        }
                    }
                    i = j + 1;
                    continue;
                }
                let (block, next_i) = read_balanced_braces(input, j);
                i = next_i;

                if at_name.eq_ignore_ascii_case("media") {
                    if eval_media_query_list(at_args, self.ctx) {
                        self.parse_block(block, layer, layer_prefix, depth + 1);
                    }
                } else if at_name.eq_ignore_ascii_case("layer") {
                    let trimmed_name = at_args.trim();
                    if trimmed_name.is_empty() {
                        let lid = self.layers.register_anon();
                        self.parse_block(block, Some(lid), layer_prefix, depth + 1);
                    } else {
                        let full = Self::resolve_layer_name(layer_prefix, trimmed_name);
                        let lid = self.layers.register_named(&full);
                        self.parse_block(block, Some(lid), Some(&full), depth + 1);
                    }
                } else if at_name.eq_ignore_ascii_case("property") {
                    parse_property_rule(at_args, block, self.properties);
                } else if at_name.eq_ignore_ascii_case("page") {
                    apply_page_rule_for_selector(at_args, block, self.page_rules, self.ctx);
                } else if at_name.eq_ignore_ascii_case("font-face") {
                    if let Some(ff) = parse_font_face(block) {
                        self.font_faces.push(ff);
                    }
                } else if at_name.eq_ignore_ascii_case("supports") {
                    self.parse_block(block, layer, layer_prefix, depth + 1);
                }
                continue;
            }

            // Regular rule: selector list { declarations / nested rules }
            let sel_start = i;
            let mut quote: Option<u8> = None;
            let mut j = sel_start;
            while j < len {
                let b = bytes[j];
                if b == b'\\' && j + 1 < len {
                    j += 1 + char_len_at(input, j + 1);
                    continue;
                }
                if let Some(q) = quote {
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
            let (body_str, next_i) = read_balanced_braces(input, j);
            i = next_i;

            if sel_str.is_empty() {
                continue;
            }
            self.parse_rule_body(sel_str, body_str, layer, layer_prefix, depth);
        }
    }

    #[inline(never)]
    fn parse_rule_body(
        &mut self,
        parent_sel: &str,
        body: &str,
        layer: Option<u32>,
        layer_prefix: Option<&str>,
        depth: usize,
    ) {
        // Fast path: flat rule body with no `{` (no nested rules or nested at-rules).
        if !body.as_bytes().contains(&b'{') {
            let declarations = parse_declarations(body);
            self.emit_rule(parent_sel, declarations, layer);
            return;
        }
        if depth > MAX_NESTING_DEPTH {
            return;
        }

        let bytes = body.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut pending_decls: Vec<Declaration> = Vec::new();

        while i < len {
            while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b';') {
                i += 1;
            }
            if i >= len {
                break;
            }

            // Nested at-rule inside a style rule (`@media`, `@supports`, `@layer`)
            if bytes[i] == b'@' {
                let header_start = i + 1;
                let mut quote: Option<u8> = None;
                let mut j = header_start;
                while j < len {
                    let b = bytes[j];
                    if b == b'\\' && j + 1 < len {
                        j += 1 + char_len_at(body, j + 1);
                        continue;
                    }
                    if let Some(q) = quote {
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
                let header = body[header_start..j].trim();
                let (at_name, at_args) = split_at_header(header);
                if bytes[j] == b';' {
                    i = j + 1;
                    continue;
                }
                let (nested_body, next_i) = read_balanced_braces(body, j);
                i = next_i;

                if !pending_decls.is_empty() {
                    let decls = std::mem::take(&mut pending_decls);
                    self.emit_rule(parent_sel, decls, layer);
                }

                if at_name.eq_ignore_ascii_case("media") {
                    if eval_media_query_list(at_args, self.ctx) {
                        self.parse_rule_body(
                            parent_sel,
                            nested_body,
                            layer,
                            layer_prefix,
                            depth + 1,
                        );
                    }
                } else if at_name.eq_ignore_ascii_case("supports") {
                    self.parse_rule_body(
                        parent_sel,
                        nested_body,
                        layer,
                        layer_prefix,
                        depth + 1,
                    );
                } else if at_name.eq_ignore_ascii_case("layer") {
                    let trimmed_name = at_args.trim();
                    let (lid, next_prefix_owned) = if trimmed_name.is_empty() {
                        (self.layers.register_anon(), None)
                    } else {
                        let full = Self::resolve_layer_name(layer_prefix, trimmed_name);
                        let id = self.layers.register_named(&full);
                        (id, Some(full))
                    };
                    self.parse_rule_body(
                        parent_sel,
                        nested_body,
                        Some(lid),
                        next_prefix_owned.as_deref().or(layer_prefix),
                        depth + 1,
                    );
                }
                continue;
            }

            // Scan until top-level `;` (declaration) or `{` (nested rule).
            let item_start = i;
            let mut paren = 0usize;
            let mut quote: Option<u8> = None;
            let mut j = item_start;
            while j < len {
                let b = bytes[j];
                if b == b'\\' && j + 1 < len {
                    j += 1 + char_len_at(body, j + 1);
                    continue;
                }
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                    j += 1;
                    continue;
                }
                match b {
                    b'"' | b'\'' => quote = Some(b),
                    b'(' => paren += 1,
                    b')' => paren = paren.saturating_sub(1),
                    b';' | b'{' if paren == 0 => break,
                    _ => {}
                }
                j += 1;
            }

            if j < len && bytes[j] == b'{' {
                let child_sel = body[item_start..j].trim();
                let (nested_body, next_i) = read_balanced_braces(body, j);
                i = next_i;

                if !pending_decls.is_empty() {
                    let decls = std::mem::take(&mut pending_decls);
                    self.emit_rule(parent_sel, decls, layer);
                }
                if !child_sel.is_empty() && depth < MAX_NESTING_DEPTH {
                    let combined = desugar_nested_selector(parent_sel, child_sel);
                    if !combined.is_empty() {
                        self.parse_rule_body(&combined, nested_body, layer, layer_prefix, depth + 1);
                    }
                }
            } else {
                let decl_slice = &body[item_start..j];
                parse_single_declaration(decl_slice, &mut pending_decls);
                i = if j < len { j + 1 } else { len };
            }
        }

        if !pending_decls.is_empty() {
            self.emit_rule(parent_sel, pending_decls, layer);
        }
    }
}

#[inline]
fn char_len_at(s: &str, idx: usize) -> usize {
    s.get(idx..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

fn contains_top_level_amp(s: &str) -> bool {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < len {
        let b = bytes[i];
        if b == b'\\' && i + 1 < len {
            i += 1 + char_len_at(s, i + 1);
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'&' => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn replace_top_level_amp(s: &str, replacement: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + replacement.len());
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < len {
        let b = bytes[i];
        if b == b'\\' && i + 1 < len {
            let step = 1 + char_len_at(s, i + 1);
            out.push_str(&s[i..i + step]);
            i += step;
            continue;
        }
        if let Some(q) = quote {
            let step = char_len_at(s, i);
            out.push_str(&s[i..i + step]);
            if b == q {
                quote = None;
            }
            i += step;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'&' {
            out.push_str(replacement);
            i += 1;
            continue;
        }
        let step = char_len_at(s, i);
        out.push_str(&s[i..i + step]);
        i += step;
    }
    out
}

fn desugar_nested_selector(parent_sel: &str, child_sel: &str) -> String {
    let parents: Vec<&str> = split_top_level(parent_sel, b',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let children: Vec<&str> = split_top_level(child_sel, b',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parents.is_empty() || children.is_empty() {
        return String::new();
    }

    let mut out: Vec<String> = Vec::new();
    if parents.len().saturating_mul(children.len()) <= 16 {
        for p in &parents {
            for c in &children {
                if contains_top_level_amp(c) {
                    out.push(replace_top_level_amp(c, p));
                } else {
                    out.push(format!("{p} {c}"));
                }
            }
        }
    } else {
        let wrapped = format!(":is({parent_sel})");
        for c in &children {
            if contains_top_level_amp(c) {
                out.push(replace_top_level_amp(c, &wrapped));
            } else {
                out.push(format!("{wrapped} {c}"));
            }
        }
    }
    out.join(", ")
}

fn parse_property_rule(
    prop_name_raw: &str,
    block: &str,
    properties: &mut HashMap<String, PropertyDef>,
) {
    let prop_name = prop_name_raw.trim();
    if !prop_name.starts_with("--") {
        return;
    }
    let mut initial_value: Option<String> = None;
    let mut inherits = true;
    for raw_decl in split_top_level(block, b';') {
        let trimmed = raw_decl.trim();
        let Some(colon_idx) = trimmed.find(':') else {
            continue;
        };
        let key = trimmed[..colon_idx].trim();
        let val = trimmed[colon_idx + 1..].trim();
        if key.eq_ignore_ascii_case("initial-value") {
            initial_value = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("inherits") {
            if val.eq_ignore_ascii_case("false") {
                inherits = false;
            } else if val.eq_ignore_ascii_case("true") {
                inherits = true;
            }
        }
    }
    properties.insert(
        prop_name.to_string(),
        PropertyDef {
            initial_value,
            inherits,
        },
    );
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
        if b == b'\\' && i + 1 < len {
            i += 1 + char_len_at(input, i + 1);
            continue;
        }
        if let Some(q) = quote {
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
    parse_declarations_into(input, &mut out);
    out
}

fn parse_single_declaration(raw_decl: &str, out: &mut Vec<Declaration>) {
    let trimmed = raw_decl.trim();
    if trimmed.is_empty() {
        return;
    }
    let Some(colon_idx) = trimmed.find(':') else {
        return;
    };
    let raw_name = trimmed[..colon_idx].trim();
    let raw_val = trimmed[colon_idx + 1..].trim();
    let is_custom = raw_name.starts_with("--");
    if raw_name.is_empty() || (!is_custom && raw_val.is_empty()) {
        return;
    }
    let name = if is_custom {
        raw_name.to_string()
    } else {
        raw_name.to_ascii_lowercase()
    };
    let (value, important) = strip_important(raw_val);
    let has_var = contains_ascii_ci(value, "var(");
    out.push(Declaration {
        name,
        value: value.to_string(),
        important,
        has_var,
    });
}

fn parse_declarations_into(input: &str, out: &mut Vec<Declaration>) {
    for raw_decl in split_top_level(input, b';') {
        parse_single_declaration(raw_decl, out);
    }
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

#[derive(Clone, Copy)]
enum MediaCmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

fn eval_media_cmp(lhs: f32, op: MediaCmp, rhs: f32) -> bool {
    match op {
        MediaCmp::Lt => lhs < rhs - 0.001,
        MediaCmp::Le => lhs <= rhs + 0.01,
        MediaCmp::Gt => lhs > rhs + 0.001,
        MediaCmp::Ge => lhs >= rhs - 0.01,
        MediaCmp::Eq => (lhs - rhs).abs() <= 0.01,
    }
}

fn media_feature_value(name: &str, ctx: &StyleContext) -> Option<f32> {
    if name.eq_ignore_ascii_case("width") {
        Some(ctx.viewport_width_px)
    } else if name.eq_ignore_ascii_case("height") {
        Some(ctx.viewport_height_px)
    } else {
        None
    }
}

fn eval_media_range(expr: &str, ctx: &StyleContext) -> Option<bool> {
    // Tokenize into operands and comparison operators (`<=`, `>=`, `<`, `>`, `=`).
    let bytes = expr.as_bytes();
    let len = bytes.len();
    let mut operands: Vec<&str> = Vec::new();
    let mut ops: Vec<MediaCmp> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut paren = 0usize;

    while i < len {
        match bytes[i] {
            b'(' => {
                paren += 1;
                i += 1;
            }
            b')' => {
                paren = paren.saturating_sub(1);
                i += 1;
            }
            b'<' | b'>' | b'=' if paren == 0 => {
                operands.push(expr[start..i].trim());
                let (op, step) = if bytes[i] == b'<' && i + 1 < len && bytes[i + 1] == b'=' {
                    (MediaCmp::Le, 2)
                } else if bytes[i] == b'>' && i + 1 < len && bytes[i + 1] == b'=' {
                    (MediaCmp::Ge, 2)
                } else if bytes[i] == b'<' {
                    (MediaCmp::Lt, 1)
                } else if bytes[i] == b'>' {
                    (MediaCmp::Gt, 1)
                } else {
                    (MediaCmp::Eq, 1)
                };
                ops.push(op);
                i += step;
                start = i;
            }
            _ => i += 1,
        }
    }
    if ops.is_empty() {
        return None;
    }
    operands.push(expr[start..].trim());

    let parse_len = |s: &str| {
        parse_length_px(
            s,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
    };

    if ops.len() == 1 && operands.len() == 2 {
        if let Some(actual) = media_feature_value(operands[0], ctx) {
            let rhs = parse_len(operands[1])?;
            return Some(eval_media_cmp(actual, ops[0], rhs));
        }
        if let Some(actual) = media_feature_value(operands[1], ctx) {
            let lhs = parse_len(operands[0])?;
            return Some(eval_media_cmp(lhs, ops[0], actual));
        }
        return Some(false);
    }

    if ops.len() == 2 && operands.len() == 3 {
        let actual = media_feature_value(operands[1], ctx)?;
        let v1 = parse_len(operands[0])?;
        let v2 = parse_len(operands[2])?;
        return Some(eval_media_cmp(v1, ops[0], actual) && eval_media_cmp(actual, ops[1], v2));
    }

    Some(false)
}

fn eval_media_feature(expr: &str, ctx: &StyleContext) -> bool {
    let mut trimmed = expr.trim();
    while trimmed.starts_with('(') && trimmed.ends_with(')') {
        let (inner, after) = read_balanced_parens(trimmed, 0);
        if after == trimmed.len() {
            trimmed = inner.trim();
        } else {
            break;
        }
    }
    if !trimmed.contains(':') {
        if let Some(res) = eval_media_range(trimmed, ctx) {
            return res;
        }
        let name = trimmed.to_ascii_lowercase();
        return ctx
            .media_features
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&name));
    }
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    let name = trimmed[..colon].trim().to_ascii_lowercase();
    let val = trimmed[colon + 1..].trim();

    match name.as_str() {
        "width" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| (ctx.viewport_width_px - px).abs() <= 0.01),
        "height" => parse_length_px(
            val,
            DEFAULT_ROOT_FONT_SIZE,
            DEFAULT_ROOT_FONT_SIZE,
            ctx.viewport_width_px,
            ctx.viewport_height_px,
        )
        .map_or(false, |px| (ctx.viewport_height_px - px).abs() <= 0.01),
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

fn apply_page_rule_for_selector(
    selector: &str,
    block: &str,
    pages: &mut PageRuleSet,
    ctx: &StyleContext,
) {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        apply_page_rule(block, &mut pages.default, ctx);
        return;
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            apply_page_rule(block, &mut pages.default, ctx);
        } else if p.eq_ignore_ascii_case(":first") {
            let target = pages.first.get_or_insert_with(PageRule::default);
            apply_page_rule(block, target, ctx);
        } else if p.eq_ignore_ascii_case(":left") {
            let target = pages.left.get_or_insert_with(PageRule::default);
            apply_page_rule(block, target, ctx);
        } else if p.eq_ignore_ascii_case(":right") {
            let target = pages.right.get_or_insert_with(PageRule::default);
            apply_page_rule(block, target, ctx);
        }
        // Named pages or unknown pseudo-pages are ignored so they never overwrite global `@page`.
    }
}

fn apply_page_rule(block: &str, page: &mut PageRule, ctx: &StyleContext) {
    // Separate nested `@top-*` / `@bottom-*` margin box blocks from top-level `@page` declarations.
    let bytes = block.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut top_level_decls = String::with_capacity(block.len());

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        if bytes[i] == b'@' {
            let name_start = i + 1;
            let mut j = name_start;
            while j < len && bytes[j] != b'{' && bytes[j] != b';' {
                j += 1;
            }
            if j >= len {
                break;
            }
            let at_name = block[name_start..j].trim();
            if bytes[j] == b';' {
                i = j + 1;
                continue;
            }
            let (inner, next_i) = read_balanced_braces(block, j);
            i = next_i;
            let parsed_box = parse_page_margin_box(inner, ctx);
            if at_name.eq_ignore_ascii_case("top-left") {
                page.top_left = Some(parsed_box);
            } else if at_name.eq_ignore_ascii_case("top-center") {
                page.top_center = Some(parsed_box);
            } else if at_name.eq_ignore_ascii_case("top-right") {
                page.top_right = Some(parsed_box);
            } else if at_name.eq_ignore_ascii_case("bottom-left") {
                page.bottom_left = Some(parsed_box);
            } else if at_name.eq_ignore_ascii_case("bottom-center") {
                page.bottom_center = Some(parsed_box);
            } else if at_name.eq_ignore_ascii_case("bottom-right") {
                page.bottom_right = Some(parsed_box);
            }
            continue;
        }
        // Scan one declaration up to `;` (respecting quotes/parens) or next `@` after `;`
        let start = i;
        let mut quote: Option<u8> = None;
        let mut paren_depth: i32 = 0;
        while i < len {
            let b = bytes[i];
            if b == b'\\' && i + 1 < len {
                i += 1 + char_len_at(block, i + 1);
                continue;
            }
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            match b {
                b'"' | b'\'' => {
                    quote = Some(b);
                    i += 1;
                }
                b'(' => {
                    paren_depth += 1;
                    i += 1;
                }
                b')' => {
                    paren_depth = (paren_depth - 1).max(0);
                    i += 1;
                }
                b';' if paren_depth == 0 => {
                    i += 1;
                    break;
                }
                b'@' if paren_depth == 0 => {
                    break;
                }
                _ => i += 1,
            }
        }
        top_level_decls.push_str(&block[start..i]);
        if !top_level_decls.ends_with(';') {
            top_level_decls.push(';');
        }
    }

    for decl in parse_declarations(&top_level_decls) {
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

fn parse_page_margin_box(block: &str, ctx: &StyleContext) -> PageMarginBox {
    let mut mbox = PageMarginBox::default();
    for decl in parse_declarations(block) {
        let val = decl.value.trim();
        match decl.name.as_str() {
            "content" => {
                mbox.content = parse_margin_box_content(val);
            }
            "font-size" => {
                mbox.font_size = parse_length_px(
                    val,
                    DEFAULT_ROOT_FONT_SIZE,
                    DEFAULT_ROOT_FONT_SIZE,
                    ctx.viewport_width_px,
                    ctx.viewport_height_px,
                );
            }
            "color" => {
                mbox.color = parse_color(val, Color::BLACK);
            }
            "font-family" => {
                let fams: Vec<String> = val
                    .split(',')
                    .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !fams.is_empty() {
                    mbox.font_family = Some(fams);
                }
            }
            "font-weight" => {
                mbox.font_weight = parse_font_weight(val, 400);
            }
            "font-style" => {
                let low = val.to_ascii_lowercase();
                if low == "italic" || low == "oblique" {
                    mbox.font_style_italic = Some(true);
                } else if low == "normal" {
                    mbox.font_style_italic = Some(false);
                }
            }
            _ => {}
        }
    }
    mbox
}

fn parse_margin_box_content(val: &str) -> Vec<MarginContentPart> {
    let trimmed = val.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("normal")
    {
        return Vec::new();
    }
    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut parts = Vec::new();

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let mut s = String::new();
            while i < len && bytes[i] != q {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 1;
                    let ch = trimmed[i..].chars().next().unwrap_or('\0');
                    s.push(ch);
                    i += ch.len_utf8();
                } else {
                    let ch = trimmed[i..].chars().next().unwrap_or('\0');
                    s.push(ch);
                    i += ch.len_utf8();
                }
            }
            if i < len && bytes[i] == q {
                i += 1;
            }
            if !s.is_empty() {
                parts.push(MarginContentPart::Literal(s));
            }
        } else {
            // Look for `counter(page)` or `counter(pages)`
            let start = i;
            while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'"' && bytes[i] != b'\'' {
                if bytes[i] == b'(' {
                    while i < len && bytes[i] != b')' {
                        i += 1;
                    }
                    if i < len {
                        i += 1;
                    }
                    break;
                }
                i += 1;
            }
            let tok = trimmed[start..i].trim();
            if tok.len() > 8 && tok[..8].eq_ignore_ascii_case("counter(") && tok.ends_with(')') {
                let inner = tok[8..tok.len() - 1].trim();
                let cname = inner.split(',').next().unwrap_or("").trim();
                if cname.eq_ignore_ascii_case("page") {
                    parts.push(MarginContentPart::PageNumber);
                } else if cname.eq_ignore_ascii_case("pages") {
                    parts.push(MarginContentPart::TotalPages);
                }
            }
        }
    }
    parts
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

/// Parses CSS `@font-face` `unicode-range` (e.g. `U+0000-00FF, U+0131, U+04??`)
/// into inclusive `(start, end)` Unicode scalar codepoint ranges.
pub fn parse_unicode_range(val: &str) -> Vec<(u32, u32)> {
    let mut ranges = Vec::new();
    for part in val.split(',') {
        let tok = part.trim();
        let body = if let Some(rest) = tok.strip_prefix("U+").or_else(|| tok.strip_prefix("u+")) {
            rest.trim()
        } else {
            continue;
        };
        if body.is_empty() || body.len() > 13 {
            continue;
        }
        if body.contains('?') {
            if body.len() > 6
                || !body
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'?')
            {
                continue;
            }
            let mut lo = 0u32;
            let mut hi = 0u32;
            for b in body.bytes() {
                lo <<= 4;
                hi <<= 4;
                if b == b'?' {
                    hi |= 0xF;
                } else {
                    let v = (b as char).to_digit(16).unwrap_or(0);
                    lo |= v;
                    hi |= v;
                }
            }
            if lo <= hi && hi <= 0x10_FFFF {
                ranges.push((lo, hi));
            }
        } else if let Some((a, b)) = body.split_once('-') {
            let a = a.trim();
            let b = b.trim();
            if a.len() <= 6 && b.len() <= 6 {
                if let (Ok(lo), Ok(hi)) = (u32::from_str_radix(a, 16), u32::from_str_radix(b, 16)) {
                    if lo <= hi && hi <= 0x10_FFFF {
                        ranges.push((lo, hi));
                    }
                }
            }
        } else if body.len() <= 6 {
            if let Ok(cp) = u32::from_str_radix(body, 16) {
                if cp <= 0x10_FFFF {
                    ranges.push((cp, cp));
                }
            }
        }
    }
    ranges
}

fn parse_font_face_weight_range(val: &str) -> Option<(u16, u16)> {
    let mut iter = val.split_whitespace();
    let first = parse_font_weight(iter.next()?, 400)?;
    if let Some(second_tok) = iter.next() {
        if let Some(second) = parse_font_weight(second_tok, 400) {
            return Some(if first <= second {
                (first, second)
            } else {
                (second, first)
            });
        }
    }
    Some((first, first))
}

fn parse_font_face(block: &str) -> Option<FontFaceRule> {
    let mut family = String::new();
    let mut weight = 400u16;
    let mut weight_max = 400u16;
    let mut italic = false;
    let mut data_base64 = None;
    let mut unicode_ranges = Vec::new();

    for decl in parse_declarations(block) {
        let val = decl.value.trim();
        match decl.name.as_str() {
            "font-family" => {
                family = unquote(val).to_string();
            }
            "font-weight" => {
                if let Some((wmin, wmax)) = parse_font_face_weight_range(val) {
                    weight = wmin;
                    weight_max = wmax;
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
            "unicode-range" => {
                unicode_ranges = parse_unicode_range(val);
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
        weight_max,
        italic,
        data_base64,
        unicode_ranges,
    })
}

fn extract_data_url_base64(src: &str) -> Option<String> {
    for part in split_top_level(src, b',') {
        let p = part.trim();
        let mut search = p;
        while let Some(pos) = find_ascii_ci(search, "url(") {
            let paren_idx = pos + 3;
            let (url_inner, after) = read_balanced_parens(search, paren_idx);
            let unq = unquote(url_inner.trim());
            if unq
                .as_bytes()
                .get(..5)
                .is_some_and(|pref| pref.eq_ignore_ascii_case(b"data:"))
            {
                if let Some(marker) = find_ascii_ci(unq, ";base64,") {
                    let b64 = unq[marker + 8..].trim();
                    if !b64.is_empty() {
                        return Some(b64.to_string());
                    }
                }
            }
            if after >= search.len() {
                break;
            }
            search = &search[after..];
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

    // Pseudo-elements (`::before` / `::after`) are only valid on the rightmost compound selector.
    for (_, c) in &parts[..parts.len() - 1] {
        if c.pseudo_element.is_some() {
            return None;
        }
    }
    let pseudo_element = parts.last().and_then(|(_, c)| c.pseudo_element);

    let mut ids = 0u16;
    let mut classes = 0u16;
    let mut tags = 0u16;
    for (_, c) in &parts {
        add_compound_specificity(c, &mut ids, &mut classes, &mut tags);
    }

    Some(Selector {
        parts,
        pseudo_element,
        specificity: Specificity(0, ids, classes, tags),
    })
}

fn add_compound_specificity(c: &CompoundSelector, ids: &mut u16, cls: &mut u16, tags: &mut u16) {
    if c.tag.is_some() {
        *tags = tags.saturating_add(1);
    }
    if c.pseudo_element.is_some() {
        *tags = tags.saturating_add(1);
    }
    if c.id.is_some() {
        *ids = ids.saturating_add(1);
    }
    *cls = cls.saturating_add(c.classes.len() as u16);
    *cls = cls.saturating_add(c.attrs.len() as u16);
    for p in &c.pseudos {
        match p {
            PseudoSelector::Where(_) => {
                // CSS Selectors Level 4: `:where()` always has zero specificity.
            }
            PseudoSelector::Is(list) | PseudoSelector::Not(list) => {
                if let Some(max_s) = list.iter().map(|s| s.specificity).max() {
                    *ids = ids.saturating_add(max_s.1);
                    *cls = cls.saturating_add(max_s.2);
                    *tags = tags.saturating_add(max_s.3);
                }
            }
            PseudoSelector::Has(list) => {
                if let Some(max_s) = list.iter().map(|r| r.selector.specificity).max() {
                    *ids = ids.saturating_add(max_s.1);
                    *cls = cls.saturating_add(max_s.2);
                    *tags = tags.saturating_add(max_s.3);
                }
            }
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

fn parse_relative_selector_list(input: &str) -> Vec<RelativeSelector> {
    split_top_level(input, b',')
        .into_iter()
        .filter_map(|part| {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (combinator, rest) = match trimmed.as_bytes()[0] {
                b'>' => (Combinator::Child, trimmed[1..].trim_start()),
                b'+' => (Combinator::AdjacentSibling, trimmed[1..].trim_start()),
                b'~' => (Combinator::GeneralSibling, trimmed[1..].trim_start()),
                _ => (Combinator::Descendant, trimmed),
            };
            let selector = parse_selector(rest)?;
            Some(RelativeSelector {
                combinator,
                selector,
            })
        })
        .collect()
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
                sel.classes.push(ident.into_owned());
                matched_any = true;
                i = next_i;
            }
            b'#' => {
                i += 1;
                let (ident, next_i) = read_css_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                sel.id = Some(ident.into_owned());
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
                if i + 1 < len && bytes[i + 1] == b':' {
                    i += 2;
                    let (name, next_i) = read_css_ident(input, i);
                    i = next_i;
                    if name.eq_ignore_ascii_case("before") {
                        sel.pseudo_element = Some(PseudoElement::Before);
                    } else if name.eq_ignore_ascii_case("after") {
                        sel.pseudo_element = Some(PseudoElement::After);
                    } else {
                        sel.pseudos.push(PseudoSelector::Unsupported);
                    }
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
                            let list = parse_selector_list(arg);
                            if list.is_empty() {
                                PseudoSelector::Unsupported
                            } else {
                                PseudoSelector::Not(list)
                            }
                        } else if name.eq_ignore_ascii_case("is") {
                            let list = parse_selector_list(arg);
                            if list.is_empty() {
                                PseudoSelector::Unsupported
                            } else {
                                PseudoSelector::Is(list)
                            }
                        } else if name.eq_ignore_ascii_case("where") {
                            let list = parse_selector_list(arg);
                            if list.is_empty() {
                                PseudoSelector::Unsupported
                            } else {
                                PseudoSelector::Where(list)
                            }
                        } else if name.eq_ignore_ascii_case("has") {
                            let list = parse_relative_selector_list(arg);
                            if list.is_empty() {
                                PseudoSelector::Unsupported
                            } else {
                                PseudoSelector::Has(list)
                            }
                        } else {
                            PseudoSelector::Unsupported
                        };
                        sel.pseudos.push(pseudo);
                    } else if name.eq_ignore_ascii_case("before") {
                        sel.pseudo_element = Some(PseudoElement::Before);
                    } else if name.eq_ignore_ascii_case("after") {
                        sel.pseudo_element = Some(PseudoElement::After);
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

/// Reads a CSS identifier starting at `start`, decoding CSS backslash escapes
/// (`\<char>` such as `\/`, `\.`, `\:`, `\[`, `\]`, `\#`, `\%`, `\(`, `\)`,
/// and `\<1..6 hex>[optional single whitespace]`).
fn read_css_ident(input: &str, start: usize) -> (Cow<'_, str>, usize) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = start;
    let mut owned: Option<String> = None;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 >= len || matches!(bytes[i + 1], b'\n' | b'\r' | b'\x0c') {
                break;
            }
            let buf = owned.get_or_insert_with(|| input[start..i].to_string());
            i += 1;
            if bytes[i].is_ascii_hexdigit() {
                let hex_start = i;
                let mut hex_count = 0;
                while i < len && hex_count < 6 && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                    hex_count += 1;
                }
                let ch = u32::from_str_radix(&input[hex_start..i], 16)
                    .ok()
                    .and_then(|cp| if cp == 0 { None } else { char::from_u32(cp) })
                    .unwrap_or('\u{FFFD}');
                buf.push(ch);
                // CSS Syntax §4.3.7: consume one optional trailing whitespace (CRLF counts as one).
                if i < len && bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                    i += 2;
                } else if i < len && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'\x0c') {
                    i += 1;
                }
            } else {
                let step = char_len_at(input, i);
                buf.push_str(&input[i..i + step]);
                i += step;
            }
        } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80 {
            let step = if b >= 0x80 { char_len_at(input, i) } else { 1 };
            if let Some(ref mut buf) = owned {
                buf.push_str(&input[i..i + step]);
            }
            i += step;
        } else {
            break;
        }
    }

    match owned {
        Some(s) => (Cow::Owned(s), i),
        None => (Cow::Borrowed(&input[start..i]), i),
    }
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
        if b == b'\\' && i + 1 < len {
            i += 1 + char_len_at(input, i + 1);
            continue;
        }
        if let Some(q) = quote {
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
    let len = bytes.len();
    let mut quote: Option<u8> = None;
    let mut k = start + 1;
    let mut close = None;
    while k < len {
        let b = bytes[k];
        if b == b'\\' && k + 1 < len {
            k += 1 + char_len_at(input, k + 1);
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            k += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b']' => {
                close = Some(k);
                break;
            }
            _ => {}
        }
        k += 1;
    }
    let close = close?;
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

fn selector_matches_ctx(sel: &Selector, mctx: MatchCtx<'_>) -> bool {
    selector_matches_scoped(sel, mctx, false)
}

fn selector_matches_scoped(sel: &Selector, mctx: MatchCtx<'_>, require_top_anchor: bool) -> bool {
    let mut part_idx = sel.parts.len();
    if part_idx == 0 {
        return false;
    }
    part_idx -= 1;

    if !compound_matches(&sel.parts[part_idx].1, mctx) {
        return false;
    }

    let mut cur_anc = mctx.ancestors;
    let mut cur_prev_siblings = mctx.prev_siblings;
    let mut cur_elem_pos = mctx.elem_pos;
    let mut cur_elem_total = mctx.elem_total;

    while part_idx > 0 {
        let comb = sel.parts[part_idx].0.unwrap_or(Combinator::Descendant);
        let prev_compound = &sel.parts[part_idx - 1].1;
        part_idx -= 1;

        match comb {
            Combinator::Child => {
                let Some(parent) = cur_anc else {
                    return false;
                };
                let pctx = MatchCtx {
                    el: parent.element,
                    prev_siblings: parent.prev_siblings,
                    elem_pos: parent.elem_pos,
                    elem_total: parent.elem_total,
                    ancestors: parent.parent,
                    children: None,
                    next_siblings: None,
                    allow_has: false,
                };
                if !compound_matches(prev_compound, pctx) {
                    return false;
                }
                cur_anc = parent.parent;
                cur_prev_siblings = parent.prev_siblings;
                cur_elem_pos = parent.elem_pos;
                cur_elem_total = parent.elem_total;
            }
            Combinator::Descendant => {
                let mut found = false;
                while let Some(parent) = cur_anc {
                    let next_anc = parent.parent;
                    let anchor_ok = !(part_idx == 0 && require_top_anchor && next_anc.is_some());
                    if anchor_ok {
                        let pctx = MatchCtx {
                            el: parent.element,
                            prev_siblings: parent.prev_siblings,
                            elem_pos: parent.elem_pos,
                            elem_total: parent.elem_total,
                            ancestors: next_anc,
                            children: None,
                            next_siblings: None,
                            allow_has: false,
                        };
                        if compound_matches(prev_compound, pctx) {
                            cur_anc = next_anc;
                            cur_prev_siblings = parent.prev_siblings;
                            cur_elem_pos = parent.elem_pos;
                            cur_elem_total = parent.elem_total;
                            found = true;
                            break;
                        }
                    }
                    cur_anc = next_anc;
                }
                if !found {
                    return false;
                }
            }
            Combinator::AdjacentSibling => {
                let Some((p_el, next_slice)) = prev_element_sibling(cur_prev_siblings) else {
                    return false;
                };
                let p_pos = cur_elem_pos - 1;
                let sctx = MatchCtx {
                    el: p_el,
                    prev_siblings: next_slice,
                    elem_pos: p_pos,
                    elem_total: cur_elem_total,
                    ancestors: cur_anc,
                    children: None,
                    next_siblings: None,
                    allow_has: false,
                };
                if !compound_matches(prev_compound, sctx) {
                    return false;
                }
                cur_prev_siblings = next_slice;
                cur_elem_pos = p_pos;
            }
            Combinator::GeneralSibling => {
                let mut slice = cur_prev_siblings;
                let mut pos = cur_elem_pos;
                let mut found = false;
                while let Some((p_el, next_slice)) = prev_element_sibling(slice) {
                    pos -= 1;
                    let sctx = MatchCtx {
                        el: p_el,
                        prev_siblings: next_slice,
                        elem_pos: pos,
                        elem_total: cur_elem_total,
                        ancestors: cur_anc,
                        children: None,
                        next_siblings: None,
                        allow_has: false,
                    };
                    if compound_matches(prev_compound, sctx) {
                        cur_prev_siblings = next_slice;
                        cur_elem_pos = pos;
                        found = true;
                        break;
                    }
                    slice = next_slice;
                }
                if !found {
                    return false;
                }
            }
        }
    }

    if require_top_anchor && cur_anc.is_some() {
        return false;
    }

    true
}

fn prev_element_sibling<'a>(slice: SiblingSlice<'a>) -> Option<(&'a ElementData, SiblingSlice<'a>)> {
    match slice {
        SiblingSlice::Styled(s) => {
            let mut i = s.len();
            while i > 0 {
                i -= 1;
                if let DomNodeKind::Element(ref el) = s[i].node.kind {
                    return Some((el, SiblingSlice::Styled(&s[..i])));
                }
            }
            None
        }
        SiblingSlice::Dom(s) => {
            let mut i = s.len();
            while i > 0 {
                i -= 1;
                if let DomNodeKind::Element(ref el) = s[i].kind {
                    return Some((el, SiblingSlice::Dom(&s[..i])));
                }
            }
            None
        }
    }
}

fn match_subtree_for_has(
    sel: &Selector,
    nodes: &[DomNode],
    ancestors: Option<&AncestorLink<'_>>,
    require_top_anchor: bool,
) -> bool {
    let elem_total = nodes
        .iter()
        .filter(|n| matches!(n.kind, DomNodeKind::Element(_)))
        .count() as i32;
    let mut elem_pos = 0i32;

    for (idx, node) in nodes.iter().enumerate() {
        let DomNodeKind::Element(ref el) = node.kind else {
            continue;
        };
        elem_pos += 1;
        let prev = SiblingSlice::Dom(&nodes[..idx]);
        let mctx = MatchCtx {
            el,
            prev_siblings: prev,
            elem_pos,
            elem_total,
            ancestors,
            children: None,
            next_siblings: None,
            allow_has: false,
        };
        if selector_matches_scoped(sel, mctx, require_top_anchor) {
            return true;
        }
        if !node.children.is_empty() {
            let link = AncestorLink {
                parent: ancestors,
                element: el,
                prev_siblings: prev,
                elem_pos,
                elem_total,
            };
            if match_subtree_for_has(sel, &node.children, Some(&link), require_top_anchor) {
                return true;
            }
        }
    }
    false
}

fn relative_selector_matches(rel: &RelativeSelector, mctx: MatchCtx<'_>) -> bool {
    if !mctx.allow_has {
        return false;
    }
    match rel.combinator {
        Combinator::Descendant => {
            let Some(children) = mctx.children else {
                return false;
            };
            match_subtree_for_has(&rel.selector, children, None, false)
        }
        Combinator::Child => {
            let Some(children) = mctx.children else {
                return false;
            };
            if rel.selector.parts.len() == 1 {
                let elem_total = children
                    .iter()
                    .filter(|n| matches!(n.kind, DomNodeKind::Element(_)))
                    .count() as i32;
                let mut elem_pos = 0i32;
                for (idx, child) in children.iter().enumerate() {
                    let DomNodeKind::Element(ref cel) = child.kind else {
                        continue;
                    };
                    elem_pos += 1;
                    let cctx = MatchCtx {
                        el: cel,
                        prev_siblings: SiblingSlice::Dom(&children[..idx]),
                        elem_pos,
                        elem_total,
                        ancestors: None,
                        children: None,
                        next_siblings: None,
                        allow_has: false,
                    };
                    if compound_matches(&rel.selector.parts[0].1, cctx) {
                        return true;
                    }
                }
                false
            } else {
                match_subtree_for_has(&rel.selector, children, None, true)
            }
        }
        Combinator::AdjacentSibling | Combinator::GeneralSibling => {
            let Some(next_sibs) = mctx.next_siblings else {
                return false;
            };
            let only_first = rel.combinator == Combinator::AdjacentSibling;
            let mut pos = mctx.elem_pos;
            for (idx, sib) in next_sibs.iter().enumerate() {
                let DomNodeKind::Element(ref sel_el) = sib.kind else {
                    continue;
                };
                pos += 1;
                let sctx = MatchCtx {
                    el: sel_el,
                    prev_siblings: SiblingSlice::Dom(&next_sibs[..idx]),
                    elem_pos: pos,
                    elem_total: mctx.elem_total,
                    ancestors: None,
                    children: None,
                    next_siblings: None,
                    allow_has: false,
                };
                if rel.selector.parts.len() == 1 {
                    if compound_matches(&rel.selector.parts[0].1, sctx) {
                        return true;
                    }
                } else {
                    if selector_matches_scoped(&rel.selector, sctx, true) {
                        return true;
                    }
                    if !sib.children.is_empty() {
                        let link = AncestorLink {
                            parent: None,
                            element: sel_el,
                            prev_siblings: SiblingSlice::Dom(&next_sibs[..idx]),
                            elem_pos: pos,
                            elem_total: mctx.elem_total,
                        };
                        if match_subtree_for_has(&rel.selector, &sib.children, Some(&link), true) {
                            return true;
                        }
                    }
                }
                if only_first {
                    break;
                }
            }
            false
        }
    }
}

fn compound_matches(sel: &CompoundSelector, mctx: MatchCtx<'_>) -> bool {
    let el = mctx.el;
    let is_root = mctx.ancestors.is_none() && el.tag == "html";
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
                if mctx.elem_pos != 1 {
                    return false;
                }
            }
            PseudoSelector::LastChild => {
                if mctx.elem_pos != mctx.elem_total {
                    return false;
                }
            }
            PseudoSelector::NthChild(a, b) => {
                if mctx.elem_pos <= 0 {
                    return false;
                }
                if *a == 0 {
                    if mctx.elem_pos != *b {
                        return false;
                    }
                } else {
                    let diff = mctx.elem_pos - *b;
                    if diff % *a != 0 || diff / *a < 0 {
                        return false;
                    }
                }
            }
            PseudoSelector::Not(list) => {
                if list.iter().any(|s| selector_matches_ctx(s, mctx)) {
                    return false;
                }
            }
            PseudoSelector::Is(list) | PseudoSelector::Where(list) => {
                if !list.iter().any(|s| selector_matches_ctx(s, mctx)) {
                    return false;
                }
            }
            PseudoSelector::Has(list) => {
                if !list.iter().any(|r| relative_selector_matches(r, mctx)) {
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

fn resolve_vars<'a>(input: &'a str, vars: &HashMap<String, String>, depth: usize) -> Cow<'a, str> {
    if depth >= MAX_VAR_DEPTH || !contains_ascii_ci(input, "var(") {
        return Cow::Borrowed(input);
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

    Cow::Owned(out)
}

#[inline]
fn lower_keyword<'a>(s: &str, buf: &'a mut [u8; 32]) -> &'a str {
    let bytes = s.as_bytes();
    if bytes.len() > 32 {
        return "";
    }
    for (dst, &b) in buf.iter_mut().zip(bytes.iter()) {
        *dst = b.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).unwrap_or("")
}

// ---------------------------------------------------------------------------
// Property application
// ---------------------------------------------------------------------------

#[inline(never)]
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
    el: Option<&ElementData>,
) {
    let val = raw_val.trim();
    if val.is_empty() {
        return;
    }
    let fs = style.font_size;
    let cc = style.color;
    let mut kw_buf = [0u8; 32];

    match name {
        "display" => {
            style.display = match lower_keyword(val, &mut kw_buf) {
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
                "table-caption" => Display::TableCaption,
                "table-column" => Display::TableColumn,
                "table-column-group" => Display::TableColumnGroup,
                "list-item" => Display::ListItem,
                "none" => Display::None,
                _ => style.display,
            };
        }
        "position" => {
            style.position = match lower_keyword(val, &mut kw_buf) {
                "static" => Position::Static,
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => style.position,
            };
        }
        "box-sizing" => {
            style.box_sizing = match lower_keyword(val, &mut kw_buf) {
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
            if let Some([t, r, b, l]) = parse_4_edge_nonneg_lengths(val, fs, root_fs, vw, vh) {
                style.padding = EdgeLengths {
                    top: t,
                    right: r,
                    bottom: b,
                    left: l,
                };
            }
        }
        "padding-top" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.top = l;
            }
        }
        "padding-right" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.right = l;
            }
        }
        "padding-bottom" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.bottom = l;
            }
        }
        "padding-left" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.left = l;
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
                style.border_top.color = Some(t);
                style.border_right.color = Some(r);
                style.border_bottom.color = Some(b);
                style.border_left.color = Some(l);
            }
        }
        "border-top-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_top.color = Some(c);
            }
        }
        "border-right-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_right.color = Some(c);
            }
        }
        "border-bottom-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_bottom.color = Some(c);
            }
        }
        "border-left-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_left.color = Some(c);
            }
        }
        "border-radius" => {
            // Take horizontal radii if `/` is present.
            let part = val.split('/').next().unwrap_or(val);
            if let Some([tl, tr, br, bl]) = parse_4_edge_nonneg_lengths(part, fs, root_fs, vw, vh) {
                style.border_radius = [tl, tr, br, bl];
            }
        }
        "border-top-left-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[0] = l;
            }
        }
        "border-top-right-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[1] = l;
            }
        }
        "border-bottom-right-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[2] = l;
            }
        }
        "border-bottom-left-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[3] = l;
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
            style.visibility_hidden = match lower_keyword(val, &mut kw_buf) {
                "hidden" | "collapse" => true,
                "visible" => false,
                "inherit" => parent.visibility_hidden,
                _ => style.visibility_hidden,
            };
        }
        "overflow" => {
            let mut toks = val.split_ascii_whitespace();
            if let Some(first) = toks.next() {
                if let Some(ox) = parse_overflow_kw(first, &mut kw_buf) {
                    style.overflow_x = ox;
                    style.overflow_y = toks
                        .next()
                        .and_then(|s| parse_overflow_kw(s, &mut kw_buf))
                        .unwrap_or(ox);
                }
            }
        }
        "overflow-x" => {
            if let Some(ox) = parse_overflow_kw(val, &mut kw_buf) {
                style.overflow_x = ox;
            }
        }
        "overflow-y" => {
            if let Some(oy) = parse_overflow_kw(val, &mut kw_buf) {
                style.overflow_y = oy;
            }
        }
        "text-overflow" => {
            style.text_overflow_ellipsis = match lower_keyword(val, &mut kw_buf) {
                "ellipsis" => true,
                "clip" => false,
                _ => style.text_overflow_ellipsis,
            };
        }
        "aspect-ratio" => {
            if val.eq_ignore_ascii_case("auto") {
                style.aspect_ratio = None;
            } else if let Some((a_s, b_s)) = val.split_once('/') {
                if let (Ok(a), Ok(b)) = (a_s.trim().parse::<f32>(), b_s.trim().parse::<f32>()) {
                    if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 {
                        style.aspect_ratio = Some(a / b);
                    }
                }
            } else if let Ok(r) = val.parse::<f32>() {
                if r.is_finite() && r > 0.0 {
                    style.aspect_ratio = Some(r);
                }
            }
        }
        "content" => {
            if let Some(parsed) = parse_content_value(val, el) {
                style.content = parsed;
            }
        }
        "background" => {
            apply_background_shorthand(val, style, cc, fs, root_fs, vw, vh);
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
                style.background_image = None;
            } else if let Some(g) = parse_linear_gradient(val, cc) {
                style.background_image = Some(BackgroundImage::LinearGradient(g));
            } else if let Some(g) = parse_radial_gradient(val, cc, fs, root_fs, vw, vh) {
                style.background_image = Some(BackgroundImage::RadialGradient(g));
            } else if let Some(url) = extract_func_arg(val, "url") {
                style.background_image = Some(BackgroundImage::Url(unquote(url.trim()).to_string()));
            }
        }
        "background-size" => {
            if let Some(sz) = parse_bg_size(val, fs, root_fs, vw, vh) {
                style.background_size = sz;
            }
        }
        "background-position" => {
            if let Some(pos) = parse_bg_position(val, fs, root_fs, vw, vh) {
                style.background_position = pos;
            }
        }
        "background-position-x" => {
            if let Some(x) = parse_bg_pos_axis(val, true, fs, root_fs, vw, vh) {
                style.background_position.x = x;
            }
        }
        "background-position-y" => {
            if let Some(y) = parse_bg_pos_axis(val, false, fs, root_fs, vw, vh) {
                style.background_position.y = y;
            }
        }
        "background-repeat" => {
            if let Some(rep) = parse_bg_repeat(val) {
                style.background_repeat = rep;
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
                style.font_family = Arc::from(fams);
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
            style.font_italic = match lower_keyword(val, &mut kw_buf) {
                "italic" | "oblique" => true,
                "normal" => false,
                "inherit" => parent.font_italic,
                _ => style.font_italic,
            };
        }
        "line-height" => {
            if val.eq_ignore_ascii_case("normal") {
                *lh_hint = LineHeightHint::Ratio(1.2);
            } else if val.eq_ignore_ascii_case("inherit") {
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
            style.text_align = match lower_keyword(val, &mut kw_buf) {
                "start" => TextAlign::Start,
                "end" => TextAlign::End,
                "left" => TextAlign::Left,
                "center" => TextAlign::Center,
                "right" => TextAlign::Right,
                "justify" => TextAlign::Justify,
                "inherit" => parent.text_align,
                _ => style.text_align,
            };
        }
        "text-indent" => {
            style.text_indent = match lower_keyword(val, &mut kw_buf) {
                "inherit" | "unset" => parent.text_indent,
                "initial" => Length::Px(0.0),
                _ => match parse_length(val, fs, root_fs, vw, vh) {
                    Some(l) if l.resolve_px(1.0).is_some_and(f32::is_finite) => l,
                    _ => style.text_indent,
                },
            };
        }
        "direction" => {
            style.direction = match lower_keyword(val, &mut kw_buf) {
                "ltr" => Direction::Ltr,
                "rtl" => Direction::Rtl,
                "inherit" => parent.direction,
                _ => style.direction,
            };
        }
        "unicode-bidi" => {
            style.unicode_bidi = match lower_keyword(val, &mut kw_buf) {
                "normal" => UnicodeBidi::Normal,
                "embed" => UnicodeBidi::Embed,
                "isolate" => UnicodeBidi::Isolate,
                "bidi-override" => UnicodeBidi::BidiOverride,
                "isolate-override" => UnicodeBidi::IsolateOverride,
                "plaintext" => UnicodeBidi::Plaintext,
                "inherit" => parent.unicode_bidi,
                _ => style.unicode_bidi,
            };
        }
        "text-decoration" | "text-decoration-line" => {
            let mut saw_none = false;
            let mut under = false;
            let mut strike = false;
            for tok in split_top_level_ws(val) {
                match lower_keyword(tok, &mut kw_buf) {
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
            style.text_transform = match lower_keyword(val, &mut kw_buf) {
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
            style.white_space = match lower_keyword(val, &mut kw_buf) {
                "normal" => WhiteSpace::Normal,
                "nowrap" => WhiteSpace::NoWrap,
                "pre" => WhiteSpace::Pre,
                "pre-wrap" => WhiteSpace::PreWrap,
                "pre-line" => WhiteSpace::PreLine,
                "inherit" => parent.white_space,
                _ => style.white_space,
            };
        }
        "word-break" => {
            style.word_break = match lower_keyword(val, &mut kw_buf) {
                "normal" => WordBreak::Normal,
                "break-all" => WordBreak::BreakAll,
                "keep-all" => WordBreak::KeepAll,
                "break-word" => WordBreak::BreakWord,
                "inherit" => parent.word_break,
                _ => style.word_break,
            };
        }
        "overflow-wrap" | "word-wrap" => {
            style.overflow_wrap = match lower_keyword(val, &mut kw_buf) {
                "normal" => OverflowWrap::Normal,
                "break-word" => OverflowWrap::BreakWord,
                "anywhere" => OverflowWrap::Anywhere,
                "inherit" => parent.overflow_wrap,
                _ => style.overflow_wrap,
            };
        }
        "font-kerning" => {
            style.font_kerning = match lower_keyword(val, &mut kw_buf) {
                "auto" => FontKerning::Auto,
                "normal" => FontKerning::Normal,
                "none" => FontKerning::None,
                "inherit" => parent.font_kerning,
                _ => style.font_kerning,
            };
        }
        "font-variant-numeric" => {
            apply_font_variant_numeric(val, &mut style.font_variant_numeric, parent.font_variant_numeric);
        }
        "font-feature-settings" => {
            if val.eq_ignore_ascii_case("normal") {
                style.font_feature_settings = None;
            } else if val.eq_ignore_ascii_case("inherit") {
                style.font_feature_settings = parent.font_feature_settings.clone();
            } else if let Some(feats) = parse_font_feature_settings(val) {
                style.font_feature_settings = Some(feats);
            }
        }
        "vertical-align" => {
            style.vertical_align = match lower_keyword(val, &mut kw_buf) {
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
                match lower_keyword(tok, &mut kw_buf) {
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
            style.flex_direction = match lower_keyword(val, &mut kw_buf) {
                "row" => FlexDirection::Row,
                "row-reverse" => FlexDirection::RowReverse,
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                _ => style.flex_direction,
            };
        }
        "flex-wrap" => {
            style.flex_wrap = match lower_keyword(val, &mut kw_buf) {
                "nowrap" => FlexWrap::NoWrap,
                "wrap" => FlexWrap::Wrap,
                "wrap-reverse" => FlexWrap::WrapReverse,
                _ => style.flex_wrap,
            };
        }
        "justify-content" => {
            style.justify_content = match lower_keyword(val, &mut kw_buf) {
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
            if let Some((start, end, span_opt)) = parse_grid_placement(val) {
                style.grid_column_start = start;
                style.grid_column_end = end;
                if let Some(sp) = span_opt {
                    style.grid_column_span = sp;
                }
            }
        }
        "grid-column-start" => {
            if let Some(gl) = parse_single_grid_line(val) {
                style.grid_column_start = gl;
                if let GridLine::Span(sp) = gl {
                    style.grid_column_span = sp;
                }
            }
        }
        "grid-column-end" => {
            if let Some(gl) = parse_single_grid_line(val) {
                style.grid_column_end = gl;
                if let GridLine::Span(sp) = gl {
                    style.grid_column_span = sp;
                }
            }
        }
        "grid-row" => {
            if let Some((start, end, span_opt)) = parse_grid_placement(val) {
                style.grid_row_start = start;
                style.grid_row_end = end;
                if let Some(sp) = span_opt {
                    style.grid_row_span = sp;
                }
            }
        }
        "grid-row-start" => {
            if let Some(gl) = parse_single_grid_line(val) {
                style.grid_row_start = gl;
                if let GridLine::Span(sp) = gl {
                    style.grid_row_span = sp;
                }
            }
        }
        "grid-row-end" => {
            if let Some(gl) = parse_single_grid_line(val) {
                style.grid_row_end = gl;
                if let GridLine::Span(sp) = gl {
                    style.grid_row_span = sp;
                }
            }
        }
        "table-layout" => {
            style.table_layout_fixed = match lower_keyword(val, &mut kw_buf) {
                "fixed" => true,
                "auto" => false,
                _ => style.table_layout_fixed,
            };
        }
        "orphans" => {
            if val.eq_ignore_ascii_case("inherit") {
                style.orphans = parent.orphans;
            } else if let Ok(n) = val.parse::<u16>() {
                if n >= 1 {
                    style.orphans = n;
                }
            }
        }
        "widows" => {
            if val.eq_ignore_ascii_case("inherit") {
                style.widows = parent.widows;
            } else if let Ok(n) = val.parse::<u16>() {
                if n >= 1 {
                    style.widows = n;
                }
            }
        }
        "border-collapse" => {
            style.border_collapse = match lower_keyword(val, &mut kw_buf) {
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
            style.object_fit = match lower_keyword(val, &mut kw_buf) {
                "contain" => ObjectFit::Contain,
                "none" => ObjectFit::None,
                "scale-down" => ObjectFit::ScaleDown,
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
        _ => {
            apply_logical_and_transform_declaration(name, val, style, fs, root_fs, vw, vh, cc);
        }
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn apply_logical_and_transform_declaration(
    name: &str,
    val: &str,
    style: &mut ComputedStyle,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    cc: Color,
) {
    let is_rtl = style.direction == Direction::Rtl;
    let parse_two_lengths = |v: &str| -> Option<(Length, Length)> {
        let toks = split_top_level_ws(v);
        let a = parse_length(toks.first()?, fs, root_fs, vw, vh)?;
        let b = match toks.get(1) {
            Some(t) => parse_length(t, fs, root_fs, vw, vh)?,
            None => a,
        };
        Some((a, b))
    };
    let parse_two_nonneg = |v: &str| -> Option<(Length, Length)> {
        let toks = split_top_level_ws(v);
        let a = parse_nonneg_length(toks.first()?, fs, root_fs, vw, vh)?;
        let b = match toks.get(1) {
            Some(t) => parse_nonneg_length(t, fs, root_fs, vw, vh)?,
            None => a,
        };
        Some((a, b))
    };

    match name {
        "inline-size" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.width = l;
            }
        }
        "min-inline-size" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.min_width = l;
            }
        }
        "max-inline-size" => {
            style.max_width = if val.eq_ignore_ascii_case("none") {
                Length::Auto
            } else {
                parse_length(val, fs, root_fs, vw, vh).unwrap_or(style.max_width)
            };
        }
        "block-size" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.height = l;
            }
        }
        "min-block-size" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.min_height = l;
            }
        }
        "max-block-size" => {
            style.max_height = if val.eq_ignore_ascii_case("none") {
                Length::Auto
            } else {
                parse_length(val, fs, root_fs, vw, vh).unwrap_or(style.max_height)
            };
        }
        "margin-inline" => {
            if let Some((start, end)) = parse_two_lengths(val) {
                if is_rtl {
                    style.margin.right = start;
                    style.margin.left = end;
                } else {
                    style.margin.left = start;
                    style.margin.right = end;
                }
            }
        }
        "margin-inline-start" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.margin.right = l;
                } else {
                    style.margin.left = l;
                }
            }
        }
        "margin-inline-end" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.margin.left = l;
                } else {
                    style.margin.right = l;
                }
            }
        }
        "margin-block" => {
            if let Some((start, end)) = parse_two_lengths(val) {
                style.margin.top = start;
                style.margin.bottom = end;
            }
        }
        "margin-block-start" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.top = l;
            }
        }
        "margin-block-end" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.margin.bottom = l;
            }
        }
        "padding-inline" => {
            if let Some((start, end)) = parse_two_nonneg(val) {
                if is_rtl {
                    style.padding.right = start;
                    style.padding.left = end;
                } else {
                    style.padding.left = start;
                    style.padding.right = end;
                }
            }
        }
        "padding-inline-start" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.padding.right = l;
                } else {
                    style.padding.left = l;
                }
            }
        }
        "padding-inline-end" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.padding.left = l;
                } else {
                    style.padding.right = l;
                }
            }
        }
        "padding-block" => {
            if let Some((start, end)) = parse_two_nonneg(val) {
                style.padding.top = start;
                style.padding.bottom = end;
            }
        }
        "padding-block-start" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.top = l;
            }
        }
        "padding-block-end" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.padding.bottom = l;
            }
        }
        "inset-inline" => {
            if let Some((start, end)) = parse_two_lengths(val) {
                if is_rtl {
                    style.right = start;
                    style.left = end;
                } else {
                    style.left = start;
                    style.right = end;
                }
            }
        }
        "inset-inline-start" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.right = l;
                } else {
                    style.left = l;
                }
            }
        }
        "inset-inline-end" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.left = l;
                } else {
                    style.right = l;
                }
            }
        }
        "inset-block" => {
            if let Some((start, end)) = parse_two_lengths(val) {
                style.top = start;
                style.bottom = end;
            }
        }
        "inset-block-start" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.top = l;
            }
        }
        "inset-block-end" => {
            if let Some(l) = parse_length(val, fs, root_fs, vw, vh) {
                style.bottom = l;
            }
        }
        "border-inline" => {
            let side = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
            style.border_left = side;
            style.border_right = side;
        }
        "border-inline-start" => {
            let side = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
            if is_rtl {
                style.border_right = side;
            } else {
                style.border_left = side;
            }
        }
        "border-inline-end" => {
            let side = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
            if is_rtl {
                style.border_left = side;
            } else {
                style.border_right = side;
            }
        }
        "border-inline-width" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_border_width(t, fs, root_fs, vw, vh)) {
                let b = toks
                    .get(1)
                    .and_then(|t| parse_border_width(t, fs, root_fs, vw, vh))
                    .unwrap_or(a);
                if is_rtl {
                    style.border_right.width = a;
                    style.border_left.width = b;
                } else {
                    style.border_left.width = a;
                    style.border_right.width = b;
                }
            }
        }
        "border-inline-start-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.border_right.width = w;
                } else {
                    style.border_left.width = w;
                }
            }
        }
        "border-inline-end-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                if is_rtl {
                    style.border_left.width = w;
                } else {
                    style.border_right.width = w;
                }
            }
        }
        "border-inline-style" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_border_style(t)) {
                let b = toks.get(1).and_then(|t| parse_border_style(t)).unwrap_or(a);
                if is_rtl {
                    style.border_right.style = a;
                    style.border_left.style = b;
                } else {
                    style.border_left.style = a;
                    style.border_right.style = b;
                }
            }
        }
        "border-inline-start-style" => {
            if let Some(s) = parse_border_style(val) {
                if is_rtl {
                    style.border_right.style = s;
                } else {
                    style.border_left.style = s;
                }
            }
        }
        "border-inline-end-style" => {
            if let Some(s) = parse_border_style(val) {
                if is_rtl {
                    style.border_left.style = s;
                } else {
                    style.border_right.style = s;
                }
            }
        }
        "border-inline-color" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_color(t, cc)) {
                let b = toks.get(1).and_then(|t| parse_color(t, cc)).unwrap_or(a);
                if is_rtl {
                    style.border_right.color = Some(a);
                    style.border_left.color = Some(b);
                } else {
                    style.border_left.color = Some(a);
                    style.border_right.color = Some(b);
                }
            }
        }
        "border-inline-start-color" => {
            if let Some(c) = parse_color(val, cc) {
                if is_rtl {
                    style.border_right.color = Some(c);
                } else {
                    style.border_left.color = Some(c);
                }
            }
        }
        "border-inline-end-color" => {
            if let Some(c) = parse_color(val, cc) {
                if is_rtl {
                    style.border_left.color = Some(c);
                } else {
                    style.border_right.color = Some(c);
                }
            }
        }
        "border-block" => {
            let side = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
            style.border_top = side;
            style.border_bottom = side;
        }
        "border-block-start" => {
            style.border_top = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-block-end" => {
            style.border_bottom = parse_border_shorthand(val, fs, root_fs, vw, vh, cc);
        }
        "border-block-width" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_border_width(t, fs, root_fs, vw, vh)) {
                let b = toks
                    .get(1)
                    .and_then(|t| parse_border_width(t, fs, root_fs, vw, vh))
                    .unwrap_or(a);
                style.border_top.width = a;
                style.border_bottom.width = b;
            }
        }
        "border-block-start-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_top.width = w;
            }
        }
        "border-block-end-width" => {
            if let Some(w) = parse_border_width(val, fs, root_fs, vw, vh) {
                style.border_bottom.width = w;
            }
        }
        "border-block-style" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_border_style(t)) {
                let b = toks.get(1).and_then(|t| parse_border_style(t)).unwrap_or(a);
                style.border_top.style = a;
                style.border_bottom.style = b;
            }
        }
        "border-block-start-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_top.style = s;
            }
        }
        "border-block-end-style" => {
            if let Some(s) = parse_border_style(val) {
                style.border_bottom.style = s;
            }
        }
        "border-block-color" => {
            let toks = split_top_level_ws(val);
            if let Some(a) = toks.first().and_then(|t| parse_color(t, cc)) {
                let b = toks.get(1).and_then(|t| parse_color(t, cc)).unwrap_or(a);
                style.border_top.color = Some(a);
                style.border_bottom.color = Some(b);
            }
        }
        "border-block-start-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_top.color = Some(c);
            }
        }
        "border-block-end-color" => {
            if let Some(c) = parse_color(val, cc) {
                style.border_bottom.color = Some(c);
            }
        }
        "border-start-start-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[if is_rtl { 1 } else { 0 }] = l;
            }
        }
        "border-start-end-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[if is_rtl { 0 } else { 1 }] = l;
            }
        }
        "border-end-end-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[if is_rtl { 3 } else { 2 }] = l;
            }
        }
        "border-end-start-radius" => {
            if let Some(l) = parse_nonneg_length(val, fs, root_fs, vw, vh) {
                style.border_radius[if is_rtl { 2 } else { 3 }] = l;
            }
        }
        "translate" => {
            if val.eq_ignore_ascii_case("none") {
                if let Some(ref mut t) = style.transform {
                    t.translate_x = 0.0;
                    t.translate_y = 0.0;
                    t.translate_x_pct = 0.0;
                    t.translate_y_pct = 0.0;
                }
            } else {
                let toks = split_top_level_ws(val);
                if let Some(lx) = toks.first().and_then(|s| parse_length(s, fs, root_fs, vw, vh)) {
                    let t = style.transform.get_or_insert_with(Transform2D::default);
                    t.translate_x = 0.0;
                    t.translate_x_pct = 0.0;
                    add_translate_x(t, lx);
                    t.translate_y = 0.0;
                    t.translate_y_pct = 0.0;
                    if let Some(ly) = toks.get(1).and_then(|s| parse_length(s, fs, root_fs, vw, vh))
                    {
                        add_translate_y(t, ly);
                    }
                }
            }
        }
        "scale" => {
            if val.eq_ignore_ascii_case("none") {
                if let Some(ref mut t) = style.transform {
                    t.scale_x = 1.0;
                    t.scale_y = 1.0;
                }
            } else {
                let toks = split_top_level_ws(val);
                if let Some(sx) = toks.first().and_then(|s| parse_scale_factor(s)) {
                    let sy = toks.get(1).and_then(|s| parse_scale_factor(s)).unwrap_or(sx);
                    let t = style.transform.get_or_insert_with(Transform2D::default);
                    t.scale_x = sx;
                    t.scale_y = sy;
                }
            }
        }
        "rotate" => {
            if val.eq_ignore_ascii_case("none") {
                if let Some(ref mut t) = style.transform {
                    t.rotate_deg = 0.0;
                }
            } else if let Some(deg) = parse_angle_deg(val) {
                let t = style.transform.get_or_insert_with(Transform2D::default);
                t.rotate_deg = deg;
            }
        }
        _ => {}
    }
}

fn parse_scale_factor(s: &str) -> Option<f32> {
    let t = s.trim();
    if let Some(p) = t.strip_suffix('%') {
        p.trim().parse::<f32>().ok().map(|v| v / 100.0)
    } else {
        t.parse::<f32>().ok()
    }
}

fn add_translate_x(t: &mut Transform2D, l: Length) {
    match l {
        Length::Px(px) => t.translate_x += px,
        Length::Percent(p) => t.translate_x_pct += p,
        Length::Calc { px, pct } => {
            t.translate_x += px;
            t.translate_x_pct += pct;
        }
        Length::Auto => {}
    }
}

fn add_translate_y(t: &mut Transform2D, l: Length) {
    match l {
        Length::Px(px) => t.translate_y += px,
        Length::Percent(p) => t.translate_y_pct += p,
        Length::Calc { px, pct } => {
            t.translate_y += px;
            t.translate_y_pct += pct;
        }
        Length::Auto => {}
    }
}

fn parse_align_item(val: &str) -> Option<AlignItems> {
    let mut kw_buf = [0u8; 32];
    Some(match lower_keyword(val, &mut kw_buf) {
        "stretch" => AlignItems::Stretch,
        "flex-start" | "start" | "self-start" => AlignItems::FlexStart,
        "flex-end" | "end" | "self-end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        _ => return None,
    })
}

fn parse_break_value(val: &str, fallback: BreakValue) -> BreakValue {
    let mut kw_buf = [0u8; 32];
    match lower_keyword(val, &mut kw_buf) {
        "always" | "page" | "left" | "right" => BreakValue::Always,
        "avoid" | "avoid-page" => BreakValue::Avoid,
        "auto" => BreakValue::Auto,
        _ => fallback,
    }
}

fn parse_font_weight(val: &str, parent_weight: u16) -> Option<u16> {
    let mut kw_buf = [0u8; 32];
    match lower_keyword(val, &mut kw_buf) {
        "normal" => Some(400),
        "bold" => Some(700),
        "bolder" => Some((parent_weight + 300).min(900)),
        "lighter" => Some(parent_weight.saturating_sub(300).max(100)),
        _ => val.parse::<f32>().ok().map(|w| w.clamp(1.0, 1000.0) as u16),
    }
}

#[inline(never)]
fn apply_font_variant_numeric(
    val: &str,
    dst: &mut FontVariantNumeric,
    parent: FontVariantNumeric,
) {
    let mut kw_buf = [0u8; 32];
    let mut flags = 0u8;
    let mut matched = false;
    for tok in split_top_level_ws(val) {
        match lower_keyword(tok, &mut kw_buf) {
            "normal" => {
                *dst = FontVariantNumeric(0);
                return;
            }
            "inherit" => {
                *dst = parent;
                return;
            }
            "tabular-nums" => {
                flags |= FontVariantNumeric::TABULAR_NUMS;
                flags &= !FontVariantNumeric::PROPORTIONAL_NUMS;
                matched = true;
            }
            "proportional-nums" => {
                flags |= FontVariantNumeric::PROPORTIONAL_NUMS;
                flags &= !FontVariantNumeric::TABULAR_NUMS;
                matched = true;
            }
            "lining-nums" => {
                flags |= FontVariantNumeric::LINING_NUMS;
                flags &= !FontVariantNumeric::OLDSTYLE_NUMS;
                matched = true;
            }
            "oldstyle-nums" => {
                flags |= FontVariantNumeric::OLDSTYLE_NUMS;
                flags &= !FontVariantNumeric::LINING_NUMS;
                matched = true;
            }
            "slashed-zero" => {
                flags |= FontVariantNumeric::SLASHED_ZERO;
                matched = true;
            }
            _ => {}
        }
    }
    if matched {
        *dst = FontVariantNumeric(flags);
    }
}

#[inline(never)]
fn parse_font_feature_settings(val: &str) -> Option<Arc<[([u8; 4], u32)]>> {
    let mut out: Vec<([u8; 4], u32)> = Vec::new();
    for part in split_top_level(val, b',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let mut iter = split_top_level_ws(p).into_iter();
        let Some(tag_raw) = iter.next() else {
            continue;
        };
        let tag_str = unquote(tag_raw.trim());
        let tag_bytes = tag_str.as_bytes();
        if tag_bytes.len() != 4 || !tag_bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            continue;
        }
        let tag = [tag_bytes[0], tag_bytes[1], tag_bytes[2], tag_bytes[3]];
        let value = match iter.next().map(|s| s.trim()) {
            None => 1u32,
            Some(v) if v.eq_ignore_ascii_case("on") => 1u32,
            Some(v) if v.eq_ignore_ascii_case("off") => 0u32,
            Some(v) => match v.parse::<u32>() {
                Ok(n) => n,
                Err(_) => continue,
            },
        };
        out.push((tag, value));
    }
    if out.is_empty() {
        None
    } else {
        Some(Arc::from(out))
    }
}

fn parse_font_size(val: &str, parent_fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<f32> {
    let trimmed = val.trim();
    let mut kw_buf = [0u8; 32];
    match lower_keyword(trimmed, &mut kw_buf) {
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
    if let Some(pct) = trimmed.strip_suffix('%') {
        return pct
            .trim()
            .parse::<f32>()
            .ok()
            .map(|p| (parent_fs * p / 100.0).max(0.0));
    }
    parse_length_px(trimmed, parent_fs, root_fs, vw, vh).map(|px| px.max(0.0))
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
                style.font_family = Arc::from(fams);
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

#[inline(never)]
fn parse_content_value(val: &str, el: Option<&ElementData>) -> Option<Option<String>> {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("normal") {
        return Some(None);
    }

    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = String::new();
    let mut saw_token = false;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            let mut closed = false;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 1;
                    // CSS hex escape: 1..=6 hex digits + optional single whitespace
                    if bytes[i].is_ascii_hexdigit() {
                        let hex_start = i;
                        let mut hex_count = 0;
                        while i < len && hex_count < 6 && bytes[i].is_ascii_hexdigit() {
                            i += 1;
                            hex_count += 1;
                        }
                        if let Ok(cp) = u32::from_str_radix(&trimmed[hex_start..i], 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                out.push(ch);
                            }
                        }
                        if i < len && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                    } else {
                        let ch = trimmed[i..].chars().next().unwrap();
                        out.push(ch);
                        i += ch.len_utf8();
                    }
                    continue;
                }
                if c == quote {
                    i += 1;
                    closed = true;
                    break;
                }
                let ch = trimmed[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            if !closed {
                return None;
            }
            saw_token = true;
        } else if i + 5 <= len && bytes[i..i + 5].eq_ignore_ascii_case(b"attr(") {
            let (inner, after) = read_balanced_parens(trimmed, i + 4);
            i = after;
            let attr_name = inner
                .trim()
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .next()
                .unwrap_or("")
                .trim();
            if attr_name.is_empty() {
                return None;
            }
            if let Some(val_str) = el.and_then(|e| e.attr(attr_name)) {
                out.push_str(val_str);
            }
            saw_token = true;
        } else {
            return None;
        }
    }

    if saw_token {
        Some(Some(out))
    } else {
        None
    }
}

#[inline(never)]
fn parse_bg_size(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<BackgroundSize> {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return Some(BackgroundSize::Auto);
    }
    if trimmed.eq_ignore_ascii_case("cover") {
        return Some(BackgroundSize::Cover);
    }
    if trimmed.eq_ignore_ascii_case("contain") {
        return Some(BackgroundSize::Contain);
    }
    let toks = split_top_level_ws(trimmed);
    if toks.is_empty() {
        return None;
    }
    let w = parse_length(toks[0], fs, root_fs, vw, vh)?;
    let h = if let Some(t2) = toks.get(1) {
        parse_length(t2, fs, root_fs, vw, vh)?
    } else {
        Length::Auto
    };
    if w == Length::Auto && h == Length::Auto {
        Some(BackgroundSize::Auto)
    } else {
        Some(BackgroundSize::Explicit(w, h))
    }
}

fn parse_bg_pos_axis(
    tok: &str,
    is_horizontal: bool,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<Length> {
    let mut kw_buf = [0u8; 32];
    match lower_keyword(tok.trim(), &mut kw_buf) {
        "center" => Some(Length::Percent(50.0)),
        "left" if is_horizontal => Some(Length::Percent(0.0)),
        "right" if is_horizontal => Some(Length::Percent(100.0)),
        "top" if !is_horizontal => Some(Length::Percent(0.0)),
        "bottom" if !is_horizontal => Some(Length::Percent(100.0)),
        _ => {
            let l = parse_length(tok, fs, root_fs, vw, vh)?;
            if matches!(l, Length::Auto) {
                None
            } else {
                Some(l)
            }
        }
    }
}

#[inline(never)]
fn parse_bg_position(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<BackgroundPosition> {
    let toks = split_top_level_ws(val.trim());
    match toks.len() {
        0 => None,
        1 => {
            let t = toks[0];
            let mut kw_buf = [0u8; 32];
            match lower_keyword(t, &mut kw_buf) {
                "left" => Some(BackgroundPosition {
                    x: Length::Percent(0.0),
                    y: Length::Percent(50.0),
                }),
                "right" => Some(BackgroundPosition {
                    x: Length::Percent(100.0),
                    y: Length::Percent(50.0),
                }),
                "center" => Some(BackgroundPosition {
                    x: Length::Percent(50.0),
                    y: Length::Percent(50.0),
                }),
                "top" => Some(BackgroundPosition {
                    x: Length::Percent(50.0),
                    y: Length::Percent(0.0),
                }),
                "bottom" => Some(BackgroundPosition {
                    x: Length::Percent(50.0),
                    y: Length::Percent(100.0),
                }),
                _ => {
                    let x = parse_bg_pos_axis(t, true, fs, root_fs, vw, vh)?;
                    Some(BackgroundPosition {
                        x,
                        y: Length::Percent(50.0),
                    })
                }
            }
        }
        2 => {
            let a_is_vert =
                toks[0].eq_ignore_ascii_case("top") || toks[0].eq_ignore_ascii_case("bottom");
            let b_is_horiz = toks[1].eq_ignore_ascii_case("left")
                || toks[1].eq_ignore_ascii_case("right")
                || toks[1].eq_ignore_ascii_case("center");
            let (tx, ty) = if a_is_vert && b_is_horiz {
                (toks[1], toks[0])
            } else {
                (toks[0], toks[1])
            };
            let x = parse_bg_pos_axis(tx, true, fs, root_fs, vw, vh)?;
            let y = parse_bg_pos_axis(ty, false, fs, root_fs, vw, vh)?;
            Some(BackgroundPosition { x, y })
        }
        _ => {
            // 3 or 4 token edge-offset syntax (e.g. `right 10px bottom 20px`)
            let mut x = Length::Percent(50.0);
            let mut y = Length::Percent(50.0);
            let mut idx = 0;
            while idx < toks.len() {
                let mut kw_buf = [0u8; 32];
                match lower_keyword(toks[idx], &mut kw_buf) {
                    "left" => {
                        if let Some(next) = toks.get(idx + 1) {
                            if let Some(l) = parse_length(next, fs, root_fs, vw, vh) {
                                if !matches!(l, Length::Auto) {
                                    x = l;
                                    idx += 2;
                                    continue;
                                }
                            }
                        }
                        x = Length::Percent(0.0);
                    }
                    "right" => {
                        x = Length::Percent(100.0);
                        if let Some(next) = toks.get(idx + 1) {
                            if let Some(Length::Percent(p)) = parse_length(next, fs, root_fs, vw, vh) {
                                x = Length::Percent(100.0 - p);
                                idx += 2;
                                continue;
                            } else if parse_length_px(next, fs, root_fs, vw, vh).is_some() {
                                idx += 2;
                                continue;
                            }
                        }
                    }
                    "top" => {
                        if let Some(next) = toks.get(idx + 1) {
                            if let Some(l) = parse_length(next, fs, root_fs, vw, vh) {
                                if !matches!(l, Length::Auto) {
                                    y = l;
                                    idx += 2;
                                    continue;
                                }
                            }
                        }
                        y = Length::Percent(0.0);
                    }
                    "bottom" => {
                        y = Length::Percent(100.0);
                        if let Some(next) = toks.get(idx + 1) {
                            if let Some(Length::Percent(p)) = parse_length(next, fs, root_fs, vw, vh) {
                                y = Length::Percent(100.0 - p);
                                idx += 2;
                                continue;
                            } else if parse_length_px(next, fs, root_fs, vw, vh).is_some() {
                                idx += 2;
                                continue;
                            }
                        }
                    }
                    "center" => {}
                    _ => return None,
                }
                idx += 1;
            }
            Some(BackgroundPosition { x, y })
        }
    }
}

fn parse_bg_repeat(val: &str) -> Option<BackgroundRepeat> {
    let toks = split_top_level_ws(val.trim());
    let mut kw1 = [0u8; 32];
    match toks.len() {
        1 => match lower_keyword(toks[0], &mut kw1) {
            "repeat" => Some(BackgroundRepeat::Repeat),
            "no-repeat" => Some(BackgroundRepeat::NoRepeat),
            "repeat-x" => Some(BackgroundRepeat::RepeatX),
            "repeat-y" => Some(BackgroundRepeat::RepeatY),
            _ => None,
        },
        2 => {
            let mut kw2 = [0u8; 32];
            match (
                lower_keyword(toks[0], &mut kw1),
                lower_keyword(toks[1], &mut kw2),
            ) {
                ("repeat", "repeat") => Some(BackgroundRepeat::Repeat),
                ("no-repeat", "no-repeat") => Some(BackgroundRepeat::NoRepeat),
                ("repeat", "no-repeat") => Some(BackgroundRepeat::RepeatX),
                ("no-repeat", "repeat") => Some(BackgroundRepeat::RepeatY),
                _ => None,
            }
        }
        _ => None,
    }
}

#[inline(never)]
fn apply_background_shorthand(
    val: &str,
    style: &mut ComputedStyle,
    cc: Color,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("transparent") {
        style.background_color = None;
        style.background_image = None;
        style.background_size = BackgroundSize::Auto;
        style.background_position = BackgroundPosition::default();
        style.background_repeat = BackgroundRepeat::Repeat;
        return;
    }

    let mut found_color = None;
    let mut found_image = None;
    let mut found_repeat = None;
    let mut pos_tokens: Vec<&str> = Vec::new();
    let mut size_tokens: Vec<&str> = Vec::new();
    let mut after_slash = false;

    for tok in split_top_level_ws(trimmed) {
        if tok == "/" {
            after_slash = true;
            continue;
        }
        if let Some(g) = parse_linear_gradient(tok, cc) {
            found_image = Some(BackgroundImage::LinearGradient(g));
            continue;
        }
        if let Some(g) = parse_radial_gradient(tok, cc, fs, root_fs, vw, vh) {
            found_image = Some(BackgroundImage::RadialGradient(g));
            continue;
        }
        if let Some(url) = extract_func_arg(tok, "url") {
            found_image = Some(BackgroundImage::Url(unquote(url.trim()).to_string()));
            continue;
        }
        if let Some(rep) = parse_bg_repeat(tok) {
            found_repeat = Some(rep);
            continue;
        }
        // Handle compact `position/size` token like `center/cover` or `50%/contain`
        if !tok.contains('(') {
            if let Some((lhs, rhs)) = tok.split_once('/') {
                if !lhs.is_empty() {
                    pos_tokens.push(lhs);
                }
                after_slash = true;
                if !rhs.is_empty() {
                    size_tokens.push(rhs);
                }
                continue;
            }
        }
        if after_slash {
            if tok.eq_ignore_ascii_case("cover")
                || tok.eq_ignore_ascii_case("contain")
                || tok.eq_ignore_ascii_case("auto")
                || parse_length(tok, fs, root_fs, vw, vh).is_some()
            {
                size_tokens.push(tok);
                continue;
            } else {
                after_slash = false;
            }
        }
        if tok.eq_ignore_ascii_case("left")
            || tok.eq_ignore_ascii_case("right")
            || tok.eq_ignore_ascii_case("top")
            || tok.eq_ignore_ascii_case("bottom")
            || tok.eq_ignore_ascii_case("center")
            || (!tok.eq_ignore_ascii_case("auto")
                && parse_length(tok, fs, root_fs, vw, vh).is_some())
        {
            pos_tokens.push(tok);
            continue;
        }
        if let Some(c) = parse_color(tok, cc) {
            found_color = Some(c);
        }
    }

    style.background_image = found_image;
    style.background_color = match found_color {
        Some(c) if c.a() == 0 => None,
        Some(c) => Some(c),
        None => None,
    };
    style.background_repeat = found_repeat.unwrap_or(BackgroundRepeat::Repeat);
    style.background_position = if !pos_tokens.is_empty() {
        parse_bg_position(&pos_tokens.join(" "), fs, root_fs, vw, vh).unwrap_or_default()
    } else {
        BackgroundPosition::default()
    };
    style.background_size = if !size_tokens.is_empty() {
        parse_bg_size(&size_tokens.join(" "), fs, root_fs, vw, vh).unwrap_or(BackgroundSize::Auto)
    } else {
        BackgroundSize::Auto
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
        color: None,
    };
    let mut has_width = false;

    for tok in split_top_level_ws(val) {
        if let Some(s) = parse_border_style(tok) {
            side.style = s;
        } else if let Some(w) = parse_border_width(tok, fs, root_fs, vw, vh) {
            side.width = w;
            has_width = true;
        } else if let Some(c) = parse_color(tok, cc) {
            side.color = Some(c);
        }
    }
    if side.style == BorderStyle::None && !has_width {
        side.width = 0.0;
    }
    side
}

fn parse_border_style(val: &str) -> Option<BorderStyle> {
    let mut kw_buf = [0u8; 32];
    Some(match lower_keyword(val, &mut kw_buf) {
        "none" | "hidden" => BorderStyle::None,
        "solid" | "groove" | "ridge" | "inset" | "outset" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        _ => return None,
    })
}

fn parse_border_width(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<f32> {
    let mut kw_buf = [0u8; 32];
    match lower_keyword(val, &mut kw_buf) {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => parse_length_px(val, fs, root_fs, vw, vh).map(|w| w.max(0.0)),
    }
}

// ---------------------------------------------------------------------------
// Gradients, shadows, transforms, grid tracks
// ---------------------------------------------------------------------------

fn parse_gradient_stops(args: &[&str], cc: Color) -> Option<Vec<GradientStop>> {
    let mut stops = Vec::new();
    for raw_stop in args {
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
        None
    } else {
        Some(stops)
    }
}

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

    let stops = parse_gradient_stops(&args[stop_start..], cc)?;
    Some(LinearGradient { angle_deg, stops })
}

#[inline(never)]
fn parse_radial_gradient(
    val: &str,
    cc: Color,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<RadialGradient> {
    let inner = extract_func_arg(val.trim(), "radial-gradient")?;
    let args = split_top_level(inner, b',');
    if args.len() < 2 {
        return None;
    }

    let mut shape = RadialShape::Ellipse;
    let mut explicit_shape = false;
    let mut size = RadialSize::FarthestCorner;
    let mut center_x = Length::Percent(50.0);
    let mut center_y = Length::Percent(50.0);
    let mut stop_start = 0usize;

    let first = args[0].trim();
    let raw_first_toks = split_top_level_ws(first);
    if !raw_first_toks.is_empty() && parse_color(raw_first_toks[0], cc).is_none() {
        // Strip optional CSS Images 4 `in <colorspace> [<hue-method> hue]` interpolation hint.
        let (first_toks, _saw_in) = strip_gradient_colorspace_tokens(&raw_first_toks);

        // Parse `[shape] [size] [at position]` header.
        let at_idx = first_toks
            .iter()
            .position(|t| t.eq_ignore_ascii_case("at"));
        let (shape_size_toks, pos_toks) = match at_idx {
            Some(idx) => (&first_toks[..idx], Some(&first_toks[idx + 1..])),
            None => (first_toks.as_slice(), None),
        };

        let mut explicit_lens: Vec<f32> = Vec::new();
        for &tok in shape_size_toks {
            let mut kw_buf = [0u8; 32];
            match lower_keyword(tok, &mut kw_buf) {
                "circle" => {
                    shape = RadialShape::Circle;
                    explicit_shape = true;
                }
                "ellipse" => {
                    shape = RadialShape::Ellipse;
                    explicit_shape = true;
                }
                "closest-side" => size = RadialSize::ClosestSide,
                "farthest-side" => size = RadialSize::FarthestSide,
                "closest-corner" => size = RadialSize::ClosestCorner,
                "farthest-corner" => size = RadialSize::FarthestCorner,
                _ => {
                    if let Some(px) = parse_length_px(tok, fs, root_fs, vw, vh) {
                        explicit_lens.push(px.max(0.0));
                    } else {
                        return None;
                    }
                }
            }
        }

        if explicit_lens.len() == 1 {
            if !explicit_shape {
                shape = RadialShape::Circle;
            }
            size = RadialSize::Explicit(explicit_lens[0], None);
        } else if explicit_lens.len() >= 2 {
            if !explicit_shape {
                shape = RadialShape::Ellipse;
            }
            size = RadialSize::Explicit(explicit_lens[0], Some(explicit_lens[1]));
        }

        if let Some(ptoks) = pos_toks {
            if ptoks.is_empty() {
                return None;
            }
            let pos = parse_bg_position(&ptoks.join(" "), fs, root_fs, vw, vh)?;
            center_x = pos.x;
            center_y = pos.y;
        }

        stop_start = 1;
    }

    let stops = parse_gradient_stops(&args[stop_start..], cc)?;
    if stops.len() < 2 {
        return None;
    }

    Some(RadialGradient {
        shape,
        size,
        center_x,
        center_y,
        stops,
    })
}

fn is_gradient_colorspace(tok: &str) -> bool {
    let mut buf = [0u8; 32];
    matches!(
        lower_keyword(tok, &mut buf),
        "srgb"
            | "srgb-linear"
            | "display-p3"
            | "a98-rgb"
            | "prophoto-rgb"
            | "rec2020"
            | "lab"
            | "oklab"
            | "xyz"
            | "xyz-d50"
            | "xyz-d65"
            | "hsl"
            | "hwb"
            | "lch"
            | "oklch"
    )
}

fn strip_gradient_colorspace_tokens<'a>(toks: &[&'a str]) -> (Vec<&'a str>, bool) {
    let mut out = Vec::with_capacity(toks.len());
    let mut i = 0;
    let mut saw_in = false;
    while i < toks.len() {
        if toks[i].eq_ignore_ascii_case("in")
            && toks.get(i + 1).is_some_and(|cs| is_gradient_colorspace(cs))
        {
            saw_in = true;
            i += 2;
            if toks.get(i).is_some_and(|m| {
                m.eq_ignore_ascii_case("shorter")
                    || m.eq_ignore_ascii_case("longer")
                    || m.eq_ignore_ascii_case("increasing")
                    || m.eq_ignore_ascii_case("decreasing")
            }) && toks.get(i + 1).is_some_and(|h| h.eq_ignore_ascii_case("hue"))
            {
                i += 2;
            }
            continue;
        }
        out.push(toks[i]);
        i += 1;
    }
    (out, saw_in)
}

fn parse_gradient_direction(s: &str) -> Option<f32> {
    let raw_toks = split_top_level_ws(s.trim());
    let (toks, saw_in) = strip_gradient_colorspace_tokens(&raw_toks);
    if toks.is_empty() {
        return saw_in.then_some(180.0);
    }
    let joined = toks.join(" ").to_ascii_lowercase();
    if let Some(deg) = parse_angle_deg(&joined) {
        return Some(deg);
    }
    let rest = joined.strip_prefix("to ")?.trim();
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
        if let Some(arg) = extract_func_arg(tok, "translate")
            .or_else(|| extract_func_arg(tok, "translate3d"))
        {
            let parts = split_top_level(arg, b',');
            if let Some(lx) = parts
                .first()
                .and_then(|s| parse_length(s.trim(), fs, root_fs, vw, vh))
            {
                if !matches!(lx, Length::Auto) {
                    add_translate_x(&mut t, lx);
                    found = true;
                }
            }
            if let Some(ly) = parts
                .get(1)
                .and_then(|s| parse_length(s.trim(), fs, root_fs, vw, vh))
            {
                if !matches!(ly, Length::Auto) {
                    add_translate_y(&mut t, ly);
                }
            }
        } else if let Some(arg) = extract_func_arg(tok, "translatex") {
            if let Some(lx) = parse_length(arg.trim(), fs, root_fs, vw, vh) {
                if !matches!(lx, Length::Auto) {
                    add_translate_x(&mut t, lx);
                    found = true;
                }
            }
        } else if let Some(arg) = extract_func_arg(tok, "translatey") {
            if let Some(ly) = parse_length(arg.trim(), fs, root_fs, vw, vh) {
                if !matches!(ly, Length::Auto) {
                    add_translate_y(&mut t, ly);
                    found = true;
                }
            }
        } else if let Some(arg) = extract_func_arg(tok, "scale") {
            let parts = split_top_level(arg, b',');
            if let Some(sx) = parts.first().and_then(|s| parse_scale_factor(s)) {
                let sy = parts
                    .get(1)
                    .and_then(|s| parse_scale_factor(s))
                    .unwrap_or(sx);
                t.scale_x *= sx;
                t.scale_y *= sy;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "scalex") {
            if let Some(sx) = parse_scale_factor(arg) {
                t.scale_x *= sx;
                found = true;
            }
        } else if let Some(arg) = extract_func_arg(tok, "scaley") {
            if let Some(sy) = parse_scale_factor(arg) {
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

const MAX_GRID_REPEAT_DEPTH: usize = 2;
const MAX_GRID_TRACKS: usize = 256;

fn parse_grid_tracks(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Vec<GridTrack> {
    let mut out = Vec::new();
    parse_grid_tracks_inner(val, fs, root_fs, vw, vh, 0, &mut out);
    out
}

fn parse_grid_tracks_inner(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    depth: usize,
    out: &mut Vec<GridTrack>,
) {
    if val.eq_ignore_ascii_case("none") || out.len() >= MAX_GRID_TRACKS {
        return;
    }
    for tok in split_top_level_ws(val) {
        if out.len() >= MAX_GRID_TRACKS {
            break;
        }
        if let Some(inner) = extract_func_arg(tok, "repeat") {
            if depth >= MAX_GRID_REPEAT_DEPTH {
                continue;
            }
            let parts = split_top_level(inner, b',');
            if parts.len() >= 2 {
                let first = parts[0].trim();
                let is_auto_fit = first.eq_ignore_ascii_case("auto-fit");
                let is_auto_fill = first.eq_ignore_ascii_case("auto-fill");
                if is_auto_fit || is_auto_fill {
                    let mut repeated = Vec::new();
                    parse_grid_tracks_inner(
                        parts[1].trim(),
                        fs,
                        root_fs,
                        vw,
                        vh,
                        depth + 1,
                        &mut repeated,
                    );
                    if !repeated.is_empty() {
                        out.push(GridTrack::RepeatAuto {
                            fit: is_auto_fit,
                            tracks: repeated,
                        });
                    }
                } else if let Ok(count) = first.parse::<usize>() {
                    let count = count.min(64);
                    let mut repeated = Vec::new();
                    parse_grid_tracks_inner(
                        parts[1].trim(),
                        fs,
                        root_fs,
                        vw,
                        vh,
                        depth + 1,
                        &mut repeated,
                    );
                    if !repeated.is_empty() {
                        for _ in 0..count {
                            let remaining = MAX_GRID_TRACKS.saturating_sub(out.len());
                            if remaining == 0 {
                                break;
                            }
                            let take = repeated.len().min(remaining);
                            out.extend(repeated[..take].iter().cloned());
                        }
                    }
                }
            }
        } else if let Some(track) = parse_single_grid_track(tok, fs, root_fs, vw, vh) {
            out.push(track);
        }
    }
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

fn parse_overflow_kw(val: &str, kw_buf: &mut [u8; 32]) -> Option<Overflow> {
    match lower_keyword(val.trim(), kw_buf) {
        "hidden" => Some(Overflow::Hidden),
        "scroll" | "auto" => Some(Overflow::Scroll),
        "clip" => Some(Overflow::Clip),
        "visible" => Some(Overflow::Visible),
        _ => None,
    }
}

fn parse_single_grid_line(val: &str) -> Option<GridLine> {
    let t = val.trim();
    if t.is_empty() {
        return None;
    }
    if t.eq_ignore_ascii_case("auto") {
        return Some(GridLine::Auto);
    }
    if t.len() >= 4 && t[..4].eq_ignore_ascii_case("span") {
        let after = t[4..].trim();
        let num_tok = after.split_ascii_whitespace().next()?;
        let n = num_tok.parse::<u16>().ok().filter(|&v| v > 0)?;
        return Some(GridLine::Span(n));
    }
    if let Ok(n) = t.parse::<i16>() {
        if n != 0 {
            return Some(GridLine::Line(n));
        }
    }
    None
}

fn parse_grid_placement(val: &str) -> Option<(GridLine, GridLine, Option<u16>)> {
    let t = val.trim();
    if t.is_empty() {
        return None;
    }
    if let Some((a_s, b_s)) = t.split_once('/') {
        let start = parse_single_grid_line(a_s)?;
        let end = parse_single_grid_line(b_s)?;
        let span_opt = match (start, end) {
            (_, GridLine::Span(n)) | (GridLine::Span(n), _) => Some(n),
            (GridLine::Line(a), GridLine::Line(b)) if a > 0 && b > a => Some((b - a) as u16),
            _ => None,
        };
        return Some((start, end, span_opt));
    }
    let single = parse_single_grid_line(t)?;
    match single {
        GridLine::Span(n) => Some((GridLine::Auto, GridLine::Span(n), Some(n))),
        other => Some((other, GridLine::Auto, None)),
    }
}

// ---------------------------------------------------------------------------
// Lengths & calc() / min() / max() / clamp()
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct CalcVal {
    px: f32,
    pct: f32,
    is_number: bool,
}

impl CalcVal {
    #[inline]
    fn px(v: f32) -> Self {
        Self {
            px: v,
            pct: 0.0,
            is_number: false,
        }
    }

    #[inline]
    fn pct(v: f32) -> Self {
        Self {
            px: 0.0,
            pct: v,
            is_number: false,
        }
    }

    #[inline]
    fn num(v: f32) -> Self {
        Self {
            px: v,
            pct: 0.0,
            is_number: true,
        }
    }

    #[inline]
    fn to_length(self) -> Length {
        if self.pct == 0.0 {
            Length::Px(self.px)
        } else if self.px == 0.0 {
            Length::Percent(self.pct)
        } else {
            Length::Calc {
                px: self.px,
                pct: self.pct,
            }
        }
    }

    #[inline]
    fn approx_px(self, vw: f32) -> f32 {
        self.px + vw * (self.pct / 100.0)
    }
}

fn eval_math_func(s: &str, fs: f32, root_fs: f32, vw: f32, vh: f32, depth: usize) -> Option<CalcVal> {
    if depth >= MAX_CALC_DEPTH {
        return None;
    }
    if let Some(inner) = extract_func_arg(s, "calc") {
        return eval_calc_val(inner, fs, root_fs, vw, vh, depth + 1);
    }
    if let Some(inner) = extract_func_arg(s, "min") {
        let args = split_top_level(inner, b',');
        let mut best: Option<CalcVal> = None;
        for arg in args {
            let v = eval_calc_val(arg.trim(), fs, root_fs, vw, vh, depth + 1)?;
            best = Some(match best {
                None => v,
                Some(cur) => {
                    if v.approx_px(vw) < cur.approx_px(vw) {
                        v
                    } else {
                        cur
                    }
                }
            });
        }
        return best;
    }
    if let Some(inner) = extract_func_arg(s, "max") {
        let args = split_top_level(inner, b',');
        let mut best: Option<CalcVal> = None;
        for arg in args {
            let v = eval_calc_val(arg.trim(), fs, root_fs, vw, vh, depth + 1)?;
            best = Some(match best {
                None => v,
                Some(cur) => {
                    if v.approx_px(vw) > cur.approx_px(vw) {
                        v
                    } else {
                        cur
                    }
                }
            });
        }
        return best;
    }
    if let Some(inner) = extract_func_arg(s, "clamp") {
        let args = split_top_level(inner, b',');
        if args.len() != 3 {
            return None;
        }
        let lo = eval_calc_val(args[0].trim(), fs, root_fs, vw, vh, depth + 1)?;
        let pref = eval_calc_val(args[1].trim(), fs, root_fs, vw, vh, depth + 1)?;
        let hi = eval_calc_val(args[2].trim(), fs, root_fs, vw, vh, depth + 1)?;
        // CSS spec: clamp(MIN, VAL, MAX) = max(MIN, min(VAL, MAX))
        let clamped_hi = if pref.approx_px(vw) < hi.approx_px(vw) {
            pref
        } else {
            hi
        };
        return Some(if clamped_hi.approx_px(vw) > lo.approx_px(vw) {
            clamped_hi
        } else {
            lo
        });
    }
    None
}

fn parse_length(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<Length> {
    let t = val.trim();
    if t.eq_ignore_ascii_case("auto") {
        return Some(Length::Auto);
    }
    if let Some(cv) = eval_math_func(t, fs, root_fs, vw, vh, 0) {
        return Some(cv.to_length());
    }
    if let Some(pct_str) = t.strip_suffix('%') {
        return pct_str.trim().parse::<f32>().ok().map(Length::Percent);
    }
    parse_length_px(t, fs, root_fs, vw, vh).map(Length::Px)
}

fn parse_nonneg_length(val: &str, fs: f32, root_fs: f32, vw: f32, vh: f32) -> Option<Length> {
    match parse_length(val, fs, root_fs, vw, vh)? {
        Length::Auto => None,
        Length::Px(px) => Some(Length::Px(px.max(0.0))),
        Length::Percent(p) => Some(Length::Percent(p.max(0.0))),
        Length::Calc { px, pct } => Some(Length::Calc { px, pct }),
    }
}

fn parse_4_edge_nonneg_lengths(
    val: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
) -> Option<[Length; 4]> {
    let vals: Vec<Length> = split_top_level_ws(val)
        .iter()
        .filter_map(|t| parse_nonneg_length(t, fs, root_fs, vw, vh))
        .collect();
    expand_4(&vals)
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
    if let Some(cv) = eval_math_func(s, font_size, root_font_size, vw, vh, 0) {
        return (cv.pct == 0.0).then_some(cv.px);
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
        "ch" | "ex" => font_size * 0.5,
        "lh" => font_size * 1.2,
        "rlh" => root_font_size * 1.2,
        "vw" | "dvw" | "svw" | "lvw" => vw / 100.0,
        "vh" | "dvh" | "svh" | "lvh" => vh / 100.0,
        "vmin" | "dvmin" | "svmin" | "lvmin" => vw.min(vh) / 100.0,
        "vmax" | "dvmax" | "svmax" | "lvmax" => vw.max(vh) / 100.0,
        "" if num == 0.0 => 1.0,
        _ => return None,
    };
    Some(num * factor)
}

fn eval_calc_val(
    expr: &str,
    fs: f32,
    root_fs: f32,
    vw: f32,
    vh: f32,
    depth: usize,
) -> Option<CalcVal> {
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
    if parser.pos == parser.input.len() && val.px.is_finite() && val.pct.is_finite() {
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

    fn parse_add_sub(&mut self) -> Option<CalcVal> {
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
                left = CalcVal {
                    px: left.px + right.px,
                    pct: left.pct + right.pct,
                    is_number: left.is_number && right.is_number,
                };
            } else {
                left = CalcVal {
                    px: left.px - right.px,
                    pct: left.pct - right.pct,
                    is_number: left.is_number && right.is_number,
                };
            }
        }
        Some(left)
    }

    fn parse_mul_div(&mut self) -> Option<CalcVal> {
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
                if left.is_number {
                    left = CalcVal {
                        px: right.px * left.px,
                        pct: right.pct * left.px,
                        is_number: right.is_number,
                    };
                } else if right.is_number {
                    left = CalcVal {
                        px: left.px * right.px,
                        pct: left.pct * right.px,
                        is_number: false,
                    };
                } else {
                    return None;
                }
            } else {
                if !right.is_number || right.px == 0.0 {
                    return None;
                }
                left = CalcVal {
                    px: left.px / right.px,
                    pct: left.pct / right.px,
                    is_number: left.is_number,
                };
            }
        }
        Some(left)
    }

    fn parse_primary(&mut self) -> Option<CalcVal> {
        self.skip_ws();
        let mut sign = 1.0f32;
        if self.peek() == Some(b'+') {
            self.pos += 1;
            self.skip_ws();
        } else if self.peek() == Some(b'-') {
            let next_is_digit = self
                .input
                .as_bytes()
                .get(self.pos + 1)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'.');
            if !next_is_digit {
                sign = -1.0;
                self.pos += 1;
                self.skip_ws();
            }
        }

        let apply_sign = |v: CalcVal, s: f32| CalcVal {
            px: v.px * s,
            pct: v.pct * s,
            is_number: v.is_number,
        };

        if self.peek() == Some(b'(') {
            self.pos += 1;
            let v = self.parse_add_sub()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(apply_sign(v, sign));
        }

        // Nested math functions: `calc(...)`, `min(...)`, `max(...)`, `clamp(...)`
        let rest = &self.input[self.pos..];
        let rest_bytes = rest.as_bytes();
        for fname in ["calc", "min", "max", "clamp"] {
            let flen = fname.len();
            if rest_bytes.len() > flen
                && rest_bytes[..flen].eq_ignore_ascii_case(fname.as_bytes())
                && rest_bytes[flen] == b'('
            {
                let (_inner, after) = read_balanced_parens(self.input, self.pos + flen);
                let call = &self.input[self.pos..after];
                self.pos = after;
                let v = eval_math_func(
                    call,
                    self.fs,
                    self.root_fs,
                    self.vw,
                    self.vh,
                    self.depth + 1,
                )?;
                return Some(apply_sign(v, sign));
            }
        }

        // CSS Values 4 `infinity` constant (used by Tailwind v4 `rounded-full: calc(infinity * 1px)`).
        if rest_bytes.len() >= 8
            && rest_bytes[..8].eq_ignore_ascii_case(b"infinity")
            && !rest_bytes
                .get(8)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        {
            self.pos += 8;
            return Some(CalcVal::num(1e6 * sign));
        }

        // Signed number + optional unit (`%` or alphabetic unit).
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
        if self.peek() == Some(b'%') {
            self.pos += 1;
            let pct = self.input[start..num_end].parse::<f32>().ok()?;
            return Some(apply_sign(CalcVal::pct(pct), sign));
        }
        while self.pos < bytes.len() && bytes[self.pos].is_ascii_alphabetic() {
            self.pos += 1;
        }
        let unit = &self.input[num_end..self.pos];
        if unit.is_empty() {
            let n = self.input[start..num_end].parse::<f32>().ok()?;
            Some(apply_sign(CalcVal::num(n), sign))
        } else {
            let px = parse_length_px(
                &self.input[start..self.pos],
                self.fs,
                self.root_fs,
                self.vw,
                self.vh,
            )?;
            Some(apply_sign(CalcVal::px(px), sign))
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
// Colors (#hex, rgb/rgba, hsl/hsla, hwb, oklch, oklab, color(), color-mix(), named)
// ---------------------------------------------------------------------------

pub fn parse_color(input: &str, current_color: Color) -> Option<Color> {
    parse_color_depth(input, current_color, 0)
}

fn parse_color_depth(input: &str, current_color: Color, depth: usize) -> Option<Color> {
    if depth > MAX_COLOR_MIX_DEPTH {
        return None;
    }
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
    if let Some(inner) = extract_func_arg(&low, "oklch") {
        return parse_oklch_func(inner);
    }
    if let Some(inner) = extract_func_arg(&low, "oklab") {
        return parse_oklab_func(inner);
    }
    if let Some(inner) = extract_func_arg(&low, "hwb") {
        return parse_hwb_func(inner);
    }
    if let Some(inner) = extract_func_arg(&low, "color") {
        return parse_color_space_func(inner);
    }
    if let Some(inner) = extract_func_arg(&low, "color-mix") {
        return parse_color_mix_func(inner, current_color, depth + 1);
    }
    named_css_color(&low)
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn oklab_to_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let r_lin = 4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
    let g_lin = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
    let b_lin = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3;

    (
        linear_to_srgb(r_lin),
        linear_to_srgb(g_lin),
        linear_to_srgb(b_lin),
    )
}

fn srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let rl = srgb_to_linear(r);
    let gl = srgb_to_linear(g);
    let bl = srgb_to_linear(b);
    let l = (0.4122214708 * rl + 0.5363325363 * gl + 0.0514459929 * bl).cbrt();
    let m = (0.2119034982 * rl + 0.6806995451 * gl + 0.1073969566 * bl).cbrt();
    let s = (0.0883024619 * rl + 0.2817188376 * gl + 0.6299787005 * bl).cbrt();
    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

fn split_space_and_alpha(inner: &str) -> (Vec<&str>, Option<&str>) {
    let (main, alpha_str) = match inner.find('/') {
        Some(idx) => (&inner[..idx], Some(inner[idx + 1..].trim())),
        None => (inner, None),
    };
    let parts: Vec<&str> = main.split_ascii_whitespace().collect();
    (parts, alpha_str)
}

fn parse_unit_or_pct(tok: &str, pct_scale: f32) -> Option<f32> {
    let t = tok.trim();
    if t == "none" {
        return Some(0.0);
    }
    if let Some(p) = t.strip_suffix('%') {
        p.trim().parse::<f32>().ok().map(|v| (v / 100.0) * pct_scale)
    } else {
        t.parse::<f32>().ok()
    }
}

fn parse_hue_deg(tok: &str) -> Option<f32> {
    let t = tok.trim();
    if t == "none" {
        return Some(0.0);
    }
    parse_angle_deg(t).or_else(|| t.parse::<f32>().ok())
}

#[inline]
fn rgba_f32_to_color(r: f32, g: f32, b: f32, alpha: u8) -> Color {
    Color::from_argb(
        alpha,
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn parse_oklab_func(inner: &str) -> Option<Color> {
    let (parts, alpha_str) = split_space_and_alpha(inner);
    if parts.len() < 3 {
        return None;
    }
    let l = parse_unit_or_pct(parts[0], 1.0)?.clamp(0.0, 1.0);
    let a = parse_unit_or_pct(parts[1], 0.4)?;
    let b = parse_unit_or_pct(parts[2], 0.4)?;
    let alpha = match alpha_str {
        Some(a_s) => parse_alpha(a_s)?,
        None => 255,
    };
    let (r, g, bl) = oklab_to_srgb(l, a, b);
    Some(rgba_f32_to_color(r, g, bl, alpha))
}

fn parse_oklch_func(inner: &str) -> Option<Color> {
    let (parts, alpha_str) = split_space_and_alpha(inner);
    if parts.len() < 3 {
        return None;
    }
    let l = parse_unit_or_pct(parts[0], 1.0)?.clamp(0.0, 1.0);
    let c = parse_unit_or_pct(parts[1], 0.4)?.max(0.0);
    let h_deg = parse_hue_deg(parts[2])?;
    let alpha = match alpha_str {
        Some(a_s) => parse_alpha(a_s)?,
        None => 255,
    };
    let (sin_h, cos_h) = h_deg.to_radians().sin_cos();
    let (r, g, b) = oklab_to_srgb(l, c * cos_h, c * sin_h);
    Some(rgba_f32_to_color(r, g, b, alpha))
}

fn parse_hwb_func(inner: &str) -> Option<Color> {
    let (parts, alpha_str) = split_space_and_alpha(inner);
    if parts.len() < 3 {
        return None;
    }
    let h = parse_hue_deg(parts[0])?.rem_euclid(360.0) / 360.0;
    let w = parse_unit_or_pct(parts[1], 1.0)?.clamp(0.0, 1.0);
    let bl = parse_unit_or_pct(parts[2], 1.0)?.clamp(0.0, 1.0);
    let alpha = match alpha_str {
        Some(a_s) => parse_alpha(a_s)?,
        None => 255,
    };
    let (r, g, b) = if w + bl >= 1.0 {
        let gray = w / (w + bl);
        (gray, gray, gray)
    } else {
        let (hr, hg, hb) = hsl_to_rgb(h, 1.0, 0.5);
        let factor = 1.0 - w - bl;
        (hr * factor + w, hg * factor + w, hb * factor + w)
    };
    Some(rgba_f32_to_color(r, g, b, alpha))
}

fn parse_color_space_func(inner: &str) -> Option<Color> {
    let (parts, alpha_str) = split_space_and_alpha(inner);
    if parts.len() < 4 {
        return None;
    }
    let space = parts[0];
    let c0 = parse_unit_or_pct(parts[1], 1.0)?;
    let c1 = parse_unit_or_pct(parts[2], 1.0)?;
    let c2 = parse_unit_or_pct(parts[3], 1.0)?;
    let alpha = match alpha_str {
        Some(a_s) => parse_alpha(a_s)?,
        None => 255,
    };
    match space {
        "srgb" => Some(rgba_f32_to_color(c0, c1, c2, alpha)),
        "srgb-linear" => Some(rgba_f32_to_color(
            linear_to_srgb(c0),
            linear_to_srgb(c1),
            linear_to_srgb(c2),
            alpha,
        )),
        "display-p3" => {
            let r_l = srgb_to_linear(c0);
            let g_l = srgb_to_linear(c1);
            let b_l = srgb_to_linear(c2);
            // Display-P3 linear -> sRGB linear
            let sr = 1.2249401 * r_l - 0.2249401 * g_l;
            let sg = -0.0420569 * r_l + 1.0420569 * g_l;
            let sb = -0.0196376 * r_l - 0.0786361 * g_l + 1.0982737 * b_l;
            Some(rgba_f32_to_color(
                linear_to_srgb(sr),
                linear_to_srgb(sg),
                linear_to_srgb(sb),
                alpha,
            ))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum HueInterp {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

fn interp_hue_deg(h1: f32, h2: f32, w2: f32, method: HueInterp) -> f32 {
    let a = h1.rem_euclid(360.0);
    let mut b = h2.rem_euclid(360.0);
    let mut diff = b - a;
    match method {
        HueInterp::Shorter => {
            if diff > 180.0 {
                diff -= 360.0;
            } else if diff < -180.0 {
                diff += 360.0;
            }
        }
        HueInterp::Longer => {
            if diff > 0.0 && diff < 180.0 {
                diff -= 360.0;
            } else if diff > -180.0 && diff <= 0.0 {
                diff += 360.0;
            }
        }
        HueInterp::Increasing => {
            if b < a {
                b += 360.0;
            }
            diff = b - a;
        }
        HueInterp::Decreasing => {
            if a < b {
                diff = b - a - 360.0;
            }
        }
    }
    (a + diff * w2).rem_euclid(360.0)
}

#[inline(never)]
fn parse_color_mix_func(inner: &str, cc: Color, depth: usize) -> Option<Color> {
    let args = split_top_level(inner, b',');
    if args.len() != 3 {
        return None;
    }

    let space_toks: Vec<&str> = args[0].split_ascii_whitespace().collect();
    if space_toks.len() < 2 || space_toks[0] != "in" {
        return None;
    }
    let space = space_toks[1];
    let hue_method = match space_toks.get(2).copied() {
        Some("longer") => HueInterp::Longer,
        Some("increasing") => HueInterp::Increasing,
        Some("decreasing") => HueInterp::Decreasing,
        _ => HueInterp::Shorter,
    };

    let parse_mix_item = |item: &str| -> Option<(Color, Option<f32>)> {
        let toks = split_top_level_ws(item.trim());
        match toks.len() {
            1 => Some((parse_color_depth(toks[0], cc, depth)?, None)),
            2 => {
                if let Some(p) = toks[0].strip_suffix('%').and_then(|s| s.trim().parse::<f32>().ok())
                {
                    Some((parse_color_depth(toks[1], cc, depth)?, Some(p)))
                } else if let Some(p) =
                    toks[1].strip_suffix('%').and_then(|s| s.trim().parse::<f32>().ok())
                {
                    Some((parse_color_depth(toks[0], cc, depth)?, Some(p)))
                } else {
                    None
                }
            }
            _ => None,
        }
    };

    let (c1, p1_opt) = parse_mix_item(args[1])?;
    let (c2, p2_opt) = parse_mix_item(args[2])?;

    let (p1, p2) = match (p1_opt, p2_opt) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    if p1 < 0.0 || p2 < 0.0 || p1 > 100.0 || p2 > 100.0 {
        return None;
    }
    let sum = p1 + p2;
    if sum <= 0.0 {
        return None;
    }
    let alpha_mult = if sum < 100.0 { sum / 100.0 } else { 1.0 };
    let w1 = p1 / sum;
    let w2 = p2 / sum;

    let a1 = c1.a() as f32 / 255.0;
    let a2 = c2.a() as f32 / 255.0;
    let a_interp = w1 * a1 + w2 * a2;
    if a_interp <= 1e-6 {
        return Some(Color::from_argb(0, 0, 0, 0));
    }
    let out_alpha = ((a_interp * alpha_mult).clamp(0.0, 1.0) * 255.0).round() as u8;

    let r1 = c1.r() as f32 / 255.0;
    let g1 = c1.g() as f32 / 255.0;
    let b1 = c1.b() as f32 / 255.0;
    let r2 = c2.r() as f32 / 255.0;
    let g2 = c2.g() as f32 / 255.0;
    let b2 = c2.b() as f32 / 255.0;

    let premul = |v1: f32, v2: f32| (w1 * a1 * v1 + w2 * a2 * v2) / a_interp;

    let (r, g, b) = match space {
        "srgb" => (premul(r1, r2), premul(g1, g2), premul(b1, b2)),
        "srgb-linear" => (
            linear_to_srgb(premul(srgb_to_linear(r1), srgb_to_linear(r2))),
            linear_to_srgb(premul(srgb_to_linear(g1), srgb_to_linear(g2))),
            linear_to_srgb(premul(srgb_to_linear(b1), srgb_to_linear(b2))),
        ),
        "oklab" => {
            let (l1, oa1, ob1) = srgb_to_oklab(r1, g1, b1);
            let (l2, oa2, ob2) = srgb_to_oklab(r2, g2, b2);
            oklab_to_srgb(premul(l1, l2), premul(oa1, oa2), premul(ob1, ob2))
        }
        "oklch" => {
            let (l1, oa1, ob1) = srgb_to_oklab(r1, g1, b1);
            let (l2, oa2, ob2) = srgb_to_oklab(r2, g2, b2);
            let ch1 = oa1.hypot(ob1);
            let ch2 = oa2.hypot(ob2);
            let h1_raw = ob1.atan2(oa1).to_degrees().rem_euclid(360.0);
            let h2_raw = ob2.atan2(oa2).to_degrees().rem_euclid(360.0);
            let achromatic1 = ch1 < 1e-5 || a1 <= 1e-6;
            let achromatic2 = ch2 < 1e-5 || a2 <= 1e-6;
            let h = match (achromatic1, achromatic2) {
                (true, true) => 0.0,
                (true, false) => h2_raw,
                (false, true) => h1_raw,
                (false, false) => interp_hue_deg(h1_raw, h2_raw, w2, hue_method),
            };
            let l = premul(l1, l2);
            let c = premul(ch1, ch2);
            let (sin_h, cos_h) = h.to_radians().sin_cos();
            oklab_to_srgb(l, c * cos_h, c * sin_h)
        }
        _ => return None,
    };

    Some(rgba_f32_to_color(r, g, b, out_alpha))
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
        if b == b'\\' && i + 1 < bytes.len() {
            i += 1 + char_len_at(input, i + 1);
            continue;
        }
        if let Some(q) = quote {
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
            if b == b'\\' && i + 1 < len {
                i += 1 + char_len_at(input, i + 1);
                continue;
            }
            if let Some(q) = quote {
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
        assert_eq!(span.style.padding.left, Length::Px(24.0));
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

        let BackgroundImage::LinearGradient(grad) = div.style.background_image.as_ref().unwrap()
        else {
            panic!("Expected LinearGradient");
        };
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
        assert_eq!(div.style.padding.bottom, Length::Px(15.0));
        assert_eq!(div.style.padding.left, Length::Px(10.0));
        assert_eq!(div.style.border_top.width, 2.0);
        assert_eq!(div.style.border_top.style, BorderStyle::Dashed);
        assert_eq!(
            div.style.border_radius,
            [
                Length::Px(4.0),
                Length::Px(8.0),
                Length::Px(4.0),
                Length::Px(8.0)
            ]
        );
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

    #[test]
    fn table_attrs_reach_cells_and_place_the_table() {
        let doc = parse_html(
            r##"<table border cellpadding="6" align="center"><tr><td>a</td><td class="p">b</td></tr>
            <tr><td><table><tr><td>c</td></tr></table></td></tr></table>"##,
        );
        let css = "td.p { padding: 2px; }";
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let table = &out.root.children[0];
        assert_eq!(table.style.border_top.width, 1.0);
        assert_eq!(table.style.margin.left, Length::Auto);
        assert_eq!(table.style.margin.right, Length::Auto);
        assert_eq!(table.style.text_align, TextAlign::Start);
        let mut cells = Vec::new();
        fn walk<'a>(n: &'a StyledNode, out: &mut Vec<&'a StyledNode>) {
            if matches!(&n.node.kind, DomNodeKind::Element(e) if e.tag == "td") {
                out.push(n);
            }
            for c in &n.children {
                walk(c, out);
            }
        }
        walk(table, &mut cells);
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0].style.padding.left, Length::Px(6.0));
        assert_eq!(cells[0].style.border_top.width, 1.0);
        // Author CSS wins over the attributes.
        assert_eq!(cells[1].style.padding.left, Length::Px(2.0));
        // The inner table has neither attribute.
        assert_eq!(cells[3].style.padding.left, Length::Px(1.0));
        assert_eq!(cells[3].style.border_top.width, 0.0);
    }

    #[test]
    fn resolves_before_after_pseudo_elements_and_attr_content() {
        let doc = parse_html(
            r#"<div class="badge" data-code="PRO">Body</div><div class="suppressed">Only</div><div class="dot"></div>"#,
        );
        let css = r#"
            .badge::before { content: "[" attr(data-code) "] "; color: red; display: inline-block; padding: 2px 6px; }
            .badge:after { content: " \2713"; font-weight: bold; }
            .suppressed::before { content: "Hidden"; }
            .suppressed::before { content: none; }
            .suppressed::after { content: normal; }
            .dot::before { content: ""; display: inline-block; width: 8px; height: 8px; background: #00f; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));

        let badge = &out.root.children[0];
        // Host itself must NOT absorb ::before styles or content
        assert_eq!(badge.style.content, None);
        assert_eq!(badge.children.len(), 3);
        let before = &badge.children[0];
        let after = &badge.children[2];
        assert!(matches!(&before.node.kind, DomNodeKind::Element(e) if e.tag == "::before"));
        assert_eq!(before.style.content.as_deref(), Some("[PRO] "));
        assert_eq!(before.style.color, Color::from_rgb(255, 0, 0));
        assert_eq!(before.style.display, Display::InlineBlock);
        assert_eq!(before.style.padding.left, Length::Px(6.0));
        assert!(matches!(&before.children[0].node.kind, DomNodeKind::Text(t) if t == "[PRO] "));

        assert!(matches!(&after.node.kind, DomNodeKind::Element(e) if e.tag == "::after"));
        assert_eq!(after.style.content.as_deref(), Some(" ✓"));
        assert_eq!(after.style.font_weight, 700);

        // `content: none` and `content: normal` must NOT generate pseudo nodes
        let suppressed = &out.root.children[1];
        assert_eq!(suppressed.children.len(), 1);
        assert!(matches!(&suppressed.children[0].node.kind, DomNodeKind::Text(t) if t == "Only"));

        // `content: ""` DOES generate an empty pseudo box
        let dot = &out.root.children[2];
        assert_eq!(dot.children.len(), 1);
        assert!(matches!(&dot.children[0].node.kind, DomNodeKind::Element(e) if e.tag == "::before"));
        assert_eq!(dot.children[0].style.content.as_deref(), Some(""));
        assert_eq!(dot.children[0].style.width, Length::Px(8.0));
        assert!(dot.children[0].children.is_empty());
    }

    #[test]
    fn parses_radial_gradient_bg_size_position_repeat_fixed_and_break_after() {
        let doc = parse_html(
            r#"<div class="rg"></div><div class="bg"></div><div class="bg2"></div><h2 class="h">Title</h2><div class="fix">Stamp</div>"#,
        );
        let css = r#"
            .rg {
                background-image: radial-gradient(circle closest-side at 25% 75%, #ff0000 0%, #0000ff 100%);
            }
            .bg {
                background-image: url("data:image/png;base64,AA==");
                background-size: cover;
                background-position: right bottom;
                background-repeat: no-repeat;
            }
            .bg2 {
                background: #eee url("hero.png") center/120px 60px repeat-x;
            }
            .h { page-break-after: avoid; }
            .fix { position: fixed; top: 10px; right: 12px; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));

        let rg = &out.root.children[0];
        let BackgroundImage::RadialGradient(rad) = rg.style.background_image.as_ref().unwrap()
        else {
            panic!("Expected RadialGradient");
        };
        assert_eq!(rad.shape, RadialShape::Circle);
        assert_eq!(rad.size, RadialSize::ClosestSide);
        assert_eq!(rad.center_x, Length::Percent(25.0));
        assert_eq!(rad.center_y, Length::Percent(75.0));
        assert_eq!(rad.stops.len(), 2);
        assert_eq!(rad.stops[0].color, Color::from_rgb(255, 0, 0));
        assert_eq!(rad.stops[1].color, Color::from_rgb(0, 0, 255));

        let bg = &out.root.children[1];
        assert!(matches!(
            bg.style.background_image.as_ref(),
            Some(BackgroundImage::Url(u)) if u == "data:image/png;base64,AA=="
        ));
        assert_eq!(bg.style.background_size, BackgroundSize::Cover);
        assert_eq!(
            bg.style.background_position,
            BackgroundPosition {
                x: Length::Percent(100.0),
                y: Length::Percent(100.0),
            }
        );
        assert_eq!(bg.style.background_repeat, BackgroundRepeat::NoRepeat);

        let bg2 = &out.root.children[2];
        assert_eq!(bg2.style.background_color, Some(Color::from_rgb(0xee, 0xee, 0xee)));
        assert_eq!(
            bg2.style.background_size,
            BackgroundSize::Explicit(Length::Px(120.0), Length::Px(60.0))
        );
        assert_eq!(
            bg2.style.background_position,
            BackgroundPosition {
                x: Length::Percent(50.0),
                y: Length::Percent(50.0),
            }
        );
        assert_eq!(bg2.style.background_repeat, BackgroundRepeat::RepeatX);

        let h = &out.root.children[3];
        assert_eq!(h.style.break_after, BreakValue::Avoid);

        let fix = &out.root.children[4];
        assert_eq!(fix.style.position, Position::Fixed);
        assert_eq!(fix.style.top, Length::Px(10.0));
        assert_eq!(fix.style.right, Length::Px(12.0));
    }

    #[test]
    fn parses_direction_unicode_bidi_and_html_dir_inheritance() {
        let doc = parse_html(
            r#"<html dir="rtl"><body>
                <div class="outer"><span class="inner">שלום</span></div>
                <div dir="ltr" class="override"><span class="child">ABC</span></div>
                <bdo dir="rtl">Hello</bdo>
            </body></html>"#,
        );
        let css = r#"
            .override { unicode-bidi: bidi-override; text-align: end; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));

        // `<html dir="rtl">` propagates to `<body>` and inherits into `.outer` and `.inner`.
        assert_eq!(out.root.style.direction, Direction::Rtl);
        assert_eq!(out.root.style.text_align, TextAlign::Start);
        assert_eq!(
            out.root.style.text_align.resolve(out.root.style.direction),
            TextAlign::Right
        );

        let elems: Vec<&StyledNode> = out
            .root
            .children
            .iter()
            .filter(|c| matches!(c.node.kind, DomNodeKind::Element(_)))
            .collect();

        let outer = elems[0];
        assert_eq!(outer.style.direction, Direction::Rtl);
        assert_eq!(outer.style.unicode_bidi, UnicodeBidi::Normal);
        let inner = &outer.children[0];
        assert_eq!(inner.style.direction, Direction::Rtl);

        // `dir="ltr"` overrides inherited RTL; `unicode-bidi` is NOT inherited by child elements.
        let ov = elems[1];
        assert_eq!(ov.style.direction, Direction::Ltr);
        assert_eq!(ov.style.unicode_bidi, UnicodeBidi::BidiOverride);
        assert_eq!(ov.style.text_align, TextAlign::End);
        assert_eq!(
            ov.style.text_align.resolve(ov.style.direction),
            TextAlign::Right
        );
        let ov_child = &ov.children[0];
        assert_eq!(ov_child.style.direction, Direction::Ltr);
        assert_eq!(ov_child.style.unicode_bidi, UnicodeBidi::Normal);

        // `<bdo dir="rtl">` gets UA `unicode-bidi: bidi-override` and passes it to its direct text child.
        let bdo = elems[2];
        assert_eq!(bdo.style.direction, Direction::Rtl);
        assert_eq!(bdo.style.unicode_bidi, UnicodeBidi::BidiOverride);
        let bdo_text = &bdo.children[0];
        assert_eq!(bdo_text.style.direction, Direction::Rtl);
        assert_eq!(bdo_text.style.unicode_bidi, UnicodeBidi::BidiOverride);
    }

    #[test]
    fn nested_grid_repeat_is_capped_without_oom() {
        let deep = parse_grid_tracks(
            "repeat(64, repeat(64, repeat(64, repeat(64, 1fr))))",
            16.0,
            16.0,
            800.0,
            600.0,
        );
        assert!(
            deep.len() <= MAX_GRID_TRACKS,
            "deeply nested repeat must be capped at <= {MAX_GRID_TRACKS}, got {}",
            deep.len()
        );

        let two_level = parse_grid_tracks(
            "repeat(64, repeat(64, 1fr))",
            16.0,
            16.0,
            800.0,
            600.0,
        );
        assert_eq!(
            two_level.len(),
            MAX_GRID_TRACKS,
            "2-level repeat(64, repeat(64, 1fr)) should cap cleanly at {MAX_GRID_TRACKS}"
        );

        let normal = parse_grid_tracks("repeat(4, 1fr) 20px", 16.0, 16.0, 800.0, 600.0);
        assert_eq!(normal.len(), 5);
    }

    #[test]
    fn parses_escaped_tailwind_selectors_and_hex_escapes() {
        let doc = parse_html(
            r#"<div class="w-1/2 p-1.5 bg-slate-900/50 print:hidden md:grid-cols-2 w-[200px] bg-[#1e293b] 2xl:text-lg" id="sec:1.2">Hello</div>"#,
        );
        let css = r#"
            .w-1\/2 { width: 50%; }
            .p-1\.5 { padding: 6px; }
            .bg-slate-900\/50 { opacity: 0.5; }
            .print\:hidden { display: none; }
            .md\:grid-cols-2 { grid-template-columns: repeat(2, 1fr); }
            .w-\[200px\] { min-width: 200px; }
            .bg-\[\#1e293b\] { background-color: #1e293b; }
            .\32 xl\:text-lg { font-size: 18px; }
            #sec\:1\.2 { color: #123456; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        assert_eq!(div.style.width, Length::Percent(50.0));
        assert_eq!(div.style.padding.top, Length::Px(6.0));
        assert!((div.style.opacity - 0.5).abs() < 0.001);
        assert_eq!(div.style.display, Display::None);
        assert_eq!(div.style.grid_template_columns.len(), 2);
        assert_eq!(div.style.min_width, Length::Px(200.0));
        assert_eq!(div.style.background_color, Some(Color::from_rgb(0x1e, 0x29, 0x3b)));
        assert_eq!(div.style.font_size, 18.0);
        assert_eq!(div.style.color, Color::from_rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn resolves_cascade_layers_normal_and_important_precedence() {
        let doc = parse_html(r#"<div id="box" class="a b c">Hi</div>"#);
        let css = r#"
            @layer theme, base, components, utilities;

            @layer utilities {
                .a { color: #0000ff; padding-top: 20px !important; }
            }
            @layer base {
                #box.a { color: #ff0000; padding-top: 10px !important; margin-top: 12px !important; }
            }
            /* Unlayered beats layered for normal, but loses to layered for !important */
            .b { background-color: #00ff00; margin-top: 4px !important; }
            @layer utilities {
                #box.b { background-color: #111111; }
            }
            @layer {
                .c { font-size: 22px; }
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        // Normal: utilities > base even though base had #id specificity!
        assert_eq!(div.style.color, Color::from_rgb(0, 0, 255));
        // Normal: unlayered > layered even though utilities had #id specificity!
        assert_eq!(div.style.background_color, Some(Color::from_rgb(0, 255, 0)));
        // !important: reversed! base beats utilities!
        assert_eq!(div.style.padding.top, Length::Px(10.0));
        // !important: layered beats unlayered!
        assert_eq!(div.style.margin.top, Length::Px(12.0));
        // Anonymous layer works.
        assert_eq!(div.style.font_size, 22.0);
    }

    #[test]
    fn supports_at_property_initials_and_non_inheritance() {
        let doc = parse_html(r#"<div class="parent"><span class="child">Hi</span></div>"#);
        let css = r#"
            @property --tw-border-style {
                syntax: "*";
                inherits: false;
                initial-value: solid;
            }
            @property --brand-color {
                syntax: "<color>";
                inherits: true;
                initial-value: #2563eb;
            }
            .parent {
                --tw-border-style: dashed;
                --brand-color: #dc2626;
                border-width: 2px;
                border-style: var(--tw-border-style);
            }
            .child {
                border-width: 1px;
                border-style: var(--tw-border-style);
                color: var(--brand-color);
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let parent = &out.root.children[0];
        let child = &parent.children[0];
        assert_eq!(parent.style.border_top.style, BorderStyle::Dashed);
        // inherits: false resets child back to initial-value (`solid`)!
        assert_eq!(child.style.border_top.style, BorderStyle::Solid);
        // inherits: true inherits parent's override (`#dc2626`)!
        assert_eq!(child.style.color, Color::from_rgb(0xdc, 0x26, 0x26));
    }

    #[test]
    fn supports_native_css_nesting_and_nested_media() {
        let doc = parse_html(
            r#"<div class="card"><h2 class="title">T</h2><p class="item">A</p><p class="item">B</p></div>"#,
        );
        let css = r#"
            .card {
                padding: 12px;
                > .title { font-weight: bold; }
                .item { color: #333333; }
                &::before { content: "*"; }
                :where(& > :not(:last-child)) { margin-bottom: 8px; }
                @media (width >= 640px) {
                    padding: 24px;
                    > .title { font-size: 20px; }
                }
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let card = &out.root.children[0];
        assert_eq!(card.style.padding.top, Length::Px(24.0));
        // children: [::before, h2, p(A), p(B)]
        assert!(matches!(&card.children[0].node.kind, DomNodeKind::Element(e) if e.tag == "::before"));
        let h2 = &card.children[1];
        let p_a = &card.children[2];
        let p_b = &card.children[3];
        assert_eq!(h2.style.font_weight, 700);
        assert_eq!(h2.style.font_size, 20.0);
        assert_eq!(h2.style.margin.bottom, Length::Px(8.0));
        assert_eq!(p_a.style.color, Color::from_rgb(0x33, 0x33, 0x33));
        assert_eq!(p_a.style.margin.bottom, Length::Px(8.0));
        assert_ne!(p_b.style.margin.bottom, Length::Px(8.0));
    }

    #[test]
    fn parses_modern_color_functions_and_gradient_colorspace() {
        let cc = Color::from_rgb(10, 20, 30);

        // oklch white & black & Tailwind blue-500 + alpha
        assert_eq!(parse_color("oklch(1 0 0)", cc), Some(Color::from_rgb(255, 255, 255)));
        assert_eq!(parse_color("oklch(0 0 0)", cc), Some(Color::from_rgb(0, 0, 0)));
        let blue500 = parse_color("oklch(62.3% 0.214 259.815)", cc).unwrap();
        assert!(blue500.b() > 230 && blue500.g() > 100 && blue500.r() < 80);
        let semi = parse_color("oklch(62.3% 0.214 259.815 / 50%)", cc).unwrap();
        assert_eq!(semi.a(), 128);

        // oklab
        let red_lab = parse_color("oklab(0.627955 0.224863 0.125846)", cc).unwrap();
        assert!(red_lab.r() >= 250 && red_lab.g() <= 5 && red_lab.b() <= 5);

        // hwb
        assert_eq!(parse_color("hwb(0 0% 0%)", cc), Some(Color::from_rgb(255, 0, 0)));
        assert_eq!(parse_color("hwb(0 60% 60%)", cc), Some(Color::from_rgb(128, 128, 128)));

        // color(srgb ...)
        assert_eq!(
            parse_color("color(srgb 1 0.5 0 / 0.5)", cc),
            Some(Color::from_argb(128, 255, 128, 0))
        );

        // color-mix with transparent (Tailwind v4 opacity utility!)
        let mix_alpha =
            parse_color("color-mix(in oklab, oklch(62.3% 0.214 259.815) 20%, transparent)", cc)
                .unwrap();
        assert_eq!(mix_alpha.a(), 51);
        assert!((mix_alpha.r() as i16 - blue500.r() as i16).abs() <= 2);
        assert!((mix_alpha.g() as i16 - blue500.g() as i16).abs() <= 2);
        assert!((mix_alpha.b() as i16 - blue500.b() as i16).abs() <= 2);

        let mix_srgb = parse_color("color-mix(in srgb, #ff0000 50%, #0000ff)", cc).unwrap();
        assert_eq!(mix_srgb, Color::from_rgb(128, 0, 128));

        let mix_oklch = parse_color("color-mix(in oklch, #ff0000, #0000ff)", cc).unwrap();
        assert_eq!(mix_oklch.a(), 255);

        // Gradient `in oklab` / `in oklch` headers
        let lg = parse_linear_gradient("linear-gradient(to right in oklab, #ff0000, #0000ff)", cc)
            .expect("linear-gradient in oklab");
        assert_eq!(lg.angle_deg, 90.0);
        assert_eq!(lg.stops.len(), 2);

        let rg = parse_radial_gradient(
            "radial-gradient(circle at center in oklch, #ff0000, #0000ff)",
            cc,
            16.0,
            16.0,
            800.0,
            600.0,
        )
        .expect("radial-gradient in oklch");
        assert_eq!(rg.shape, RadialShape::Circle);
        assert_eq!(rg.stops.len(), 2);
    }

    #[test]
    fn supports_selectors_level_4_is_where_not_list_and_has() {
        let doc = parse_html(
            r#"
            <div id="hero" class="card"><span class="badge">New</span></div>
            <div class="card"><p><span>Inner</span></p></div>
            <h2 class="heading">Title</h2><p class="lead">Lead</p><div class="footer">End</div>
            <span class="a">A</span><span class="b">B</span><span class="c">C</span>
            "#,
        );
        let css = r#"
            :where(#hero, .card) { color: #ff0000; }
            div { color: #0000ff; }
            :is(#hero, .other) { background-color: #eeeeee; }
            span:not(.a, .b) { font-weight: bold; }
            .card:has(> .badge) { border-top: 2px solid #00aa00; }
            .card:has(span) { padding-top: 10px; }
            h2:has(+ p.lead) { font-size: 26px; }
            h2:has(~ .footer) { letter-spacing: 2px; }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let elems: Vec<&StyledNode> = out
            .root
            .children
            .iter()
            .filter(|c| matches!(c.node.kind, DomNodeKind::Element(_)))
            .collect();

        let card1 = elems[0];
        let card2 = elems[1];
        let h2 = elems[2];
        let span_a = elems[5];
        let span_b = elems[6];
        let span_c = elems[7];

        // :where(#hero) has 0 specificity, so `div` wins!
        assert_eq!(card1.style.color, Color::from_rgb(0, 0, 255));
        // :is(#hero, .other) matches #hero
        assert_eq!(card1.style.background_color, Some(Color::from_rgb(0xee, 0xee, 0xee)));
        assert_eq!(card2.style.background_color, None);

        // :not(.a, .b) excludes BOTH .a and .b, matching only .c
        assert_eq!(span_a.style.font_weight, 400);
        assert_eq!(span_b.style.font_weight, 400);
        assert_eq!(span_c.style.font_weight, 700);

        // :has(> .badge) matches direct child only, :has(span) matches any descendant
        assert_eq!(card1.style.border_top.width, 2.0);
        assert_eq!(card2.style.border_top.width, 0.0);
        assert_eq!(card1.style.padding.top, Length::Px(10.0));
        assert_eq!(card2.style.padding.top, Length::Px(10.0));

        // :has(+ p.lead) and :has(~ .footer)
        assert_eq!(h2.style.font_size, 26.0);
        assert_eq!(h2.style.letter_spacing, 2.0);
    }

    #[test]
    fn evaluates_media_queries_level_4_range_syntax() {
        let doc = parse_html("<p>Media</p>");
        let css = r#"
            @media (width >= 40rem) { p { font-size: 18px; } }
            @media (width <= 600px) { p { font-size: 10px; } }
            @media (400px <= width <= 900px) { p { color: #008000; } }
            @media (width < 500px) { p { color: #ff0000; } }
        "#;
        // viewport_width_px = 800.0 (40rem = 640px)
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let p = &out.root.children[0];
        assert_eq!(p.style.font_size, 18.0);
        assert_eq!(p.style.color, Color::from_rgb(0, 128, 0));
    }

    #[test]
    fn applies_html_root_font_size_for_rem_and_html_vars() {
        let doc = parse_html(r#"<html class="dark"><body><p class="txt">Hi</p></body></html>"#);
        let css = r#"
            html { font-size: 10px; --ink: #222222; }
            html.dark .txt { color: var(--ink); font-size: 1.5rem; margin-top: 2rem; }
        "#;
        let out = compute_styles_with_html(
            &doc.body,
            doc.html_element.as_ref(),
            &[css.to_string()],
            &default_ctx("print"),
        );
        let p = &out.root.children[0];
        assert_eq!(p.style.font_size, 15.0);
        assert_eq!(p.style.margin.top, Length::Px(20.0));
        assert_eq!(p.style.color, Color::from_rgb(0x22, 0x22, 0x22));

        // Percentage `html { font-size: 62.5%; }` -> 10px root -> 2rem == 20px
        let doc2 = parse_html("<p>Pct</p>");
        let out2 = compute_styles(
            &doc2.body,
            &["html { font-size: 62.5%; } p { padding-top: 2rem; }".to_string()],
            &default_ctx("print"),
        );
        assert_eq!(out2.root.children[0].style.padding.top, Length::Px(20.0));
    }

    #[test]
    fn supports_logical_properties_ltr_and_rtl() {
        let doc = parse_html(
            r#"<div class="ltr">L</div><div class="rtl" dir="rtl">R</div>"#,
        );
        let css = r#"
            div {
                inline-size: 300px;
                block-size: 80px;
                margin-inline-start: 12px;
                margin-inline-end: 24px;
                margin-block: 6px 10px;
                padding-inline: 8px 16px;
                padding-block-start: 4px;
                padding-block-end: 14px;
                inset-inline-start: 5px;
                inset-block-end: 9px;
                border-inline-start: 3px solid #112233;
                border-block: 1px dashed #445566;
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let ltr = &out.root.children[0];
        let rtl = &out.root.children[1];

        assert_eq!(ltr.style.width, Length::Px(300.0));
        assert_eq!(ltr.style.height, Length::Px(80.0));
        assert_eq!(ltr.style.margin.left, Length::Px(12.0));
        assert_eq!(ltr.style.margin.right, Length::Px(24.0));
        assert_eq!(ltr.style.margin.top, Length::Px(6.0));
        assert_eq!(ltr.style.margin.bottom, Length::Px(10.0));
        assert_eq!(ltr.style.padding.left, Length::Px(8.0));
        assert_eq!(ltr.style.padding.right, Length::Px(16.0));
        assert_eq!(ltr.style.padding.top, Length::Px(4.0));
        assert_eq!(ltr.style.padding.bottom, Length::Px(14.0));
        assert_eq!(ltr.style.left, Length::Px(5.0));
        assert_eq!(ltr.style.bottom, Length::Px(9.0));
        assert_eq!(ltr.style.border_left.width, 3.0);
        assert_eq!(ltr.style.border_right.width, 0.0);
        assert_eq!(ltr.style.border_top.width, 1.0);
        assert_eq!(ltr.style.border_bottom.width, 1.0);

        // RTL mirrors inline-start -> right and inline-end -> left!
        assert_eq!(rtl.style.margin.right, Length::Px(12.0));
        assert_eq!(rtl.style.margin.left, Length::Px(24.0));
        assert_eq!(rtl.style.padding.right, Length::Px(8.0));
        assert_eq!(rtl.style.padding.left, Length::Px(16.0));
        assert_eq!(rtl.style.right, Length::Px(5.0));
        assert_eq!(rtl.style.border_right.width, 3.0);
        assert_eq!(rtl.style.border_left.width, 0.0);
    }

    #[test]
    fn supports_calc_percent_clamp_modern_units_pct_radius_translate_empty_vars_and_border_currentcolor() {
        let doc = parse_html(r#"<div class="box">Box</div>"#);
        let css = r#"
            :root { --tw-ring-inset: ; }
            .box {
                color: #2563eb;
                width: calc(100% - 20px);
                flex-basis: calc(50% - 8px);
                font-size: clamp(12px, 2vw, 24px);
                min-height: 10dvh;
                letter-spacing: 0.5ch;
                padding: 5% 10%;
                border-radius: 50%;
                transform: translate(-50%, -50%);
                border-width: 2px;
                border-style: solid;
                margin-left: min(2rem, 20px);
                margin-right: max(10px, 1rem);
                content: var(--tw-ring-inset, "FALLBACK");
            }
        "#;
        // vw = 800, vh = 600 -> 2vw = 16px, 10dvh = 60px, 0.5ch = 0.5 * (16 * 0.5) = 4px
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        let div = &out.root.children[0];
        assert_eq!(div.style.width, Length::Calc { px: -20.0, pct: 100.0 });
        assert_eq!(div.style.flex_basis, Length::Calc { px: -8.0, pct: 50.0 });
        assert_eq!(div.style.font_size, 16.0);
        assert_eq!(div.style.min_height, Length::Px(60.0));
        assert_eq!(div.style.letter_spacing, 4.0);
        assert_eq!(div.style.padding.top, Length::Percent(5.0));
        assert_eq!(div.style.padding.right, Length::Percent(10.0));
        assert_eq!(div.style.border_radius, [Length::Percent(50.0); 4]);
        let tf = div.style.transform.unwrap();
        assert_eq!(tf.translate_x_pct, -50.0);
        assert_eq!(tf.translate_y_pct, -50.0);
        assert_eq!(tf.resolved_translate(200.0, 100.0), (-100.0, -50.0));
        // Border color defaults to None -> resolves to currentColor (`#2563eb`)!
        assert_eq!(div.style.border_top.color, None);
        assert_eq!(
            div.style.border_top.resolved_color(div.style.color),
            Color::from_rgb(0x25, 0x63, 0xeb)
        );
        assert_eq!(div.style.margin.left, Length::Px(20.0));
        assert_eq!(div.style.margin.right, Length::Px(16.0));
        // Empty custom property `--tw-ring-inset: ;` resolves to `""` (not fallback `"FALLBACK"`)!
        assert_eq!(div.style.content, None); // `content: ` empty -> ignored rather than `"FALLBACK"`!
    }

    #[test]
    fn parses_unicode_range_variable_weight_and_opentype_text_properties() {
        assert_eq!(
            parse_unicode_range("U+0000-00FF, U+0131, U+04??, u+2000-206F"),
            vec![
                (0x0000, 0x00FF),
                (0x0131, 0x0131),
                (0x0400, 0x04FF),
                (0x2000, 0x206F),
            ]
        );

        let doc = parse_html(r#"<div class="box"><span class="child">1234</span></div>"#);
        let css = r#"
            @font-face {
                font-family: "InterVar";
                font-weight: 100 900;
                unicode-range: U+0000-00FF, U+04??;
                src: url("data:font/woff2;base64,AAEAAA==") format("woff2");
            }
            .box {
                word-break: keep-all;
                overflow-wrap: break-word;
                font-variant-numeric: tabular-nums slashed-zero;
                font-kerning: none;
                font-feature-settings: "tnum", "liga" 0, 'ss01' 2;
            }
            .child {
                word-wrap: anywhere;
            }
        "#;
        let out = compute_styles(&doc.body, &[css.to_string()], &default_ctx("print"));
        assert_eq!(out.font_faces.len(), 1);
        assert_eq!(out.font_faces[0].weight, 100);
        assert_eq!(out.font_faces[0].weight_max, 900);
        assert_eq!(out.font_faces[0].data_base64.as_deref(), Some("AAEAAA=="));
        assert_eq!(
            out.font_faces[0].unicode_ranges,
            vec![(0x0000, 0x00FF), (0x0400, 0x04FF)]
        );

        let box_node = &out.root.children[0];
        assert_eq!(box_node.style.word_break, WordBreak::KeepAll);
        assert_eq!(box_node.style.overflow_wrap, OverflowWrap::BreakWord);
        assert_eq!(box_node.style.font_kerning, FontKerning::None);
        assert_eq!(
            box_node.style.font_variant_numeric.0,
            FontVariantNumeric::TABULAR_NUMS | FontVariantNumeric::SLASHED_ZERO
        );
        assert!(box_node.style.has_opentype_features());
        let feats = box_node.style.font_feature_settings.as_ref().unwrap();
        assert_eq!(feats.as_ref(), &[(*b"tnum", 1), (*b"liga", 0), (*b"ss01", 2)]);

        // Child inherits font-variant-numeric/feature-settings/word-break and overrides overflow-wrap via word-wrap alias.
        let child = &box_node.children[0];
        assert_eq!(child.style.word_break, WordBreak::KeepAll);
        assert_eq!(child.style.overflow_wrap, OverflowWrap::Anywhere);
        assert_eq!(child.style.font_kerning, FontKerning::None);
        assert_eq!(
            child.style.font_variant_numeric.0,
            FontVariantNumeric::TABULAR_NUMS | FontVariantNumeric::SLASHED_ZERO
        );
    }

    #[test]
    fn page_pseudo_rules_isolate_first_left_right_without_clobbering_default() {
        let html = r#"<style>
            @page { size: A4; margin: 20px; }
            @page :first { margin-top: 80px; }
            @page :left { margin-left: 40px; }
            @page :right { margin-right: 45px; }
        </style><p>Hello</p>"#;
        let doc = parse_html(html);
        let out = compute_styles(&doc.body, &doc.styles, &default_ctx("print"));

        assert_eq!(out.page_rule.margin_top, Some(20.0));
        assert_eq!(out.page_rule.margin_left, Some(20.0));
        assert_eq!(out.page_rule.margin_right, Some(20.0));

        // Page 1 (idx 0): default + :right + :first (:first wins on margin-top!)
        let p0 = out.page_rules.resolved_for_page(0);
        assert_eq!(p0.margin_top, Some(80.0));
        assert_eq!(p0.margin_right, Some(45.0));
        assert_eq!(p0.margin_left, Some(20.0));

        // Page 2 (idx 1): default + :left
        let p1 = out.page_rules.resolved_for_page(1);
        assert_eq!(p1.margin_top, Some(20.0));
        assert_eq!(p1.margin_left, Some(40.0));
        assert_eq!(p1.margin_right, Some(20.0));
    }

    #[test]
    fn parses_grid_full_span_autofit_aspect_ratio_overflow_axes_and_hidden_details() {
        let html = r#"<style>
            .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); }
            .full { grid-column: 1 / -1; aspect-ratio: 16 / 9; overflow-x: hidden; overflow-y: visible; text-overflow: ellipsis; }
            table { table-layout: fixed; }
            p { orphans: 3; widows: 4; }
        </style>
        <div class="grid"><div class="full">Banner</div></div>
        <div hidden id="h">Secret</div>
        <details><summary>Sum</summary><p>HiddenBody</p>RawHidden</details>
        <table><tr><td>A</td></tr></table>
        <p>Text</p>"#;
        let doc = parse_html(html);
        let out = compute_styles(&doc.body, &doc.styles, &default_ctx("print"));

        let elems: Vec<&StyledNode> = out
            .root
            .children
            .iter()
            .filter(|c| matches!(c.node.kind, DomNodeKind::Element(_)))
            .collect();
        let grid = elems[0];
        assert!(matches!(
            grid.style.grid_template_columns.as_slice(),
            [GridTrack::RepeatAuto { fit: true, .. }]
        ));
        let full = &grid.children[0];
        assert_eq!(full.style.grid_column_start, GridLine::Line(1));
        assert_eq!(full.style.grid_column_end, GridLine::Line(-1));
        assert!((full.style.aspect_ratio.unwrap() - (16.0 / 9.0)).abs() < 0.001);
        assert_eq!(full.style.overflow_x, Overflow::Hidden);
        assert_eq!(full.style.overflow_y, Overflow::Visible);
        assert!(full.style.text_overflow_ellipsis);

        let hidden_div = elems[1];
        assert_eq!(hidden_div.style.display, Display::None);

        let details = elems[2];
        assert_eq!(details.children[0].style.display, Display::Block); // summary
        assert_eq!(details.children[1].style.display, Display::None); // hidden <p>
        assert_eq!(details.children.len(), 2); // raw text node omitted when closed

        let table = elems[3];
        assert!(table.style.table_layout_fixed);

        let para = elems[4];
        assert_eq!(para.style.orphans, 3);
        assert_eq!(para.style.widows, 4);
    }

    #[test]
    fn parses_page_margin_boxes_with_counters_and_first_override() {
        let html = r#"<style>
            @page {
                size: A4;
                margin: 20mm 15mm;
                @top-left { content: "Confidential"; font-size: 9pt; color: #555; }
                @bottom-right { content: "Page " counter(page) " / " counter(pages); font-weight: bold; }
            }
            @page :first {
                @top-left { content: none; }
            }
        </style><p>Body</p>"#;
        let doc = parse_html(html);
        let out = compute_styles(&doc.body, &doc.styles, &default_ctx("print"));

        let p2 = out.page_rules.resolved_for_page(1);
        assert!(p2.has_margin_boxes());
        let tl = p2.top_left.as_ref().expect("@top-left parsed");
        assert_eq!(tl.eval_text(2, 5), "Confidential");
        assert!((tl.font_size.unwrap() - 12.0).abs() < 0.1);
        let br = p2.bottom_right.as_ref().expect("@bottom-right parsed");
        assert_eq!(br.eval_text(2, 5), "Page 2 / 5");
        assert_eq!(br.font_weight, Some(700));

        // :first clears @top-left via `content: none`
        let p1 = out.page_rules.resolved_for_page(0);
        assert!(p1.top_left.as_ref().unwrap().is_empty());
        assert_eq!(p1.bottom_right.as_ref().unwrap().eval_text(1, 5), "Page 1 / 5");
    }

    #[test]
    fn text_indent_parses_inherits_and_resets() {
        let ctx = StyleContext {
            media_type: "print".to_string(),
            media_features: Vec::new(),
            viewport_width_px: 794.0,
            viewport_height_px: 1123.0,
        };
        let indent = |css: &str| {
            let html = format!(
                r#"<div style="font-size:20px;text-indent:2em"><p style="font-size:10px;{css}">x</p></div>"#
            );
            let doc = parse_html(&html);
            let out = compute_styles(&doc.body, &[], &ctx);
            out.root.children[0].children[0].style.text_indent
        };
        // The computed length is inherited, not the `em`.
        assert_eq!(indent(""), Length::Px(40.0));
        assert_eq!(indent("text-indent: 3em"), Length::Px(30.0));
        assert_eq!(indent("text-indent: -1in"), Length::Px(-96.0));
        assert_eq!(indent("text-indent: 12.5%"), Length::Percent(12.5));
        assert_eq!(
            indent("text-indent: calc(10% - 4px)"),
            Length::Calc { px: -4.0, pct: 10.0 }
        );
        assert_eq!(indent("text-indent: 5px; text-indent: inherit"), Length::Px(40.0));
        assert_eq!(indent("text-indent: 5px; text-indent: UNSET"), Length::Px(40.0));
        assert_eq!(indent("text-indent: initial"), Length::Px(0.0));
        for invalid in ["auto", "nan%", "inf%", "5", "2em hanging", "bogus"] {
            assert_eq!(
                indent(&format!("text-indent: 5px; text-indent: {invalid}")),
                Length::Px(5.0),
                "{invalid}"
            );
        }
    }
}
