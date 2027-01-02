//! Computed styles: selector matching, the cascade and inheritance.

use crate::gridcss::{Bound, GridLine, Template, Track};
use crate::css::*;
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::effects::{Backgrounds, BgSize, Effects, Filter, Step};
use crate::look::{Look, Part};
use crate::map::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Auto,
    Px(f32),
    Pct(f32),
    /// calc(): pixels plus a percentage.
    Calc(f32, f32),
    /// min(), max() or clamp() of lengths and shares: its number in a list (see `Share`).
    Pick(u32),
    /// `min-content`, `max-content` and `fit-content`: the content decides.
    Min,
    Max,
    Fit,
    /// Of a flex basis: `content`.
    Content,
}
impl Size {
    pub fn resolve(self, base: f32) -> Option<f32> {
        match self {
            Size::Auto | Size::Min | Size::Max | Size::Fit | Size::Content => None,
            Size::Px(v) => Some(v),
            Size::Pct(p) => Some(base * p / 100.0),
            Size::Calc(px, p) => Some(px + base * p / 100.0),
            Size::Pick(i) => Some(share(i).of(base)),
        }
    }
    /// Is it, or may it be, a share of something?
    pub fn is_share(self) -> bool {
        matches!(self, Size::Pct(_) | Size::Calc(..) | Size::Pick(_))
    }
    pub fn or0(self, base: f32) -> f32 {
        self.resolve(base).unwrap_or(0.0)
    }
    pub fn is_auto(self) -> bool {
        self == Size::Auto
    }
    /// The size in pixels, a share only if what it is a share of is known.
    pub fn known(self, base: Option<f32>) -> Option<f32> {
        match self {
            Size::Px(v) => Some(v),
            _ => base.and_then(|b| self.resolve(b)),
        }
    }
    /// Is it a keyword for a size that comes from the content?
    pub fn by_content(self) -> bool {
        matches!(self, Size::Min | Size::Max | Size::Fit)
    }
}

/// A box shadow with its lengths in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowC {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineH {
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VAlignC {
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    Px(f32),
    Pct(f32),
}

/// Lines under, over or through text, as the box that asked for them has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deco {
    /// 1 under, 2 over, 4 through.
    pub lines: u8,
    pub color: Color,
    pub style: Stroke,
    pub thick: f32,
    /// The thickness was left to the browser.
    pub auto: bool,
    /// How far under the baseline the line under the text is to be; none leaves it to the browser.
    pub offset: Option<f32>,
    /// It goes under everything in the line.
    pub under: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub display: Display,
    /// `display: flow-root`: a block that holds its floats and its children's margins. `display` says block.
    pub flow_root: bool,
    pub position: Position,
    pub float: Float,
    pub clear: Clear,
    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub max_width: Size,
    pub min_height: Size,
    pub max_height: Size,
    /// top, right, bottom, left
    pub margin: [Size; 4],
    pub padding: [Size; 4],
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Option<Color>; 4],
    pub offset: [Size; 4],
    pub color: Color,
    pub background_color: Color,
    pub bg: Rc<Backgrounds>,
    pub font_family: Rc<[String]>,
    pub font_size: f32,
    /// The size was given as so many pixels, here or further up, and not by a word or not at all.
    pub exact_size: bool,
    pub font_weight: u16,
    pub italic: bool,
    /// Which of the shapes a font has are wanted.
    pub look: Rc<crate::look::Look>,
    pub line_height: LineH,
    pub text_align: TextAlign,
    /// `direction: rtl`: blocks, lines and flex containers start at the right. Letters are not reordered.
    pub rtl: bool,
    /// The lines this box itself asks for, which is not inherited.
    pub text_decoration: u8,
    /// Those its text has: its own, and those of the boxes around it, outermost first.
    pub decos: Option<Rc<Vec<Deco>>>,
    pub text_indent: Size,
    pub text_transform: TextTransform,
    pub white_space: WhiteSpace,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub vertical_align: VAlignC,
    pub z_index: Option<i32>,
    /// Of both directions together: `Visible` unless the box is one that scrolls, if only by script.
    pub overflow: Overflow,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    /// It scrolls without showing a bar.
    pub no_bars: bool,
    pub thin_bars: bool,
    pub visibility: Visibility,
    pub pointer_events: bool,
    /// Width, style, colour (`None` is the text's) and distance from the border box.
    pub outline: (f32, BorderStyle, Option<Color>, f32),
    pub cursor: Cursor,
    pub user_select: UserSelect,
    /// What `::selection` says of this element, or of one it is in.
    pub selection: Option<Rc<Selected>>,
    pub anim: Rc<crate::anim::Spec>,
    pub list_style_type: ListType,
    pub list_style_inside: bool,
    pub content: Option<Rc<[ContentItem]>>,
    /// `counter-reset`, `counter-increment` and `counter-set`.
    pub counters: [Option<Rc<[(String, i32)]>>; 3],
    /// The marks of quotations, outermost first; `None` is the browser's own choice.
    pub quotes: Option<Rc<[(String, String)]>>,
    pub border_collapse: bool,
    /// Across and down.
    pub border_spacing: (f32, f32),
    pub caption_below: bool,
    pub table_fixed: bool,
    pub empty_hide: bool,
    pub letter_spacing: f32,
    /// Of each shadow of the text, whether it has the colour of the text, whatever that comes to be.
    pub text_shadow: Rc<[(ShadowC, bool)]>,
    pub word_spacing: f32,
    pub border_box: bool,
    pub opacity: f32,
    pub flex_direction: FlexDir,
    pub flex_wrap: bool,
    /// The lines are stacked from the far side: wrap-reverse.
    pub flex_wrap_reverse: bool,
    pub justify_content: Justify,
    pub align_content: Justify,
    pub align_items: Align,
    pub align_self: Align,
    pub justify_items: Align,
    pub justify_self: Align,
    /// Of `align-content`, `align-items`, `align-self` and the same of `justify`: safe (1), unsafe (2) or neither (0).
    pub safety: [u8; 6],
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Size,
    pub order: i32,
    /// Set for a flex or grid item with a `z-index`: it is painted as a layer though it is not positioned.
    pub lifted: bool,
    /// Row gap, column gap.
    pub gap: (Size, Size),
    /// Columns to flow the content through: how many, and how wide each is to be at least.
    pub columns: (Option<u32>, Option<f32>),
    /// The line drawn between columns.
    pub column_rule: (f32, BorderStyle, Option<Color>),
    /// Does it reach across all the columns?
    pub column_span: bool,
    /// Breaks between columns and pages: inside, before and after.
    pub breaks: [Break; 3],
    pub grid_columns: Rc<Template<Size>>,
    pub grid_rows: Rc<Template<Size>>,
    pub grid_areas: Option<Rc<crate::gridcss::Areas>>,
    /// The columns and rows made for items beyond the template.
    pub grid_auto: [Rc<[Track<Size>]>; 2],
    /// Column start and end, row start and end.
    pub grid_place: [GridLine; 4],
    /// Do items flow down columns? Do later ones fill holes?
    pub grid_flow: (bool, bool),
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radius: [Size; 4],
    /// How far down the sides they reach, where that is said apart from how far along the top and bottom.
    pub radius_down: Option<Rc<[Size; 4]>>,
    /// What few boxes say: what is not inherited, and what is (see `rare`).
    pub rare: crate::rare::Few,
    pub rare_down: crate::rare::Few,
    /// From those: it is a layer, and what boxes placed inside it, even fixed ones, are placed against.
    pub stacks: bool,
    pub holds: bool,
    /// The height is `fit-content` (or the like): automatic, and not stretched by a flex or grid container.
    pub height_fit: bool,
    /// `appearance: none`: a form control is a plain box.
    pub bare: bool,
    /// It would stand in a line of text, were it not out of the flow.
    pub in_line: bool,
    /// What the flexible boxes of 2009 say of this one.
    pub old: OldBox,
    /// The most lines of text the box shows; the last one then ends in an ellipsis.
    pub line_clamp: Option<u32>,
    /// What of the box shows (see `Val::Clip`).
    pub clip: Option<(bool, [Size; 4])>,
    /// Width over height, or 0 for none. Less than 0: that shape, but only for a box that has none of its own.
    pub aspect_ratio: f32,
    pub object_fit: ObjectFit,
    pub fx: Rc<Effects>,
    pub text_ellipsis: bool,
    /// SVG painting: inherited.
    pub fill: Color,
    pub stroke: Color,
    /// The gradients or patterns that fill and stroke shapes instead, by id.
    pub servers: [Option<Rc<str>>; 2],
    pub stroke_width: f32,
    pub fill_evenodd: bool,
    /// The rest of what SVG draws by: what is inherited, and what is not.
    pub svg: Rc<crate::svgcss::Drawn>,
    pub svg_own: Rc<crate::svgcss::Own>,
    /// The box's background is painted only where this image is opaque.
    pub mask_image: Option<Rc<str>>,
    /// 0: not a query container; 1: for its inline size; 2: for both sizes.
    pub container_type: u8,
    pub container_name: Option<Rc<str>>,
    pub box_shadow: Rc<[ShadowC]>,
    /// Custom properties that inherit.
    pub vars: Rc<crate::cssx::Vars>,
    /// Registered custom properties that do not inherit (`@property ... inherits: false`).
    pub local_vars: Rc<crate::cssx::Vars>,
}

thread_local! {
    static NO_BACKGROUNDS: Rc<Backgrounds> = Rc::new(Backgrounds::none());
    static STILL: Rc<crate::anim::Spec> = Rc::new(crate::anim::Spec::none());
    static NO_EFFECTS: Rc<Effects> = Rc::new(Effects::none());
    static NO_TRACKS: Rc<Template<Size>> = Rc::new(Template::none());
    static AUTO_TRACKS: Rc<[Track<Size>]> = Rc::from(vec![Track { min: Bound::Auto, max: Bound::Auto }]);
    static NO_SHADOWS: Rc<[ShadowC]> = Rc::from(Vec::new());
    static PLAIN_LOOK: Rc<crate::look::Look> = Rc::default();
    static NO_TEXT_SHADOWS: Rc<[(ShadowC, bool)]> = Rc::from(Vec::new());
    static EMPTY_VARS: Rc<crate::cssx::Vars> = Rc::new(crate::cssx::Vars::default());
    static DEFAULT_FAMILY: Rc<[String]> = Rc::from(vec!["serif".to_string()]);
}

impl Style {
    pub fn initial() -> Style {
        Style {
            display: Display::Inline,
            flow_root: false,
            position: Position::Static,
            float: Float::None,
            clear: Clear::None,
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            max_width: Size::Auto,
            min_height: Size::Auto,
            max_height: Size::Auto,
            margin: [Size::Px(0.0); 4],
            padding: [Size::Px(0.0); 4],
            border_width: [3.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [None; 4],
            offset: [Size::Auto; 4],
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            bg: NO_BACKGROUNDS.with(|b| b.clone()),
            font_family: DEFAULT_FAMILY.with(|f| f.clone()),
            font_size: 16.0,
            exact_size: false,
            font_weight: 400,
            italic: false,
            line_height: LineH::Normal,
            text_align: TextAlign::Start,
            rtl: false,
            text_decoration: 0,
            decos: None,
            text_indent: Size::Px(0.0),
            text_transform: TextTransform::None,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            vertical_align: VAlignC::Baseline,
            z_index: None,
            overflow: Overflow::Visible,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            no_bars: false,
            thin_bars: false,
            visibility: Visibility::Visible,
            pointer_events: true,
            outline: (3.0, BorderStyle::None, None, 0.0),
            cursor: Cursor::Auto,
            user_select: UserSelect::Auto,
            selection: None,
            anim: STILL.with(|s| s.clone()),
            list_style_type: ListType::Disc,
            list_style_inside: false,
            content: None,
            counters: [None, None, None],
            quotes: None,
            border_collapse: false,
            border_spacing: (0.0, 0.0),
            caption_below: false,
            table_fixed: false,
            empty_hide: false,
            letter_spacing: 0.0,
            look: PLAIN_LOOK.with(|l| l.clone()),
            text_shadow: NO_TEXT_SHADOWS.with(|t| t.clone()),
            word_spacing: 0.0,
            border_box: false,
            opacity: 1.0,
            flex_direction: FlexDir::Row,
            flex_wrap: false,
            flex_wrap_reverse: false,
            justify_content: Justify::Normal,
            align_content: Justify::Normal,
            align_items: Align::Normal,
            align_self: Align::Auto,
            justify_items: Align::Normal,
            justify_self: Align::Auto,
            safety: [0; 6],
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            order: 0,
            lifted: false,
            gap: (Size::Auto, Size::Auto),
            columns: (None, None),
            column_rule: (3.0, BorderStyle::None, None),
            column_span: false,
            breaks: [Break::Auto; 3],
            grid_columns: NO_TRACKS.with(|t| t.clone()),
            grid_rows: NO_TRACKS.with(|t| t.clone()),
            grid_areas: None,
            grid_auto: AUTO_TRACKS.with(|t| [t.clone(), t.clone()]),
            grid_place: [const { GridLine::Auto }; 4],
            grid_flow: (false, false),
            radius: [Size::Px(0.0); 4],
            radius_down: None,
            rare: Default::default(),
            rare_down: Default::default(),
            stacks: false,
            holds: false,
            clip: None,
            line_clamp: None,
            old: OldBox::default(),
            height_fit: false,
            bare: true,
            in_line: false,
            aspect_ratio: 0.0,
            object_fit: ObjectFit::Fill,
            fx: NO_EFFECTS.with(|e| e.clone()),
            text_ellipsis: false,
            container_type: 0,
            container_name: None,
            fill: Color::BLACK,
            stroke: Color::TRANSPARENT,
            servers: [None, None],
            stroke_width: 1.0,
            fill_evenodd: false,
            svg: crate::svgcss::Drawn::initial(),
            svg_own: crate::svgcss::Own::initial(),
            mask_image: None,
            box_shadow: NO_SHADOWS.with(|t| t.clone()),
            vars: EMPTY_VARS.with(|v| v.clone()),
            local_vars: EMPTY_VARS.with(|v| v.clone()),
        }
    }

    /// A fresh style for a child: inherited properties copied, the rest initial.
    pub fn inherit(parent: &Style) -> Style {
        Style {
            color: parent.color,
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            exact_size: parent.exact_size,
            font_weight: parent.font_weight,
            italic: parent.italic,
            line_height: parent.line_height,
            text_align: parent.text_align,
            rtl: parent.rtl,
            decos: parent.decos.clone(),
            rare_down: parent.rare_down.clone(),
            text_indent: parent.text_indent,
            text_transform: parent.text_transform,
            white_space: parent.white_space,
            word_break: parent.word_break,
            overflow_wrap: parent.overflow_wrap,
            visibility: parent.visibility,
            pointer_events: parent.pointer_events,
            cursor: parent.cursor,
            user_select: parent.user_select,
            selection: parent.selection.clone(),
            list_style_type: parent.list_style_type,
            list_style_inside: parent.list_style_inside,
            quotes: parent.quotes.clone(),
            border_collapse: parent.border_collapse,
            border_spacing: parent.border_spacing,
            caption_below: parent.caption_below,
            empty_hide: parent.empty_hide,
            letter_spacing: parent.letter_spacing,
            look: parent.look.clone(),
            text_shadow: parent.text_shadow.clone(),
            word_spacing: parent.word_spacing,
            vars: parent.vars.clone(),
            fill: parent.fill,
            stroke: parent.stroke,
            servers: parent.servers.clone(),
            stroke_width: parent.stroke_width,
            fill_evenodd: parent.fill_evenodd,
            svg: parent.svg.clone(),
            ..Style::initial()
        }
    }

    /// Used border width (zero when the style is none/hidden).
    pub fn bw(&self, side: usize) -> f32 {
        if matches!(self.border_style[side], BorderStyle::None | BorderStyle::Hidden) { 0.0 } else { self.border_width[side] }
    }
    pub fn bc(&self, side: usize) -> Color {
        self.border_color[side].unwrap_or(self.color)
    }
    pub fn line_height_px(&self, normal: f32) -> f32 {
        match self.line_height {
            LineH::Normal => normal,
            LineH::Number(n) => n * self.font_size,
            LineH::Px(p) => p,
        }
    }
    pub fn is_positioned(&self) -> bool {
        self.position != Position::Static
    }
    /// Whether the box is painted as a layer of its own, above the text around it.
    pub fn layered(&self) -> bool {
        self.position != Position::Static || self.lifted || self.stacks || self.opacity < 0.999 || self.fx.grouped() || self.fx.moves() || !self.fx.backdrop.is_empty()
    }
    /// Whether it is what absolutely positioned boxes inside it are placed against.
    pub fn contains_abs(&self) -> bool {
        self.position != Position::Static || self.contains_fixed()
    }
    /// Whether fixed ones are, too.
    pub fn contains_fixed(&self) -> bool {
        self.holds || self.fx.moves() || !self.fx.filter.is_empty() || !self.fx.backdrop.is_empty()
    }
    /// All the lines its text has.
    pub fn lines(&self) -> u8 {
        self.decos.as_ref().map_or(0, |d| d.iter().fold(0, |all, d| all | d.lines))
    }
    /// The radii of a corner, across and down.
    pub fn corner(&self, i: usize) -> (Size, Size) {
        (self.radius[i], self.radius_down.as_ref().map_or(self.radius[i], |r| r[i]))
    }
    pub fn round(&mut self, i: usize, (x, y): (Size, Size)) {
        let mut down = self.radius_down.as_deref().copied().unwrap_or(self.radius);
        (self.radius[i], down[i]) = (x, y);
        self.radius_down = (down != self.radius).then(|| Rc::new(down));
    }
    /// Whether it cuts off what sticks out of it, in one direction at least.
    pub fn clips(&self) -> bool {
        (self.overflow_x, self.overflow_y) != (Overflow::Visible, Overflow::Visible) || self.holds && self.contains("paint")
    }
    pub fn set_overflow(&mut self, o: Overflow) {
        (self.overflow, self.overflow_x, self.overflow_y) = (o, o, o);
    }
    /// Overflow 3, 3.1: a box that scrolls in one direction does so in the other, unless it cuts off there.
    fn join_overflow(&mut self) {
        let still = |o| matches!(o, Overflow::Visible | Overflow::Clip);
        if still(self.overflow_x) && still(self.overflow_y) {
            self.overflow = Overflow::Visible;
            return;
        }
        for o in [&mut self.overflow_x, &mut self.overflow_y] {
            if *o == Overflow::Visible {
                *o = Overflow::Auto;
            }
        }
        self.overflow = if matches!(self.overflow_x, Overflow::Hidden | Overflow::Clip) { self.overflow_y } else { self.overflow_x };
    }
    pub fn is_abs(&self) -> bool {
        matches!(self.position, Position::Absolute | Position::Fixed)
    }
}

#[derive(Clone)]
pub struct Ctx {
    pub root_font: f32,
    pub vw: f32,
    pub vh: f32,
    /// The initial values of the registered custom properties that do not inherit.
    pub local_init: Rc<crate::cssx::Vars>,
    /// Initial values of registered properties that do inherit.
    pub inherited_init: crate::cssx::Vars,
    pub local_names: crate::map::HashSet<Rc<str>>,
}

/// Pixels and a share, and what is chosen from several of the kind once it is known of what they are shares.
#[derive(Clone, Debug, PartialEq)]
pub struct Share {
    pub px: f32,
    pub pct: f32,
    pub pick: Option<(crate::cssx::Choice, f32, Vec<Share>)>,
}

impl Share {
    fn of(&self, base: f32) -> f32 {
        self.px + base * self.pct / 100.0 + self.pick.as_ref().map_or(0.0, |(how, by, list)| by * how.of(&list.iter().map(|s| s.of(base)).collect::<Vec<_>>()))
    }
    fn new(c: &crate::cssx::Calc, px: &dyn Fn(&crate::cssx::Calc) -> f32) -> Share {
        Share { px: px(c), pct: c.pct, pick: c.choice().map(|(how, by, list)| (how, by, list.iter().map(|c| Share::new(c, px)).collect())) }
    }
}

/// All there are, as a size is to stay small. Pages have few, and the same ones again and again.
static SHARES: std::sync::Mutex<Vec<std::sync::Arc<Share>>> = std::sync::Mutex::new(Vec::new());

pub fn share(i: u32) -> std::sync::Arc<Share> {
    SHARES.lock().unwrap()[i as usize].clone()
}

fn to_size(l: Len, em: f32, cx: &Ctx) -> Size {
    match l {
        Len::Px(v) => Size::Px(v),
        Len::Em(v) => Size::Px(v * em),
        Len::Rem(v) => Size::Px(v * cx.root_font),
        Len::Pct(v) => Size::Pct(v),
        Len::Vw(v) => Size::Px(v * cx.vw / 100.0),
        Len::Vh(v) => Size::Px(v * cx.vh / 100.0),
        Len::Calc(i) => {
            let c = crate::cssx::calc_get(i);
            let sum = |c: &crate::cssx::Calc| c.px + c.em * em + c.rem * cx.root_font + c.vw * cx.vw / 100.0 + c.vh * cx.vh / 100.0;
            if c.choice().is_some() {
                if !c.hangs_on_layout() {
                    return Size::Px(c.come_to(&sum));
                }
                let new = Share::new(&c, &sum);
                let mut all = SHARES.lock().unwrap();
                let at = all.iter().rposition(|s| **s == new).unwrap_or_else(|| {
                    all.push(new.into());
                    all.len() - 1
                });
                return Size::Pick(at as u32);
            }
            let px = sum(&c);
            if c.pct == 0.0 { Size::Px(px) } else { Size::Calc(px, c.pct) }
        }
        Len::Auto => Size::Auto,
        Len::Min => Size::Min,
        Len::Max => Size::Max,
        Len::Fit => Size::Fit,
        Len::Content => Size::Content,
    }
}
fn to_px(l: Len, em: f32, cx: &Ctx) -> f32 {
    match to_size(l, em, cx) {
        Size::Px(v) => v,
        _ => 0.0,
    }
}

pub fn copy_prop(st: &mut Style, from: &Style, prop: Prop) {
    use Prop::*;
    match prop {
        Display => (st.display, st.flow_root) = (from.display, from.flow_root),
        Position => st.position = from.position,
        Float => st.float = from.float,
        Clear => st.clear = from.clear,
        Width => st.width = from.width,
        Height => st.height = from.height,
        MinWidth => st.min_width = from.min_width,
        MaxWidth => st.max_width = from.max_width,
        MinHeight => st.min_height = from.min_height,
        MaxHeight => st.max_height = from.max_height,
        MarginTop => st.margin[0] = from.margin[0],
        MarginRight => st.margin[1] = from.margin[1],
        MarginBottom => st.margin[2] = from.margin[2],
        MarginLeft => st.margin[3] = from.margin[3],
        PaddingTop => st.padding[0] = from.padding[0],
        PaddingRight => st.padding[1] = from.padding[1],
        PaddingBottom => st.padding[2] = from.padding[2],
        PaddingLeft => st.padding[3] = from.padding[3],
        BorderTopWidth => st.border_width[0] = from.border_width[0],
        BorderRightWidth => st.border_width[1] = from.border_width[1],
        BorderBottomWidth => st.border_width[2] = from.border_width[2],
        BorderLeftWidth => st.border_width[3] = from.border_width[3],
        BorderTopStyle => st.border_style[0] = from.border_style[0],
        BorderRightStyle => st.border_style[1] = from.border_style[1],
        BorderBottomStyle => st.border_style[2] = from.border_style[2],
        BorderLeftStyle => st.border_style[3] = from.border_style[3],
        BorderTopColor => st.border_color[0] = Some(from.bc(0)),
        BorderRightColor => st.border_color[1] = Some(from.bc(1)),
        BorderBottomColor => st.border_color[2] = Some(from.bc(2)),
        BorderLeftColor => st.border_color[3] = Some(from.bc(3)),
        Top => st.offset[0] = from.offset[0],
        Right => st.offset[1] = from.offset[1],
        Bottom => st.offset[2] = from.offset[2],
        Left => st.offset[3] = from.offset[3],
        Color => st.color = from.color,
        BackgroundColor => st.background_color = from.background_color,
        BackgroundImage => Rc::make_mut(&mut st.bg).images = from.bg.images.clone(),
        BackgroundSize => Rc::make_mut(&mut st.bg).sizes = from.bg.sizes.clone(),
        BackgroundClip => Rc::make_mut(&mut st.bg).clips = from.bg.clips.clone(),
        BackgroundOrigin => Rc::make_mut(&mut st.bg).origins = from.bg.origins.clone(),
        Transform => Rc::make_mut(&mut st.fx).transform = from.fx.transform.clone(),
        TransformOrigin => Rc::make_mut(&mut st.fx).origin = from.fx.origin,
        Rotate => Rc::make_mut(&mut st.fx).rotate = from.fx.rotate,
        Scale => Rc::make_mut(&mut st.fx).scale = from.fx.scale,
        Filter => {
            Rc::make_mut(&mut st.fx).filter = from.fx.filter.clone();
            crate::svgcss::copy(st, from, prop);
        }
        BackdropFilter => Rc::make_mut(&mut st.fx).backdrop = from.fx.backdrop.clone(),
        MixBlendMode => Rc::make_mut(&mut st.fx).blend = from.fx.blend,
        BoxShadow => st.box_shadow = from.box_shadow.clone(),
        TextShadow => st.text_shadow = from.text_shadow.clone(),
        FontFeatureSettings if st.look.settings != from.look.settings => Rc::make_mut(&mut st.look).settings = from.look.settings.clone(),
        FontFeatureSettings => {}
        FontVariantAlternates => Look::set(&mut st.look, &mut st.italic, &Part::Names(from.look.sets[6], from.look.names.clone())),
        FontStretch => Look::set(&mut st.look, &mut st.italic, &Part::Wider(from.look.wider)),
        FontVariationSettings => Look::set(&mut st.look, &mut st.italic, &Part::Places(from.look.places.clone())),
        FontSizeAdjust => Look::set(&mut st.look, &mut st.italic, &Part::Adjust(from.look.adjust)),
        FontPalette => Look::set(&mut st.look, &mut st.italic, &Part::Palette(from.look.palette.clone())),
        FontVariantLigatures | FontVariantCaps | FontVariantNumeric | FontVariantEastAsian | FontVariantPosition | FontVariantEmoji | FontKerning | FontSynthesisWeight | FontSynthesisStyle | FontSynthesisSmallCaps
        | FontOpticalSizing => {
            let i = prop as usize - FontVariantLigatures as usize;
            if st.look.sets[i] != from.look.sets[i] {
                Rc::make_mut(&mut st.look).sets[i] = from.look.sets[i];
            }
        }
        Clip => {
            st.clip = from.clip;
            crate::svgcss::copy(st, from, prop);
        }
        LineClamp => st.line_clamp = from.line_clamp,
        BoxOrient => st.old.down = from.old.down,
        BoxDirection => st.old.back = from.old.back,
        BoxPack => st.old.pack = from.old.pack,
        BoxAlign => st.old.align = from.old.align,
        BoxFlex => st.old.flex = from.old.flex,
        BoxGroup => st.old.group = from.old.group,
        HeightFit => st.height_fit = from.height_fit,
        Appearance => st.bare = from.bare,
        ContainerType => st.container_type = from.container_type,
        Fill => {
            st.fill = from.fill;
            st.servers[0] = from.servers[0].clone();
        }
        Stroke => {
            st.stroke = from.stroke;
            st.servers[1] = from.servers[1].clone();
        }
        StrokeWidth => st.stroke_width = from.stroke_width,
        FillRule => st.fill_evenodd = from.fill_evenodd,
        MaskImage => {
            st.mask_image = from.mask_image.clone();
            if st.fx.mask != from.fx.mask {
                Rc::make_mut(&mut st.fx).mask = from.fx.mask.clone();
            }
        }
        ContainerName => st.container_name = from.container_name.clone(),
        BackgroundRepeat => Rc::make_mut(&mut st.bg).repeats = from.bg.repeats.clone(),
        BackgroundPosition => Rc::make_mut(&mut st.bg).positions = from.bg.positions.clone(),
        BackgroundPositionX | BackgroundPositionY => positions(st, &from.bg.positions, prop == BackgroundPositionX),
        BackgroundAttachment => Rc::make_mut(&mut st.bg).attach = from.bg.attach.clone(),
        FontFamily => st.font_family = from.font_family.clone(),
        FontSize => (st.font_size, st.exact_size) = (from.font_size, from.exact_size),
        FontWeight => st.font_weight = from.font_weight,
        FontStyle => Look::set(&mut st.look, &mut st.italic, &Part::Lean(from.italic, from.look.lean)),
        LineHeight => st.line_height = from.line_height,
        TextAlign => st.text_align = from.text_align,
        Direction => st.rtl = from.rtl,
        TextDecoration => st.text_decoration = from.text_decoration,
        TextIndent => st.text_indent = from.text_indent,
        TextTransform => st.text_transform = from.text_transform,
        WhiteSpace => st.white_space = from.white_space,
        WhiteSpaceCollapse => st.white_space = crate::css::WhiteSpace::of(from.white_space.parts().0, st.white_space.wraps()),
        TextWrapMode => st.white_space = crate::css::WhiteSpace::of(st.white_space.parts().0, from.white_space.wraps()),
        WordBreak => st.word_break = from.word_break,
        OverflowWrap => st.overflow_wrap = from.overflow_wrap,
        VerticalAlign => st.vertical_align = from.vertical_align,
        ZIndex => st.z_index = from.z_index,
        ColumnCount => st.columns.0 = from.columns.0,
        ColumnWidth => st.columns.1 = from.columns.1,
        ColumnRuleWidth => st.column_rule.0 = from.column_rule.0,
        ColumnRuleStyle => st.column_rule.1 = from.column_rule.1,
        ColumnRuleColor => st.column_rule.2 = from.column_rule.2,
        ColumnSpan => st.column_span = from.column_span,
        BreakInside => st.breaks[0] = from.breaks[0],
        BreakBefore => st.breaks[1] = from.breaks[1],
        BreakAfter => st.breaks[2] = from.breaks[2],
        OverflowX => st.overflow_x = from.overflow_x,
        OverflowY => st.overflow_y = from.overflow_y,
        ScrollbarWidth => (st.no_bars, st.thin_bars) = (from.no_bars, from.thin_bars),
        Visibility => st.visibility = from.visibility,
        PointerEvents => {
            st.pointer_events = from.pointer_events;
            if (st.svg.touch, st.svg.touch_hidden) != (from.svg.touch, from.svg.touch_hidden) {
                (Rc::make_mut(&mut st.svg).touch, Rc::make_mut(&mut st.svg).touch_hidden) = (from.svg.touch, from.svg.touch_hidden);
            }
        }
        OutlineWidth => st.outline.0 = from.outline.0,
        OutlineStyle => st.outline.1 = from.outline.1,
        OutlineColor => st.outline.2 = from.outline.2,
        OutlineOffset => st.outline.3 = from.outline.3,
        Cursor => st.cursor = from.cursor,
        UserSelect => st.user_select = from.user_select,
        ListStyleType => st.list_style_type = from.list_style_type,
        ListStyleInside => st.list_style_inside = from.list_style_inside,
        Content => st.content = from.content.clone(),
        CounterReset => st.counters[0] = from.counters[0].clone(),
        CounterIncrement => st.counters[1] = from.counters[1].clone(),
        CounterSet => st.counters[2] = from.counters[2].clone(),
        Quotes => st.quotes = from.quotes.clone(),
        BorderCollapse => st.border_collapse = from.border_collapse,
        BorderSpacing => st.border_spacing.0 = from.border_spacing.0,
        BorderSpacingDown => st.border_spacing.1 = from.border_spacing.1,
        CaptionSide => st.caption_below = from.caption_below,
        TableLayout => st.table_fixed = from.table_fixed,
        EmptyCells => st.empty_hide = from.empty_hide,
        LetterSpacing => st.letter_spacing = from.letter_spacing,
        WordSpacing => st.word_spacing = from.word_spacing,
        BoxSizing => st.border_box = from.border_box,
        Opacity => st.opacity = from.opacity,
        FlexDirection => st.flex_direction = from.flex_direction,
        FlexWrap => (st.flex_wrap, st.flex_wrap_reverse) = (from.flex_wrap, from.flex_wrap_reverse),
        JustifyContent => (st.justify_content, st.safety[3]) = (from.justify_content, from.safety[3]),
        AlignContent => (st.align_content, st.safety[0]) = (from.align_content, from.safety[0]),
        AlignItems => (st.align_items, st.safety[1]) = (from.align_items, from.safety[1]),
        AlignSelf => (st.align_self, st.safety[2]) = (from.align_self, from.safety[2]),
        JustifyItems => (st.justify_items, st.safety[4]) = (from.justify_items, from.safety[4]),
        JustifySelf => (st.justify_self, st.safety[5]) = (from.justify_self, from.safety[5]),
        FlexGrow => st.flex_grow = from.flex_grow,
        FlexShrink => st.flex_shrink = from.flex_shrink,
        FlexBasis => st.flex_basis = from.flex_basis,
        Order => st.order = from.order,
        RowGap => st.gap.0 = from.gap.0,
        ColumnGap => st.gap.1 = from.gap.1,
        GridTemplateColumns => st.grid_columns = from.grid_columns.clone(),
        GridTemplateRows => st.grid_rows = from.grid_rows.clone(),
        GridColumnStart => st.grid_place[0] = from.grid_place[0].clone(),
        GridColumnEnd => st.grid_place[1] = from.grid_place[1].clone(),
        GridRowStart => st.grid_place[2] = from.grid_place[2].clone(),
        GridRowEnd => st.grid_place[3] = from.grid_place[3].clone(),
        GridAutoFlow => st.grid_flow = from.grid_flow,
        GridTemplateAreas => st.grid_areas = from.grid_areas.clone(),
        GridAutoColumns => st.grid_auto[0] = from.grid_auto[0].clone(),
        GridAutoRows => st.grid_auto[1] = from.grid_auto[1].clone(),
        BorderTopLeftRadius | BorderTopRightRadius | BorderBottomRightRadius | BorderBottomLeftRadius => {
            let i = prop as usize - BorderTopLeftRadius as usize;
            st.round(i, from.corner(i));
        }
        AspectRatio => st.aspect_ratio = from.aspect_ratio,
        ObjectFit => st.object_fit = from.object_fit,
        Translate => Rc::make_mut(&mut st.fx).translate = from.fx.translate,
        TextOverflow => st.text_ellipsis = from.text_ellipsis,
        TransitionProperty | TransitionDuration | TransitionTiming | TransitionDelay | AnimationName | AnimationDuration | AnimationTiming
        | AnimationDelay | AnimationCount | AnimationDirection | AnimationFill | AnimationPlay => Rc::make_mut(&mut st.anim).copy(&from.anim, prop),
        FillOpacity | StrokeOpacity | StrokeLinecap | StrokeLinejoin | StrokeMiterlimit | StrokeDasharray | StrokeDashoffset | TextAnchor | DominantBaseline | ClipRule | MarkerStart | MarkerMid
        | MarkerEnd | PaintOrder | ColorInterpolationFilters | StopColor | StopOpacity | FloodColor | FloodOpacity | LightingColor | VectorEffect | MaskType | AlignmentBaseline | BaselineShift
        | TransformBox | Cx | Cy | R | Rx | Ry | X | Y | D => crate::svgcss::copy(st, from, prop),
        Custom | Deferred => {}
        _ => crate::rare::copy(st, from, prop),
    }
}

/// Set one part of the places of the background pictures, leaving the other as it was.
fn positions(st: &mut Style, to: &[(Size, Size)], across: bool) {
    let old = &st.bg.positions;
    let list = (0..old.len().max(to.len())).map(|i| {
        let (old, new) = (old[i % old.len()], to[i % to.len()]);
        if across { (new.0, old.1) } else { (old.0, new.1) }
    }).collect();
    if *old != list {
        Rc::make_mut(&mut st.bg).positions = list;
    }
}

thread_local! {
    static INITIAL: Style = Style::initial();
}

fn apply(st: &mut Style, parent: &Style, prop: Prop, val: &Val, cx: &Ctx) {
    use Prop as P;
    // By itself, `revert` is `unset`: the cascade then applies the browser's own declarations again.
    let val = match val {
        Val::Revert if crate::css::inherits(prop) => &Val::Inherit,
        Val::Revert => &Val::Initial,
        other => other,
    };
    match val {
        Val::Inherit => return copy_prop(st, parent, prop),
        Val::Initial => {
            if prop == P::Color || prop == P::FontFamily || prop == P::FontSize {
                return INITIAL.with(|i| copy_prop(st, i, prop));
            }
            // currentcolor borders must stay "unset" rather than copy black.
            if matches!(prop, P::BorderTopColor | P::BorderRightColor | P::BorderBottomColor | P::BorderLeftColor) {
                st.border_color[prop as usize - P::BorderTopColor as usize] = None;
                return;
            }
            return INITIAL.with(|i| copy_prop(st, i, prop));
        }
        _ => {}
    }
    let em = st.font_size;
    let size = |l: &Len| to_size(*l, em, cx);
    // A sum that comes to less than nothing is nothing (Values 4, 10.12).
    let least0 = |l: &Len| match size(l) {
        Size::Px(v) if v < 0.0 => Size::Px(0.0),
        other => other,
    };
    match (prop, val) {
        (P::Display, Val::Display(d)) => {
            st.flow_root = *d == Display::FlowRoot;
            st.display = if st.flow_root { Display::Block } else { *d };
        }
        (P::Position, Val::Position(p)) => st.position = *p,
        (P::Float, Val::Float(f)) => st.float = *f,
        (P::Clear, Val::Clear(c)) => st.clear = *c,
        (P::Width, Val::Len(l)) => st.width = size(l),
        (P::Height, Val::Len(l)) => st.height = size(l),
        (P::MinWidth, Val::Len(l)) => st.min_width = size(l),
        (P::MaxWidth, Val::Len(l)) => st.max_width = size(l),
        (P::MinHeight, Val::Len(l)) => st.min_height = size(l),
        (P::MaxHeight, Val::Len(l)) => st.max_height = size(l),
        (P::MarginTop | P::MarginRight | P::MarginBottom | P::MarginLeft, Val::Len(l)) => {
            st.margin[prop as usize - P::MarginTop as usize] = size(l)
        }
        (P::PaddingTop | P::PaddingRight | P::PaddingBottom | P::PaddingLeft, Val::Len(l)) => {
            st.padding[prop as usize - P::PaddingTop as usize] = size(l)
        }
        (P::BorderTopWidth | P::BorderRightWidth | P::BorderBottomWidth | P::BorderLeftWidth, Val::Len(l)) => {
            st.border_width[prop as usize - P::BorderTopWidth as usize] = to_px(*l, em, cx)
        }
        (P::BorderTopStyle | P::BorderRightStyle | P::BorderBottomStyle | P::BorderLeftStyle, Val::BorderStyle(s)) => {
            st.border_style[prop as usize - P::BorderTopStyle as usize] = *s
        }
        (P::BorderTopColor | P::BorderRightColor | P::BorderBottomColor | P::BorderLeftColor, Val::Color(c)) => {
            st.border_color[prop as usize - P::BorderTopColor as usize] = *c
        }
        (P::Top | P::Right | P::Bottom | P::Left, Val::Len(l)) => st.offset[prop as usize - P::Top as usize] = size(l),
        (P::Color, Val::Color(c)) => st.color = c.unwrap_or(parent.color),
        (P::BackgroundColor, Val::Color(c)) => st.background_color = c.unwrap_or(st.color),
        (P::BackgroundImage, Val::Images(list)) => {
            let none = list.iter().all(|i| matches!(i, crate::effects::BgImage::None));
            if !(none && st.bg.images.is_empty()) {
                Rc::make_mut(&mut st.bg).images = if none { Vec::new() } else { list.to_vec() };
            }
        }
        // The rest is often reset to its initial value by the shorthand: only a change needs a copy.
        (P::BackgroundRepeat, Val::Repeats(r)) => {
            if st.bg.repeats[..] != r[..] {
                Rc::make_mut(&mut st.bg).repeats = r.to_vec();
            }
        }
        (P::BackgroundPosition, Val::Positions(list)) => {
            let list: Vec<(Size, Size)> = list.iter().map(|(x, y)| (size(x), size(y))).collect();
            if st.bg.positions != list {
                Rc::make_mut(&mut st.bg).positions = list;
            }
        }
        (P::BackgroundPositionX | P::BackgroundPositionY, Val::Positions(list)) => {
            let list: Vec<(Size, Size)> = list.iter().map(|(x, y)| (size(x), size(y))).collect();
            positions(st, &list, prop == P::BackgroundPositionX);
        }
        (P::BackgroundSize, Val::BgSizes(list)) => {
            let list: Vec<BgSize<Size>> = list
                .iter()
                .map(|s| match s {
                    BgSize::Cover => BgSize::Cover,
                    BgSize::Contain => BgSize::Contain,
                    BgSize::Len(w, h) => BgSize::Len(size(w), size(h)),
                })
                .collect();
            if st.bg.sizes != list {
                Rc::make_mut(&mut st.bg).sizes = list;
            }
        }
        (P::BackgroundClip, Val::Boxes(b)) => {
            if st.bg.clips[..] != b[..] {
                Rc::make_mut(&mut st.bg).clips = b.to_vec();
            }
        }
        (P::BackgroundOrigin, Val::Boxes(b)) => {
            if st.bg.origins[..] != b[..] {
                Rc::make_mut(&mut st.bg).origins = b.to_vec();
            }
        }
        (P::BackgroundAttachment, Val::Boxes(b)) => {
            if st.bg.attach[..] != b[..] {
                Rc::make_mut(&mut st.bg).attach = b.to_vec();
            }
        }
        (_, Val::Rare(v)) => crate::rare::apply(st, prop, v, &size),
        (P::Transform, Val::Transform(list)) => {
            if !(list.is_empty() && st.fx.transform.is_empty()) {
                Rc::make_mut(&mut st.fx).transform = list
                    .iter()
                    .map(|s| match s {
                        Step::Move(x, y) => Step::Move(size(x), size(y)),
                        Step::Matrix(m) => Step::Matrix(*m),
                        Step::Rotate(a) => Step::Rotate(*a),
                        Step::Scale(x, y) => Step::Scale(*x, *y),
                        Step::Skew(x, y) => Step::Skew(*x, *y),
                    })
                    .collect();
            }
        }
        (P::TransformOrigin, Val::Pos(x, y)) => Rc::make_mut(&mut st.fx).origin = (size(x), size(y)),
        (P::Rotate, Val::Num(n)) => Rc::make_mut(&mut st.fx).rotate = *n,
        (P::Scale, Val::Pos(Len::Px(x), Len::Px(y))) => Rc::make_mut(&mut st.fx).scale = (*x, *y),
        (P::Filter | P::BackdropFilter, Val::Filters(list)) => {
            let color = st.color;
            let list: Vec<Filter<f32>> = list
                .iter()
                .map(|f| match f {
                    Filter::Blur(l) => Filter::Blur(to_px(*l, em, cx)),
                    Filter::Colors(n, k, m) => Filter::Colors(n, *k, *m),
                    Filter::Opacity(o) => Filter::Opacity(*o),
                    Filter::Shadow(x, y, b, c) => Filter::Shadow(to_px(*x, em, cx), to_px(*y, em, cx), to_px(*b, em, cx), Some(c.unwrap_or(color))),
                })
                .collect();
            let fx = Rc::make_mut(&mut st.fx);
            if prop == P::Filter { fx.filter = list } else { fx.backdrop = list }
            if prop == P::Filter && st.svg_own.filter.is_some() {
                Rc::make_mut(&mut st.svg_own).filter = None;
            }
        }
        (P::MixBlendMode, Val::Blend(b)) => Rc::make_mut(&mut st.fx).blend = *b,
        (P::MaskImage, Val::Gradient(g)) => {
            st.mask_image = None;
            Rc::make_mut(&mut st.fx).mask = Some(g.clone());
        }
        (P::Fill, Val::Color(c)) => {
            st.fill = c.unwrap_or(st.color);
            st.servers[0] = None;
        }
        (P::Stroke, Val::Color(c)) => {
            st.stroke = c.unwrap_or(st.color);
            st.servers[1] = None;
        }
        // Without a colour to fall back on, a paint that is not there paints nothing.
        (P::Fill, Val::Url(u)) => (st.servers[0], st.fill) = (u.clone(), Color::TRANSPARENT),
        (P::Stroke, Val::Url(u)) => (st.servers[1], st.stroke) = (u.clone(), Color::TRANSPARENT),
        (P::StrokeWidth, Val::Num(n)) => st.stroke_width = *n,
        (P::StrokeWidth, Val::Len(l)) => st.stroke_width = to_px(*l, em, cx),
        (P::FillRule, Val::Bool(b)) => st.fill_evenodd = *b,
        (P::MaskImage, Val::Url(u)) => {
            st.mask_image = u.clone();
            if st.fx.mask.is_some() {
                Rc::make_mut(&mut st.fx).mask = None;
            }
        }
        (P::ContainerType, Val::Num(n)) => st.container_type = *n as u8,
        (P::ContainerName, Val::Families(n)) => st.container_name = if n.is_empty() { None } else { Some(n.join(" ").as_str().into()) },
        (p, Val::Words(w)) => {
            let i = p as usize - P::FontVariantLigatures as usize;
            if st.look.sets[i] != *w {
                Rc::make_mut(&mut st.look).sets[i] = *w;
            }
        }
        (_, Val::Look(part)) => Look::set(&mut st.look, &mut st.italic, part),
        (_, Val::Features(f)) => {
            if st.look.settings != *f {
                Rc::make_mut(&mut st.look).settings = f.clone();
            }
        }
        (P::TextShadow, Val::Shadows(list)) => {
            st.text_shadow = list
                .iter()
                .map(|s| (ShadowC { x: to_px(s.x, em, cx), y: to_px(s.y, em, cx), blur: to_px(s.blur, em, cx).max(0.0), spread: 0.0, color: s.color.unwrap_or(Color::BLACK), inset: false }, s.color.is_none()))
                .collect();
        }
        (P::Clip, Val::Clip(c)) => {
            st.clip = c.as_ref().map(|c| (c.0, [size(&c.1[0]), size(&c.1[1]), size(&c.1[2]), size(&c.1[3])]));
            if st.svg_own.clip_path.is_some() {
                Rc::make_mut(&mut st.svg_own).clip_path = None;
            }
        }
        (P::BoxShadow, Val::Shadows(list)) => {
            let color = st.color;
            st.box_shadow = list
                .iter()
                .map(|s| ShadowC { x: to_px(s.x, em, cx), y: to_px(s.y, em, cx), blur: to_px(s.blur, em, cx).max(0.0), spread: to_px(s.spread, em, cx), color: s.color.unwrap_or(color), inset: s.inset })
                .collect();
        }
        (P::FontFamily, Val::Families(f)) => st.font_family = f.clone(),
        (P::FontSize, Val::FontSize(f)) => {
            st.exact_size = match f {
                FontSize::Word(_) => false,
                FontSize::Larger | FontSize::Smaller | FontSize::Len(Len::Pct(_) | Len::Em(_)) => parent.exact_size,
                FontSize::Len(_) => true,
            };
            st.font_size = match f {
                FontSize::Word(n) => FONT_WORDS[*n as usize % 8].0,
                FontSize::Larger => parent.font_size * 1.2,
                FontSize::Smaller => parent.font_size / 1.2,
                FontSize::Len(Len::Pct(p)) => parent.font_size * p / 100.0,
                FontSize::Len(l) => to_px(*l, parent.font_size, cx),
            }
        }
        (P::FontWeight, Val::FontWeight(w)) => {
            let p = parent.font_weight;
            st.font_weight = match w {
                FontWeight::Abs(v) => *v,
                FontWeight::Bolder => if p < 400 { 400 } else if p < 600 { 700 } else { 900 },
                FontWeight::Lighter => if p < 600 { 100 } else if p < 800 { 400 } else { 700 },
            }
        }
        (P::LineHeight, Val::LineHeight(l)) => {
            st.line_height = match l {
                LineHeight::Normal => LineH::Normal,
                LineHeight::Number(n) => LineH::Number(*n),
                LineHeight::Len(Len::Pct(p)) => LineH::Px(em * p / 100.0),
                LineHeight::Len(l) => LineH::Px(to_px(*l, em, cx)),
            }
        }
        (P::TextAlign, Val::TextAlign(t)) => st.text_align = *t,
        (P::Direction, Val::Bool(rtl)) => st.rtl = *rtl,
        (P::TextDecoration, Val::Bits(b)) => st.text_decoration = *b,
        (P::TextIndent, Val::Len(l)) => st.text_indent = size(l),
        (P::TextTransform, Val::TextTransform(t)) => st.text_transform = *t,
        (P::WhiteSpace, Val::WhiteSpace(w)) => st.white_space = *w,
        (P::WhiteSpaceCollapse, Val::Bits(b)) => st.white_space = WhiteSpace::of(usize::from(*b), st.white_space.wraps()),
        (P::TextWrapMode, Val::Bool(wraps)) => st.white_space = WhiteSpace::of(st.white_space.parts().0, *wraps),
        (P::WordBreak, Val::WordBreak(w)) => st.word_break = *w,
        (P::OverflowWrap, Val::OverflowWrap(w)) => st.overflow_wrap = *w,
        (P::VerticalAlign, Val::VAlign(v)) => {
            st.vertical_align = match v {
                VAlign::Baseline => VAlignC::Baseline,
                VAlign::Sub => VAlignC::Sub,
                VAlign::Super => VAlignC::Super,
                VAlign::Top => VAlignC::Top,
                VAlign::TextTop => VAlignC::TextTop,
                VAlign::Middle => VAlignC::Middle,
                VAlign::Bottom => VAlignC::Bottom,
                VAlign::TextBottom => VAlignC::TextBottom,
                VAlign::Len(Len::Pct(p)) => VAlignC::Pct(*p),
                VAlign::Len(l) => VAlignC::Px(to_px(*l, em, cx)),
            }
        }
        (P::ZIndex, Val::Int(i)) => st.z_index = *i,
        (P::ColumnCount, Val::Int(i)) => st.columns.0 = i.map(|n| n.max(1) as u32),
        (P::ColumnWidth, Val::Len(l)) => st.columns.1 = if matches!(l, Len::Auto) { None } else { Some(to_px(*l, em, cx)) },
        (P::ColumnRuleWidth, Val::Len(l)) => st.column_rule.0 = to_px(*l, em, cx),
        (P::ColumnRuleStyle, Val::BorderStyle(b)) => st.column_rule.1 = *b,
        (P::ColumnRuleColor, Val::Color(c)) => st.column_rule.2 = *c,
        (P::ColumnSpan, Val::Bool(b)) => st.column_span = *b,
        (P::BreakInside, Val::Break(b)) => st.breaks[0] = *b,
        (P::BreakBefore, Val::Break(b)) => st.breaks[1] = *b,
        (P::BreakAfter, Val::Break(b)) => st.breaks[2] = *b,
        (P::HeightFit, Val::Bool(b)) => st.height_fit = *b,
        (P::Appearance, Val::Bool(b)) => st.bare = *b,
        (P::BoxOrient, Val::Bool(b)) => st.old.down = *b,
        (P::BoxDirection, Val::Bool(b)) => st.old.back = *b,
        (P::BoxPack, Val::Justify(j, _)) => st.old.pack = *j,
        (P::BoxAlign, Val::Align(a, _)) => st.old.align = *a,
        (P::BoxFlex, Val::Num(n)) => st.old.flex = *n,
        (P::BoxGroup, Val::Int(Some(n))) => st.old.group = *n,
        (P::LineClamp, Val::Int(i)) => st.line_clamp = i.map(|n| n.max(0) as u32),
        (P::OverflowX, Val::Overflow(o)) => st.overflow_x = *o,
        (P::OverflowY, Val::Overflow(o)) => st.overflow_y = *o,
        (P::ScrollbarWidth, Val::Bits(b)) => (st.no_bars, st.thin_bars) = (*b == 1, *b == 2),
        (P::OutlineWidth, Val::Len(l)) => st.outline.0 = to_px(*l, em, cx),
        (P::OutlineStyle, Val::BorderStyle(b)) => st.outline.1 = *b,
        (P::OutlineColor, Val::Color(c)) => st.outline.2 = *c,
        (P::OutlineOffset, Val::Len(l)) => st.outline.3 = to_px(*l, em, cx),
        (_, Val::Anim(s)) => Rc::make_mut(&mut st.anim).copy(s, prop),
        (P::PointerEvents, Val::Bool(b)) => {
            st.pointer_events = *b;
            if st.svg.touch != crate::svgcss::Touch::Painted || st.svg.touch_hidden {
                (Rc::make_mut(&mut st.svg).touch, Rc::make_mut(&mut st.svg).touch_hidden) = (crate::svgcss::Touch::Painted, false);
            }
        }
        (P::Visibility, Val::Visibility(v)) => st.visibility = *v,
        (P::Cursor, Val::Cursor(v)) => st.cursor = *v,
        (P::UserSelect, Val::UserSelect(v)) => st.user_select = *v,
        (P::ListStyleType, Val::ListType(l)) => st.list_style_type = *l,
        (P::ListStyleInside, Val::Bool(b)) => st.list_style_inside = *b,
        (P::Content, Val::Content(c)) => st.content = c.clone(),
        (P::CounterReset, Val::Counters(c)) => st.counters[0] = c.clone(),
        (P::CounterIncrement, Val::Counters(c)) => st.counters[1] = c.clone(),
        (P::CounterSet, Val::Counters(c)) => st.counters[2] = c.clone(),
        (P::Quotes, Val::Quotes(q)) => st.quotes = q.clone(),
        (P::BorderCollapse, Val::Bool(b)) => st.border_collapse = *b,
        (P::BorderSpacing, Val::Len(l)) => st.border_spacing.0 = to_px(*l, em, cx),
        (P::BorderSpacingDown, Val::Len(l)) => st.border_spacing.1 = to_px(*l, em, cx),
        (P::CaptionSide, Val::Bool(b)) => st.caption_below = *b,
        (P::TableLayout, Val::Bool(b)) => st.table_fixed = *b,
        (P::EmptyCells, Val::Bool(b)) => st.empty_hide = *b,
        (P::LetterSpacing, Val::Len(l)) => st.letter_spacing = to_px(*l, em, cx),
        (P::WordSpacing, Val::Len(l)) => st.word_spacing = to_px(*l, em, cx),
        (P::BoxSizing, Val::Bool(b)) => st.border_box = *b,
        (P::Opacity, Val::Num(n)) => st.opacity = *n,
        (P::FlexDirection, Val::FlexDir(d)) => st.flex_direction = *d,
        (P::FlexWrap, Val::Bits(b)) => (st.flex_wrap, st.flex_wrap_reverse) = (*b & 1 != 0, *b & 2 != 0),
        (P::JustifyContent, Val::Justify(j, s)) => (st.justify_content, st.safety[3]) = (*j, *s),
        (P::AlignContent, Val::Justify(j, s)) => (st.align_content, st.safety[0]) = (*j, *s),
        (P::AlignItems, Val::Align(a, s)) => (st.align_items, st.safety[1]) = (*a, *s),
        (P::AlignSelf, Val::Align(a, s)) => (st.align_self, st.safety[2]) = (*a, *s),
        (P::JustifyItems, Val::Align(a, s)) => (st.justify_items, st.safety[4]) = (*a, *s),
        (P::JustifySelf, Val::Align(a, s)) => (st.justify_self, st.safety[5]) = (*a, *s),
        (P::FlexGrow, Val::Num(n)) => st.flex_grow = *n,
        (P::FlexShrink, Val::Num(n)) => st.flex_shrink = *n,
        (P::FlexBasis, Val::Len(l)) => st.flex_basis = least0(l),
        (P::Order, Val::Int(i)) => st.order = i.unwrap_or(0),
        (P::RowGap, Val::Len(l)) => st.gap.0 = size(l),
        (P::ColumnGap, Val::Len(l)) => st.gap.1 = size(l),
        (P::GridTemplateColumns, Val::GridTemplate(t)) => st.grid_columns = Rc::new(t.map(&least0)),
        (P::GridTemplateRows, Val::GridTemplate(t)) => st.grid_rows = Rc::new(t.map(&least0)),
        (P::GridColumnStart, Val::GridLine(l)) => st.grid_place[0] = l.clone(),
        (P::GridColumnEnd, Val::GridLine(l)) => st.grid_place[1] = l.clone(),
        (P::GridRowStart, Val::GridLine(l)) => st.grid_place[2] = l.clone(),
        (P::GridRowEnd, Val::GridLine(l)) => st.grid_place[3] = l.clone(),
        (P::GridAutoFlow, Val::GridFlow(column, dense)) => st.grid_flow = (*column, *dense),
        (P::GridTemplateAreas, Val::GridAreas(a)) => st.grid_areas = a.clone(),
        (P::GridAutoColumns, Val::GridTracks(t)) => st.grid_auto[0] = t.iter().map(|t| t.map(&least0)).collect(),
        (P::GridAutoRows, Val::GridTracks(t)) => st.grid_auto[1] = t.iter().map(|t| t.map(&least0)).collect(),
        (P::BorderTopLeftRadius | P::BorderTopRightRadius | P::BorderBottomRightRadius | P::BorderBottomLeftRadius, Val::Pos(x, y)) => st.round(prop as usize - P::BorderTopLeftRadius as usize, (size(x), size(y))),
        (P::AspectRatio, Val::Num(n)) => st.aspect_ratio = *n,
        (P::ObjectFit, Val::ObjectFit(o)) => st.object_fit = *o,
        (P::Translate, Val::Pos(x, y)) => Rc::make_mut(&mut st.fx).translate = (size(x), size(y)),
        (P::TextOverflow, Val::Bool(b)) => st.text_ellipsis = *b,
        _ => {
            crate::svgcss::apply(st, prop, val, &size);
        }
    }
}

// ───────────────────────────── selector matching ─────────────────────────────

fn element_siblings(dom: &Dom, node: NodeId) -> (Vec<NodeId>, usize) {
    let Some(parent) = dom.nodes[node].parent else { return (vec![node], 0) };
    let els: Vec<NodeId> = dom.nodes[parent].children.iter().copied().filter(|&c| dom.element(c).is_some()).collect();
    let idx = els.iter().position(|&c| c == node).unwrap_or(0);
    (els, idx)
}

fn prev_element(dom: &Dom, node: NodeId) -> Option<NodeId> {
    let parent = dom.nodes[node].parent?;
    let ch = &dom.nodes[parent].children;
    let pos = ch.iter().position(|&c| c == node)?;
    ch[..pos].iter().rev().copied().find(|&c| dom.element(c).is_some())
}

fn parent_element(dom: &Dom, node: NodeId) -> Option<NodeId> {
    dom.nodes[node].parent.filter(|&p| dom.element(p).is_some())
}

/// The element around a node, stepping out of a shadow tree to its host.
fn outer_element(dom: &Dom, node: NodeId) -> Option<NodeId> {
    let p = dom.nodes[node].parent?;
    if dom.element(p).is_some() { Some(p) } else { dom.host_of(p) }
}

/// Does the compound speak of the host of the shadow tree its sheet is in?
fn is_host(c: &Compound) -> bool {
    c.pseudos.iter().any(|p| matches!(p, Pseudo::Host(_) | Pseudo::HostContext(_)))
}

/// `top` stands at the top of a shadow tree: does its host match the compound?
fn at_host(dom: &Dom, top: NodeId, sel: &Selector, idx: usize) -> bool {
    let c = &sel.compounds[idx];
    if idx != 0 || !is_host(c) {
        return false;
    }
    let host = dom.nodes[top].parent.and_then(|p| dom.host_of(p));
    host.and_then(|h| Some((h, dom.element(h)?))).is_some_and(|(h, e)| matches_compound(dom, h, e, c))
}

fn any_matches(dom: &Dom, node: NodeId, list: &[Selector]) -> bool {
    list.iter().any(|s| s.pseudo_el == PseudoEl::None && matches(dom, node, s, s.compounds.len() - 1))
}

/// What the `:has()` conditions of elements came to, by element.
type HasLog = HashMap<NodeId, Vec<(Rc<Vec<(Comb, Selector)>>, bool)>>;

thread_local! {
    /// Where to note what a `:has()` comes to, while an engine styles.
    static HAS_LOG: std::cell::RefCell<Option<HasLog>> = const { std::cell::RefCell::new(None) };
}

fn has_match(dom: &Dom, node: NodeId, list: &[(Comb, Selector)]) -> bool {
    list.iter().any(|(comb, s)| {
        let hit = |n: NodeId| matches(dom, n, s, s.compounds.len() - 1);
        match comb {
            Comb::Child => dom.nodes[node].children.iter().any(|&c| hit(c)),
            Comb::Descendant => {
                let mut stack: Vec<NodeId> = dom.nodes[node].children.clone();
                let mut found = false;
                while let Some(n) = stack.pop() {
                    if hit(n) {
                        found = true;
                        break;
                    }
                    stack.extend(dom.nodes[n].children.iter().copied());
                }
                found
            }
            Comb::Next | Comb::Later => {
                let (sibs, idx) = element_siblings(dom, node);
                let after = &sibs[(idx + 1).min(sibs.len())..];
                if *comb == Comb::Next { after.first().is_some_and(|&n| hit(n)) } else { after.iter().any(|&n| hit(n)) }
            }
        }
    })
}

/// Does the text of an element run from right to left? HTML, 3.2.6.4: its `dir` says, `auto`
/// going by the first letter that has a direction; without one that counts, its parent's does.
fn runs_rtl(dom: &Dom, node: NodeId) -> bool {
    fn first_strong(dom: &Dom, node: NodeId) -> Option<bool> {
        for &ch in &dom.nodes[node].children {
            let found = match &dom.nodes[ch].data {
                NodeData::Text(t) => t.chars().find_map(|c| match c as u32 {
                    0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF => Some(true),
                    _ if c.is_alphabetic() => Some(false),
                    _ => None,
                }),
                NodeData::Element(e) if matches!(e.tag.as_str(), "bdi" | "script" | "style" | "textarea") || e.attr("dir").is_some() => None,
                NodeData::Element(_) => first_strong(dom, ch),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }
    let mut cur = Some(node);
    while let Some(n) = cur {
        if let Some(e) = dom.element(n) {
            match e.attr("dir").map(|d| d.to_ascii_lowercase()).as_deref() {
                Some("ltr") => return false,
                Some("rtl") => return true,
                Some("auto") => return first_strong(dom, n).unwrap_or(false),
                None if e.tag == "bdi" => return first_strong(dom, n).unwrap_or(false),
                _ => {}
            }
        }
        cur = outer_element(dom, n);
    }
    false
}

/// Is this one of the elements that are links once they say where to?
fn is_link(e: &Element) -> bool {
    matches!(e.tag.as_str(), "a" | "area") && e.ns.as_deref().is_none_or(|u| u == crate::html::SVG_NS)
}

fn matches_compound(dom: &Dom, node: NodeId, e: &Element, c: &Compound) -> bool {
    if !c.space.holds(e.ns.as_deref()) {
        return false;
    }
    // Names of HTML in a page of HTML are the same in any capitals; all others are as they are written.
    let plain = |exact: &Option<String>| exact.is_none() || (e.ns.is_none() && !dom.in_xml(node));
    if let Some(t) = &c.tag {
        if e.tag != *(if plain(&c.exact) { t } else { c.exact.as_ref().unwrap_or(t) }) {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if e.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for cl in &c.classes {
        if !e.classes.iter().any(|x| x == cl) {
            return false;
        }
    }
    for a in &c.attrs {
        let name = if plain(&a.exact) { &a.name } else { a.exact.as_ref().unwrap_or(&a.name) };
        let fits = |v: &str| {
        let folded = a.fold.then(|| v.to_ascii_lowercase());
        let v = folded.as_deref().unwrap_or(v);
        match a.op {
            AttrOp::Exists => true,
            AttrOp::Eq => v == a.value,
            AttrOp::Includes => !a.value.is_empty() && v.split_ascii_whitespace().any(|w| w == a.value),
            AttrOp::Dash => v == a.value || (v.starts_with(a.value.as_str()) && v.as_bytes().get(a.value.len()) == Some(&b'-')),
            AttrOp::Prefix => !a.value.is_empty() && v.starts_with(a.value.as_str()),
            AttrOp::Suffix => !a.value.is_empty() && v.ends_with(a.value.as_str()),
            AttrOp::Substr => !a.value.is_empty() && v.contains(a.value.as_str()),
        }
        };
        let ok = if a.space == crate::css::Space::No && e.attr_ns.is_empty() {
            e.attr(name).is_some_and(fits)
        } else {
            e.attrs.iter().any(|(k, v)| {
                let ns = e.ns_of_attr(k).map_or("", |u| u);
                // An attribute of HTML's namespace is one like any other here: only those of none are its own.
                let same = match &a.space {
                    crate::css::Space::Any => true,
                    crate::css::Space::No => ns.is_empty(),
                    crate::css::Space::Html => ns == crate::xml::HTML_NS,
                    crate::css::Space::Is(u) => ns == &**u,
                };
                same && e.local_attr(k) == name && fits(v)
            })
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Never => false,
            Pseudo::Link => is_link(e) && e.attr("href").is_some(),
            Pseudo::Visited(want) => is_link(e) && e.attr("href").is_some_and(|h| was_visited(h) == *want),
            Pseudo::State(name) => dom.states.get(&node).is_some_and(|s| s.iter().any(|x| x == name)),
            Pseudo::Root => outer_element(dom, node).is_none(),
            Pseudo::Host(list) => dom.shadow_of(node).is_some() && list.as_ref().is_none_or(|l| any_matches(dom, node, l)),
            Pseudo::HostContext(list) => {
                let mut cur = dom.shadow_of(node).map(|_| node);
                while let Some(n) = cur.filter(|&n| !any_matches(dom, n, list)) {
                    cur = outer_element(dom, n);
                }
                cur.is_some()
            }
            // The slot is what the compound is about; what it shows is asked separately.
            Pseudo::Slotted(_) => true,
            // Likewise for a part, which the rest of the compound is about.
            Pseudo::Part(_) => return true,
            Pseudo::Empty => dom.nodes[node].children.iter().all(|&ch| match &dom.nodes[ch].data {
                NodeData::Element(_) => false,
                NodeData::Text(t) => t.is_empty(),
                _ => true,
            }),
            Pseudo::Checked => match e.tag.as_str() {
                "input" => {
                    e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox") || t.eq_ignore_ascii_case("radio"))
                        && e.checked.unwrap_or(e.attr("checked").is_some())
                }
                "option" => crate::forms::selected(dom, node),
                _ => false,
            },
            Pseudo::Valid | Pseudo::Invalid => match e.tag.as_str() {
                // A form or fieldset is valid when every control in it is.
                "form" | "fieldset" => {
                    let all_ok = dom.descendants(node).into_iter().all(|c| crate::forms::validity(dom, c).unwrap_or(0) == 0);
                    all_ok == matches!(p, Pseudo::Valid)
                }
                _ => crate::forms::validity(dom, node).is_some_and(|f| (f == 0) == matches!(p, Pseudo::Valid)),
            },
            Pseudo::InRange | Pseudo::OutOfRange => {
                crate::forms::has_range(e)
                    && crate::forms::validity(dom, node).is_some_and(|f| {
                        let out = f & (crate::forms::RANGE_UNDERFLOW | crate::forms::RANGE_OVERFLOW) != 0;
                        out == matches!(p, Pseudo::OutOfRange)
                    })
            }
            Pseudo::Required | Pseudo::Optional => {
                matches!(e.tag.as_str(), "input" | "select" | "textarea") && (e.attr("required").is_some() == matches!(p, Pseudo::Required))
            }
            Pseudo::ReadWrite => crate::forms::read_write(e) || crate::editing::mode(dom, node).is_some(),
            Pseudo::ReadOnly => !crate::forms::read_write(e) && crate::editing::mode(dom, node).is_none(),
            Pseudo::Disabled => e.attr("disabled").is_some(),
            Pseudo::Enabled => {
                matches!(e.tag.as_str(), "input" | "button" | "select" | "textarea" | "option") && e.attr("disabled").is_none()
            }
            Pseudo::Always => true,
            // The developer tools can take an element to be in any of these states.
            Pseudo::Hover => (dom.ui.hover.is_some() && dom.holds(node, dom.ui.hover)) || crate::devtools::forced(node, crate::devtools::HOVER),
            Pseudo::Active => (dom.ui.active.is_some() && dom.holds(node, dom.ui.active)) || crate::devtools::forced(node, crate::devtools::ACTIVE),
            Pseudo::Focus => dom.ui.focus == Some(node) || crate::devtools::forced(node, crate::devtools::FOCUS),
            Pseudo::FocusVisible => dom.ui.focus == Some(node) && (dom.ui.ring || crate::forms::is_text_field(e) || crate::editing::is_host(dom, node)),
            Pseudo::FocusWithin => dom.ui.focus.is_some() && dom.holds(node, dom.ui.focus),
            Pseudo::Target => dom.ui.target == Some(node) || (!dom.aims.is_empty() && dom.aims.get(&dom.top(node)) == Some(&node)),
            Pseudo::PlaceholderShown => e.attr("placeholder").is_some() && crate::forms::value(dom, node).is_empty(),
            Pseudo::Open => (e.attr("open").is_some() && matches!(e.tag.as_str(), "details" | "dialog")) || dom.ui.open == Some(node),
            Pseudo::Not(inner) => !matches_compound(dom, node, e, inner),
            Pseudo::Is(list, _) => list.iter().any(|s| s.pseudo_el == PseudoEl::None && matches(dom, node, s, s.compounds.len() - 1)),
            Pseudo::NotAny(list, _) => !list.iter().any(|s| matches(dom, node, s, s.compounds.len() - 1)),
            Pseudo::NthOf(a, b, from_end, list) => {
                let fits = |n: NodeId| list.iter().any(|s| s.pseudo_el == PseudoEl::None && matches(dom, n, s, s.compounds.len() - 1));
                fits(node) && {
                    let (sibs, _) = element_siblings(dom, node);
                    let among: Vec<NodeId> = sibs.iter().copied().filter(|&s| fits(s)).collect();
                    let i = among.iter().position(|&s| s == node).unwrap_or(0);
                    let pos = if *from_end { (among.len() - i) as i32 } else { i as i32 + 1 };
                    if *a == 0 { pos == *b } else { (pos - b) % a == 0 && (pos - b) / a >= 0 }
                }
            }
            Pseudo::Has(list) => {
                let found = has_match(dom, node, list);
                HAS_LOG.with_borrow_mut(|log| {
                    if let Some(log) = log {
                        let of = log.entry(node).or_default();
                        match of.iter_mut().find(|(l, _)| Rc::ptr_eq(l, list)) {
                            Some(one) => one.1 = found,
                            None => of.push((list.clone(), found)),
                        }
                    }
                });
                found
            }
            Pseudo::Lang(l) => {
                let mut cur = Some(node);
                let mut found = false;
                while let Some(n) = cur {
                    if let Some(v) = dom.element(n).and_then(|x| x.attr_in(crate::xml::XML_NS, "lang").or_else(|| x.attr("lang"))) {
                        let v = v.to_ascii_lowercase();
                        found = v == *l || (v.starts_with(l.as_str()) && v.as_bytes().get(l.len()) == Some(&b'-'));
                        break;
                    }
                    cur = dom.up(n);
                }
                found
            }
            Pseudo::Dir(rtl) => runs_rtl(dom, node) == *rtl,
            Pseudo::FirstChild | Pseudo::LastChild | Pseudo::OnlyChild | Pseudo::FirstOfType | Pseudo::LastOfType | Pseudo::OnlyOfType | Pseudo::Nth(..) => {
                // Selectors 4, 13.3: an element with no parent is still counted, as the only one in its list.
                let (sibs, idx) = element_siblings(dom, node);
                let same: Vec<NodeId> = sibs.iter().copied().filter(|&s| dom.element(s).is_some_and(|o| o.tag == e.tag && o.ns == e.ns)).collect();
                let tidx = same.iter().position(|&s| s == node).unwrap_or(0);
                match p {
                    Pseudo::FirstChild => idx == 0,
                    Pseudo::LastChild => idx + 1 == sibs.len(),
                    Pseudo::OnlyChild => sibs.len() == 1,
                    Pseudo::FirstOfType => tidx == 0,
                    Pseudo::LastOfType => tidx + 1 == same.len(),
                    Pseudo::OnlyOfType => same.len() == 1,
                    Pseudo::Nth(a, b, of_type, from_end) => {
                        let (i, n) = if *of_type { (tidx, same.len()) } else { (idx, sibs.len()) };
                        let pos = if *from_end { (n - i) as i32 } else { i as i32 + 1 };
                        if *a == 0 { pos == *b } else { (pos - b) % a == 0 && (pos - b) / a >= 0 }
                    }
                    _ => false,
                }
            }
        };
        if !ok {
            return false;
        }
    }
    true
}

pub fn matches(dom: &Dom, node: NodeId, sel: &Selector, idx: usize) -> bool {
    let Some(e) = dom.element(node) else { return false };
    // A host is found from inside its shadow tree, never as one element among others.
    if is_host(&sel.compounds[idx]) || !matches_compound(dom, node, e, &sel.compounds[idx]) {
        return false;
    }
    if idx == 0 {
        return true;
    }
    match sel.combs[idx - 1] {
        Comb::Child => match parent_element(dom, node) {
            Some(p) => matches(dom, p, sel, idx - 1),
            None => at_host(dom, node, sel, idx - 1),
        },
        Comb::Descendant => {
            let mut cur = parent_element(dom, node);
            let mut top = node;
            while let Some(p) = cur {
                if matches(dom, p, sel, idx - 1) {
                    return true;
                }
                top = p;
                cur = parent_element(dom, p);
            }
            at_host(dom, top, sel, idx - 1)
        }
        Comb::Next => prev_element(dom, node).is_some_and(|p| matches(dom, p, sel, idx - 1)),
        Comb::Later => {
            let mut cur = prev_element(dom, node);
            while let Some(p) = cur {
                if matches(dom, p, sel, idx - 1) {
                    return true;
                }
                cur = prev_element(dom, p);
            }
            false
        }
    }
}

// ───────────────────────────── cascade ─────────────────────────────

pub(crate) const UA_CSS: &str = r#"
@namespace "http://www.w3.org/1999/xhtml";
@namespace svg "http://www.w3.org/2000/svg";
html, address, blockquote, body, dd, div, dl, dt, fieldset, form, h1, h2, h3, h4, h5, h6, noframes, ol, p, ul,
center, dir, hr, menu, pre, article, aside, footer, header, hgroup, main, nav, section, figure, figcaption,
details, summary, legend, search, listing, xmp, plaintext, optgroup { display: block }
li { display: list-item }
head, script, style, title, meta, link, base, template, noembed, param, datalist, area, source, track { display: none }
option { display: block; min-height: 1.2em; padding: 0 2px 1px; white-space: nowrap }
optgroup { font-weight: bolder }
select[multiple]:not([size="1"]), select[size]:not([size="1"]):not([size="0"]):not([size=""]) { vertical-align: text-bottom }
optgroup option { font-weight: normal; padding-left: 20px }
dialog:not([open]), rp, datalist, template { display: none }
dialog { display: block }
body { margin: 8px }
h1 { font-size: 2em; margin: .67em 0 }
h2 { font-size: 1.5em; margin: .83em 0 }
h3 { font-size: 1.17em; margin: 1em 0 }
h4 { margin: 1.33em 0 }
h5 { font-size: .83em; margin: 1.67em 0 }
h6 { font-size: .67em; margin: 2.33em 0 }
h1, h2, h3, h4, h5, h6, b, strong, th { font-weight: bold }
p, dl, menu, dir, ul, ol, pre, listing, xmp, plaintext { margin: 1em 0 }
blockquote, figure { margin: 1em 40px }
i, cite, em, var, address, dfn { font-style: italic }
pre, tt, code, kbd, samp, listing, xmp, plaintext { font-family: monospace }
pre, listing, xmp, plaintext { white-space: pre }
big { font-size: larger }
small, sub, sup { font-size: smaller }
sub { vertical-align: sub }
sup { vertical-align: super }
s, strike, del { text-decoration: line-through }
u, ins { text-decoration: underline }
mark { background-color: yellow; color: black }
hr { border: 1px inset gray; margin: 8px auto; color: gray }
ol, ul, dir, menu { padding-left: 40px }
dd { margin-left: 40px }
ol { list-style-type: decimal }
ul ul, ol ul { list-style-type: circle }
ul ul ul, ol ul ul, ul ol ul, ol ol ul { list-style-type: square }
ol ul, ul ol, ul ul, ol ol { margin-top: 0; margin-bottom: 0 }
center { text-align: center }
nobr { white-space: nowrap }
nobr wbr { white-space: normal }
a:any-link { color: #0000EE; text-decoration: underline }
a:visited { color: #551A8B }
table { display: table; box-sizing: border-box; border-spacing: 2px; border-color: gray; text-indent: 0; text-align: left;
        font-size: inherit; line-height: normal; white-space: normal }
caption { display: table-caption; text-align: center }
thead { display: table-header-group; vertical-align: middle }
tbody { display: table-row-group; vertical-align: middle }
tfoot { display: table-footer-group; vertical-align: middle }
tr { display: table-row; vertical-align: inherit }
col { display: table-column }
colgroup { display: table-column-group }
audio { display: none }
audio[controls] { display: inline-block; width: 300px; height: 54px }
[hidden] { display: none }
[hidden=until-found i] { display: block }
td, th { display: table-cell; padding: 1px; vertical-align: inherit }
th { text-align: center }
img, object, embed, video, canvas, svg|svg, iframe { display: inline-block }
svg|script, svg|style, svg|title, svg|desc, svg|metadata { display: none }
svg|svg svg|svg, svg|symbol, svg|marker, svg|pattern, svg|foreignObject { overflow: hidden }
input, button, select, textarea { display: inline-block; appearance: auto; font-family: sans-serif; font-size: 13.3333px;
        color: black; line-height: normal; text-align: left; text-indent: 0; text-transform: none;
        letter-spacing: normal; word-spacing: normal; text-shadow: none;
        white-space: pre; font-weight: normal; font-style: normal }
input::placeholder, textarea::placeholder { color: #757575 }
q::before { content: open-quote }
q::after { content: close-quote }
meter, progress { appearance: auto }
input, textarea, select { border: 2px inset #767676; background-color: white; padding: 1px 2px }
button, select { white-space: normal }
select { border: 1px solid #767676; padding: 0 }
button, select, input[type=submit], input[type=button], input[type=reset], input[type=checkbox], input[type=radio], input[type=color] { box-sizing: border-box }
input[type=hidden] { display: none }
input[type=checkbox], input[type=radio] { border: 0; padding: 0; margin: 3px 3px 0 5px; background-color: transparent }
input[type=submit], input[type=button], input[type=reset], button { border: 2px outset #767676;
        background-color: #efefef; padding: 1px 6px; text-align: center }
input[type=image], input[type=file], input[type=range] { border: 0; padding: 0; background-color: transparent }
input[type=range] { margin: 2px; cursor: default }
input[type=search] { box-sizing: border-box }
input[type=color] { border: 1px solid #767676; padding: 1px 2px; background-color: #efefef; cursor: default }
*|*:focus-visible { outline: 2px solid #1a73e8 }
input[type=search], input[type=text], input:not([type]) { cursor: text }
input[type=date], input[type=time], input[type=datetime-local], input[type=month], input[type=week] { font-family: monospace; cursor: default }
summary, label { cursor: default }
[contenteditable='' i], [contenteditable=true i], [contenteditable=plaintext-only i] { overflow-wrap: break-word; cursor: text }
a:any-link, svg|a:any-link { cursor: pointer }
textarea { resize: both; white-space: pre-wrap; overflow-wrap: break-word; cursor: text; font-family: monospace; vertical-align: text-bottom; padding: 2px;
        border: 1px solid #767676; border-radius: 3px }
fieldset { border: 2px groove #c0c0c0; padding: .35em .75em .625em; margin: 0 2px }
iframe { border: 2px inset #eee }
slot { display: contents }
"#;

thread_local! {
    static UA_SHEET: Rc<Stylesheet> = Rc::new(parse_stylesheet(UA_CSS));
}

thread_local! {
    /// The content-box sizes of the query containers, as the last layout left them.
    static CONTAINER_SIZES: std::cell::RefCell<HashMap<NodeId, (f32, f32)>> = std::cell::RefCell::new(HashMap::default());
}

/// Tell the next style computation how large each query container came out.
pub fn set_container_sizes(sizes: HashMap<NodeId, (f32, f32)>) {
    CONTAINER_SIZES.with(|c| *c.borrow_mut() = sizes);
}

/// Do all of a rule's container queries hold for `node`? Each is asked of the nearest ancestor
/// that is a container (of the right name); with no such ancestor, or before its size is known, it fails.
fn containers_match(dom: &Dom, tree: &StyleTree, node: NodeId, queries: &[Rc<ContainerQuery>], sizes: &HashMap<NodeId, (f32, f32)>) -> bool {
    queries.iter().all(|q| {
        let mut p = dom.shown_in(node);
        while let Some(n) = p {
            if let Some(st) = &tree.styles[n] {
                let named = match &q.name {
                    Some(name) => st.container_name.as_deref().is_some_and(|names| names.split(' ').any(|x| x == name)),
                    None => true,
                };
                if st.container_type != 0 && named {
                    return sizes.get(&n).is_some_and(|&(w, h)| q.matches(w, h));
                }
            }
            p = dom.shown_in(n);
        }
        false
    })
}

struct Entry<'a> {
    sel: &'a Selector,
    decls: &'a Rc<Vec<Decl>>,
    container: Option<&'a [Rc<ContainerQuery>]>,
    /// (origin << 56) | (specificity << 24) | order
    key: u64,
    /// Hashes of up to two classes or ids that some ancestor must carry for the selector to match; 0 for none.
    need: [u32; 2],
}

/// A hash of a class (kind '.') or id (kind '#'), never 0.
fn key_hash(kind: u8, name: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5 ^ kind as u32;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    h | 1
}

/// What the ancestors of an element matching `sel` must have: taken from the compounds that
/// stand before a descendant or child combinator.
fn ancestor_needs(sel: &Selector) -> [u32; 2] {
    let mut need = [0u32; 2];
    let mut k = 0;
    for i in (0..sel.compounds.len().saturating_sub(1)).rev() {
        // A compound followed by a sibling combinator describes a sibling, not an ancestor.
        if !matches!(sel.combs[i], Comb::Descendant | Comb::Child) || k == 2 {
            continue;
        }
        let c = &sel.compounds[i];
        if let Some(id) = &c.id {
            need[k] = key_hash(b'#', id);
            k += 1;
        } else if let Some(class) = c.classes.first() {
            need[k] = key_hash(b'.', class);
            k += 1;
        }
    }
    need
}

/// Counts of the classes and ids on the ancestors of the element being styled, by hash.
struct Ancestors {
    counts: Vec<u16>,
}

impl Ancestors {
    const MASK: u32 = 0x3FFF;
    fn new() -> Ancestors {
        Ancestors { counts: vec![0; Self::MASK as usize + 1] }
    }
    fn change(&mut self, e: &Element, add: bool) {
        let mut bump = |h: u32| {
            let slot = &mut self.counts[(h & Self::MASK) as usize];
            *slot = if add { slot.saturating_add(1) } else { slot.saturating_sub(1) };
        };
        if let Some(id) = &e.id {
            bump(key_hash(b'#', id));
        }
        for c in &e.classes {
            bump(key_hash(b'.', c));
        }
    }
    fn may_have(&self, need: [u32; 2]) -> bool {
        need.iter().all(|&h| h == 0 || self.counts[(h & Self::MASK) as usize] > 0)
    }
}

#[derive(Default)]
struct Index<'a> {
    by_id: HashMap<&'a str, Vec<Entry<'a>>>,
    by_class: HashMap<&'a str, Vec<Entry<'a>>>,
    by_tag: HashMap<&'a str, Vec<Entry<'a>>>,
    universal: Vec<Entry<'a>>,
    /// Rules of a shadow tree about its host, about what its slots show, and rules about the parts
    /// of the shadow trees in the tree the sheet belongs to.
    host: Vec<Entry<'a>>,
    slotted: Vec<Entry<'a>>,
    parts: Vec<Entry<'a>>,
}

/// The rules that hold in one shadow tree, or in several with the same sheets.
pub struct Scope {
    index: Index<'static>,
    sheets: Vec<Rc<Stylesheet>>,
}

thread_local! {
    static SCOPES: std::cell::RefCell<HashMap<Vec<usize>, Rc<Scope>>> = std::cell::RefCell::new(HashMap::default());
}

impl Scope {
    fn of(author: Vec<Rc<Stylesheet>>) -> Rc<Scope> {
        let mut key: Vec<usize> = author.iter().map(|s| Rc::as_ptr(s) as usize).collect();
        // Rules that ask about the window are sorted out anew for each size of it.
        if author.iter().any(|s| s.rules.iter().any(|r| r.media.is_some())) {
            let (vw, vh) = crate::css::media_viewport();
            key.extend([usize::MAX, vw.to_bits() as usize, vh.to_bits() as usize]);
        }
        if let Some(s) = SCOPES.with(|c| c.borrow().get(&key).cloned()) {
            return s;
        }
        let mut sheets = vec![UA_SHEET.with(|s| s.clone())];
        sheets.extend(author);
        let (mut index, mut order, ranks) = (Index::default(), 0, layer_ranks(&sheets));
        for (i, s) in sheets.iter().enumerate() {
            // SAFETY: as in `Engine::new`: the scope holds the sheets for as long as the index.
            let s: &'static Stylesheet = unsafe { &*Rc::as_ptr(s) };
            index.add(s, if i == 0 { 0 } else { 2 }, &mut order, &ranks[i]);
        }
        let scope = Rc::new(Scope { index, sheets });
        SCOPES.with(|c| {
            let mut c = c.borrow_mut();
            // The key names sheets by where they are, which the scopes kept here keep true.
            if c.len() > 500 {
                c.clear();
            }
            c.insert(key, scope.clone());
        });
        scope
    }
}

/// Where each layer of each sheet stands among all the layers of the sheets together: the higher wins.
/// Cascade 5, 6.4.3: layers are taken in the order they were first named, each inside the layer it
/// was named in, and what is straight in a layer comes after all the layers inside it.
fn layer_ranks(sheets: &[Rc<Stylesheet>]) -> Vec<Vec<u64>> {
    #[derive(Default)]
    struct Node {
        name: String,
        inner: Vec<usize>,
        rank: u64,
    }
    let mut nodes = vec![Node::default()];
    let mut at: Vec<Vec<usize>> = Vec::with_capacity(sheets.len());
    for (i, sheet) in sheets.iter().enumerate() {
        at.push(
            sheet
                .layers
                .iter()
                .map(|full| {
                    let mut cur = 0;
                    for part in full.split('.') {
                        // A layer without a name is itself only, whichever sheet it is in.
                        let name = if part.starts_with('\u{1}') { format!("{part}:{i}") } else { part.to_string() };
                        cur = match nodes[cur].inner.iter().copied().find(|&k| nodes[k].name == name) {
                            Some(k) => k,
                            None => {
                                nodes.push(Node { name, ..Node::default() });
                                let k = nodes.len() - 1;
                                nodes[cur].inner.push(k);
                                k
                            }
                        };
                    }
                    cur
                })
                .collect(),
        );
    }
    fn number(nodes: &mut [Node], n: usize, next: &mut u64) {
        for k in nodes[n].inner.clone() {
            number(nodes, k, next);
        }
        nodes[n].rank = *next;
        *next += 1;
    }
    number(&mut nodes, 0, &mut 0);
    at.iter().map(|sheet| sheet.iter().map(|&n| nodes[n].rank).collect()).collect()
}

impl<'a> Index<'a> {
    /// `ranks` is the sheet's share of `layer_ranks`; rules outside any layer outrank every layer.
    fn add(&mut self, sheet: &'a Stylesheet, origin: u64, order: &mut u64, ranks: &[u64]) {
        for rule in &sheet.rules {
            if !rule.media_holds() {
                continue;
            }
            let layer = if rule.layer == 0 { 0xFF } else { ranks[rule.layer as usize - 1].min(0xFE) };
            for sel in &rule.selectors {
                // A selector that can never match is not worth testing against every element.
                if sel.compounds.last().is_some_and(|c| c.pseudos.iter().any(|p| matches!(p, Pseudo::Never))) {
                    continue;
                }
                *order += 1;
                let last = sel.compounds.last().unwrap();
                let special = last.pseudos.iter().find_map(|p| match p {
                    Pseudo::Host(_) | Pseudo::HostContext(_) => Some(1),
                    Pseudo::Slotted(_) => Some(2),
                    Pseudo::Part(_) => Some(3),
                    _ => None,
                });
                // What a tree says about its own elements outranks what a shadow tree says about
                // its host and slotted elements, and is outranked by rules for parts from outside.
                let origin = match special {
                    Some(1 | 2) => 1,
                    Some(_) => 3,
                    None => origin,
                };
                let key = (origin << 56) | (layer << 48) | ((sel.specificity.min(0xFF_FFFF) as u64) << 24) | (*order & 0xFF_FFFF);
                let e = Entry { sel, decls: &rule.decls, key, container: rule.container.as_ref().map(|c| c.as_slice()), need: ancestor_needs(sel) };
                if let Some(kind) = special {
                    match kind {
                        1 => self.host.push(e),
                        2 => self.slotted.push(e),
                        _ => self.parts.push(e),
                    }
                } else if let Some(id) = &last.id {
                    self.by_id.entry(id).or_default().push(e);
                } else if let Some(c) = last.classes.first() {
                    self.by_class.entry(c).or_default().push(e);
                } else if let Some(t) = &last.tag {
                    // What is not HTML is found by the name as it is written.
                    if let Some(x) = &last.exact {
                        self.by_tag.entry(x).or_default().push(Entry { decls: e.decls, ..e });
                    }
                    self.by_tag.entry(t).or_default().push(e);
                } else {
                    self.universal.push(e);
                }
            }
        }
    }
}

/// The addresses gone to, by the site that was showing when each was: a site sees as visited only
/// what was reached from its own pages and its own pages, so it learns nothing of the rest of the history.
static VISITED: std::sync::Mutex<Option<HashMap<String, crate::map::HashSet<String>>>> = std::sync::Mutex::new(None);

thread_local! {
    /// The address that the links of the page being styled are read against.
    static LINK_BASE: std::cell::RefCell<Option<url::Url>> = const { std::cell::RefCell::new(None) };
}

fn site_of(u: &url::Url) -> String {
    format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(0))
}

/// Note that `to` was gone to, from a page of `from` if any.
pub fn visit(from: Option<&url::Url>, to: &url::Url) {
    if !matches!(to.scheme(), "http" | "https" | "file") {
        return;
    }
    let mut all = VISITED.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(Default::default);
    for site in from.into_iter().chain([to]).map(site_of) {
        all.entry(site).or_default().insert(to.as_str().to_string());
    }
}

/// Say where the links of the page about to be styled start from.
pub fn set_link_base(base: &url::Url) {
    LINK_BASE.with(|b| {
        if b.borrow().as_ref() != Some(base) {
            *b.borrow_mut() = Some(base.clone());
        }
    });
}

fn was_visited(href: &str) -> bool {
    LINK_BASE.with(|b| {
        let b = b.borrow();
        let Some(base) = b.as_ref() else { return false };
        let all = VISITED.lock().unwrap_or_else(|e| e.into_inner());
        let Some(seen) = all.as_ref().and_then(|a| a.get(&site_of(base))) else { return false };
        base.join(href).is_ok_and(|u| seen.contains(u.as_str()))
    })
}

/// The pseudo-elements that `StyleTree::more` keeps.
/// How selected text looks, as far as a page says so.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Selected {
    pub color: Option<Color>,
    pub background: Option<Color>,
    /// The lines and their colour.
    pub decoration: Option<(u8, Option<Color>)>,
    pub shadow: Option<Rc<[(ShadowC, bool)]>>,
}

const MORE: [PseudoEl; 4] = [PseudoEl::Marker, PseudoEl::Placeholder, PseudoEl::FirstLetter, PseudoEl::FirstLine];

pub struct StyleTree {
    pub styles: Vec<Option<Rc<Style>>>,
    pub before: HashMap<NodeId, Rc<Style>>,
    pub after: HashMap<NodeId, Rc<Style>>,
    /// The styles of `::marker` and `::placeholder`, where a rule speaks of them.
    pub more: HashMap<(NodeId, PseudoEl), Rc<Style>>,
    /// The elements with a declaration that says `inherit`: they follow any change to their parent.
    pub explicit: crate::map::HashSet<NodeId>,
    /// What is said of each SVG element (see `Said`), and what lengths are measured by.
    pub said: HashMap<NodeId, Rc<Said>>,
    said_cx: Option<Rc<Ctx>>,
}

/// What the rules, the attributes and the `style` attribute say of an SVG element, in the order
/// they apply. It is kept because such an element may be drawn where it does not stand: as a copy
/// made by `<use>`, or as part of a pattern or a marker under something that is not displayed. Its
/// style is then worked out again there, under the element it is drawn for.
pub struct Said {
    decls: Vec<(Decl, Tier)>,
    /// A number that is the same for the same declarations.
    pub stamp: u64,
}

impl Said {
    /// The ids of what the declarations refer to with `url(#id)`.
    pub fn refs(&self) -> impl Iterator<Item = &str> {
        self.decls.iter().filter_map(|(d, _)| match &d.1 {
            Val::Url(Some(u)) => Some(u.rsplit('#').next().unwrap_or(u)),
            Val::Svg(crate::svgcss::V::Paint(id, _)) => Some(&id[..]),
            _ => None,
        })
    }
}

/// Feeds what is written to it into a hash.
struct HashWriter(std::collections::hash_map::DefaultHasher);

impl std::fmt::Write for HashWriter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        std::hash::Hasher::write(&mut self.0, s.as_bytes());
        Ok(())
    }
}

impl StyleTree {
    /// The style of an SVG element drawn as a child of something other than its parent.
    pub fn restyled(&self, node: NodeId, parent: &Style) -> Option<Style> {
        self.restyled_with(node, parent, &[])
    }

    /// The same, with more declarations laid over what is said: those of the animation elements.
    pub fn restyled_with(&self, node: NodeId, parent: &Style, more: &[(Prop, Val)]) -> Option<Style> {
        let (said, cx) = (self.said.get(&node)?, self.said_cx.as_ref()?);
        let more: Vec<Decl> = more.iter().map(|(p, v)| (*p, v.clone(), false)).collect();
        let matched: Vec<(&Decl, Tier)> = said.decls.iter().map(|(d, t)| (d, *t)).chain(more.iter().map(|d| (d, INLINE))).collect();
        let mut st = Style::inherit(parent);
        st.local_vars = cx.local_init.clone();
        cascade(&mut st, parent, &matched, cx);
        finish(&mut st, parent, false);
        Some(st)
    }

    fn say(&mut self, node: NodeId, matched: &[(&Decl, Tier)], cx: &Ctx) {
        let same = self.said.get(&node).is_some_and(|s| s.decls.len() == matched.len() && s.decls.iter().zip(matched).all(|(a, b)| a.1 == b.1 && a.0 == *b.0));
        if !same {
            use std::fmt::Write;
            let mut h = HashWriter(Default::default());
            for (d, t) in matched {
                let _ = write!(h, "{d:?}{t}");
            }
            self.said.insert(node, Rc::new(Said { decls: matched.iter().map(|(d, t)| ((*d).clone(), *t)).collect(), stamp: std::hash::Hasher::finish(&h.0) }));
        }
        if self.said_cx.as_ref().is_none_or(|c| (c.root_font, c.vw, c.vh) != (cx.root_font, cx.vw, cx.vh)) {
            self.said_cx = Some(Rc::new(cx.clone()));
        }
    }

    /// Forget the styles of everything under `top`, and of `top` itself if asked.
    pub fn forget(&mut self, dom: &Dom, top: NodeId, itself: bool) -> usize {
        let shadows = dom.has_shadows();
        let below = |n: NodeId, stack: &mut Vec<NodeId>| {
            stack.extend(dom.nodes[n].children.iter().copied());
            if shadows {
                if let Some((root, _)) = dom.shadow_of(n) {
                    stack.extend(dom.nodes[root].children.iter().copied());
                }
                stack.extend(dom.assigned(n));
            }
        };
        let mut stack = Vec::new();
        if itself { stack.push(top) } else { below(top, &mut stack) }
        let mut count = 0;
        while let Some(n) = stack.pop() {
            count += 1;
            // What else is known of an element came with its style.
            if self.styles.get_mut(n).is_some_and(|slot| slot.take().is_some()) {
                self.before.remove(&n);
                self.after.remove(&n);
                MORE.iter().for_each(|&which| drop(self.more.remove(&(n, which))));
                self.explicit.remove(&n);
            }
            below(n, &mut stack);
        }
        count
    }
}

fn px_or_pct(v: &str) -> Option<Len> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(Len::Pct);
    }
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse::<f32>().ok().map(Len::Px)
}

fn legacy_color(v: &str) -> Option<Color> {
    let v = v.trim();
    let toks = tokenize(v);
    if let [t] = toks.as_slice() {
        if let Some(Some(c)) = parse_color(t) {
            return Some(c);
        }
    }
    parse_hex(v.trim_start_matches('#'))
}

/// Presentational hints from HTML attributes, as zero-specificity author declarations.
fn hints(dom: &Dom, node: NodeId, e: &Element, out: &mut Vec<Decl>) {
    use Prop as P;
    // SVG presentation attributes.
    if e.ns.as_deref() == Some(crate::html::SVG_NS) {
        let mut found = Vec::new();
        // Inside a drawing, transforms turn about its corner unless they say otherwise.
        if dom.up(node).and_then(|p| dom.element(p)).is_some_and(|p| p.ns.as_deref() == Some(crate::html::SVG_NS)) {
            found.push((P::TransformOrigin, Val::Pos(Len::Px(0.0), Len::Px(0.0))));
        }
        for (name, v) in &e.attrs {
            crate::svgcss::hint(name, v, &mut found);
        }
        // Of a drawing in a page these are its size in CSS, which `height: auto` is not.
        let outermost = || dom.nodes[node].parent.and_then(|p| dom.element(p)).is_some_and(|p| p.ns.as_deref() != Some(crate::html::SVG_NS));
        if e.tag == "svg" && outermost() {
            for name in ["width", "height"] {
                let Some(v) = e.attr(name).map(str::trim) else { continue };
                let v = if v.parse::<f32>().is_ok() { format!("{v}px") } else { v.to_string() };
                parse_declaration(name, &tokenize(&v), &mut found);
            }
        }
        out.extend(found.into_iter().map(|(p, v)| (p, v, false)));
        return;
    }
    if e.ns.is_some() {
        return;
    }
    let mut push = |p: Prop, v: Val| out.push((p, v, false));
    let tag = e.tag.as_str();
    if let Some(c) = e.attr("bgcolor").and_then(legacy_color) {
        if matches!(tag, "body" | "table" | "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" | "marquee") {
            push(P::BackgroundColor, Val::Color(Some(c)));
        }
    }
    if tag == "body" {
        if let Some(c) = e.attr("text").and_then(legacy_color) {
            push(P::Color, Val::Color(Some(c)));
        }
    }
    if tag == "font" {
        if let Some(c) = e.attr("color").and_then(legacy_color) {
            push(P::Color, Val::Color(Some(c)));
        }
        if let Some(f) = e.attr("face") {
            let fams: Vec<String> = f.split(',').map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase()).collect();
            push(P::FontFamily, Val::Families(fams.into()));
        }
        if let Some(s) = e.attr("size") {
            let s = s.trim();
            let n: i32 = s.trim_start_matches(['+', '-']).parse().unwrap_or(3);
            let n = if s.starts_with('+') { 3 + n } else if s.starts_with('-') { 3 - n } else { n };
            push(P::FontSize, Val::FontSize(FontSize::Word(n.clamp(1, 7) as u8)));
        }
    }
    if matches!(tag, "img" | "table" | "td" | "th" | "col" | "object" | "embed" | "iframe" | "video" | "hr" | "input") {
        if let Some(l) = e.attr("width").and_then(px_or_pct) {
            if tag != "input" || e.attr("type") == Some("image") {
                push(P::Width, Val::Len(l));
            }
        }
        if let Some(l) = e.attr("height").and_then(px_or_pct) {
            if tag != "input" || e.attr("type") == Some("image") {
                push(P::Height, Val::Len(l));
            }
        }
    }
    if matches!(tag, "ol" | "ul" | "li") {
        // The letters tell capitals from small ones; the words do not.
        let ty = e.attr("type").and_then(|t| match t.trim() {
            "1" => Some(ListType::Decimal),
            "a" => Some(ListType::LowerAlpha),
            "A" => Some(ListType::UpperAlpha),
            "i" => Some(ListType::LowerRoman),
            "I" => Some(ListType::UpperRoman),
            t => Some(t.to_ascii_lowercase()).filter(|t| matches!(t.as_str(), "disc" | "circle" | "square" | "none")).and_then(|t| ListType::parse(&t)),
        });
        if let Some(ty) = ty {
            push(P::ListStyleType, Val::ListType(ty));
        }
    }
    if tag == "br" {
        match e.attr("clear").map(|c| c.to_ascii_lowercase()).as_deref() {
            Some("left") => push(P::Clear, Val::Clear(Clear::Left)),
            Some("right") => push(P::Clear, Val::Clear(Clear::Right)),
            Some("all" | "both") => push(P::Clear, Val::Clear(Clear::Both)),
            _ => {}
        }
    }
    if let Some(a) = e.attr("align") {
        let a = a.to_ascii_lowercase();
        if matches!(tag, "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "tr" | "center" | "caption") {
            if let Some(t) = TextAlign::parse(&a) {
                push(P::TextAlign, Val::TextAlign(t));
            }
        } else if tag == "table" && a == "center" {
            push(P::MarginLeft, Val::Len(Len::Auto));
            push(P::MarginRight, Val::Len(Len::Auto));
        } else if matches!(tag, "img" | "table" | "object" | "iframe") && (a == "left" || a == "right") {
            push(P::Float, Val::Float(if a == "left" { Float::Left } else { Float::Right }));
        }
    }
    match e.attr("dir").map(|d| d.trim().to_ascii_lowercase()).as_deref() {
        Some("rtl") => push(P::Direction, Val::Bool(true)),
        Some("ltr") => push(P::Direction, Val::Bool(false)),
        _ => {}
    }
    if tag == "tr" {
        if let Some(l) = e.attr("height").and_then(px_or_pct) {
            push(P::Height, Val::Len(l));
        }
    }
    if matches!(tag, "td" | "th" | "tr" | "tbody" | "thead" | "tfoot") {
        match e.attr("valign").map(|v| v.to_ascii_lowercase()).as_deref() {
            Some("top") => push(P::VerticalAlign, Val::VAlign(VAlign::Top)),
            Some("middle") => push(P::VerticalAlign, Val::VAlign(VAlign::Middle)),
            Some("bottom") => push(P::VerticalAlign, Val::VAlign(VAlign::Bottom)),
            _ => {}
        }
        if e.attr("nowrap").is_some() {
            push(P::WhiteSpace, Val::WhiteSpace(WhiteSpace::Nowrap));
        }
    }
    if matches!(tag, "table" | "img") {
        if let Some(b) = e.attr("border") {
            let w = b.trim().parse::<f32>().unwrap_or(1.0);
            for i in 0..4 {
                push([P::BorderTopWidth, P::BorderRightWidth, P::BorderBottomWidth, P::BorderLeftWidth][i], Val::Len(Len::Px(w)));
                let style = if tag == "table" { BorderStyle::Outset } else { BorderStyle::Solid };
                push([P::BorderTopStyle, P::BorderRightStyle, P::BorderBottomStyle, P::BorderLeftStyle][i], Val::BorderStyle(style));
            }
        }
    }
    if tag == "table" {
        if let Some(s) = e.attr("cellspacing").and_then(|v| v.trim().parse::<f32>().ok()) {
            push(P::BorderSpacing, Val::Len(Len::Px(s)));
            push(P::BorderSpacingDown, Val::Len(Len::Px(s)));
        }
    }
    if matches!(tag, "td" | "th") {
        if let Some(table) = dom.closest(node, "table").and_then(|t| dom.element(t)) {
            if let Some(p) = table.attr("cellpadding").and_then(|v| v.trim().parse::<f32>().ok()) {
                for prop in [P::PaddingTop, P::PaddingRight, P::PaddingBottom, P::PaddingLeft] {
                    push(prop, Val::Len(Len::Px(p)));
                }
            }
            if table.attr("border").is_some_and(|b| b.trim() != "0") {
                for i in 0..4 {
                    push([P::BorderTopWidth, P::BorderRightWidth, P::BorderBottomWidth, P::BorderLeftWidth][i], Val::Len(Len::Px(1.0)));
                    push([P::BorderTopStyle, P::BorderRightStyle, P::BorderBottomStyle, P::BorderLeftStyle][i], Val::BorderStyle(BorderStyle::Inset));
                    push([P::BorderTopColor, P::BorderRightColor, P::BorderBottomColor, P::BorderLeftColor][i], Val::Color(Some(Color::rgb(128, 128, 128))));
                }
            }
        }
    }
}

fn blockify(d: Display) -> Display {
    match d {
        Display::Inline | Display::InlineBlock | Display::TableRowGroup | Display::TableHeaderGroup
        | Display::TableFooterGroup | Display::TableRow | Display::TableCell | Display::TableColumn
        | Display::TableColumnGroup | Display::TableCaption => Display::Block,
        Display::InlineTable => Display::Table,
        Display::InlineFlex => Display::Flex,
        Display::InlineGrid => Display::Grid,
        other => other,
    }
}

/// The flexible boxes of 2009, which some pages still write (Compatibility, 4.2). They are laid
/// out as flex containers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OldBox {
    /// This is such a container: its items go by `flex` and `group` below.
    pub on: bool,
    pub down: bool,
    pub back: bool,
    pub pack: Justify,
    pub align: Align,
    pub flex: f32,
    pub group: i32,
}

impl Default for OldBox {
    fn default() -> OldBox {
        OldBox { on: false, down: false, back: false, pack: Justify::FlexStart, align: Align::Stretch, flex: 0.0, group: 1 }
    }
}

/// What lines the text of a box has: those of the boxes around it, which reach into it unless it is
/// out of the flow or stands in a line as a whole (Text Decoration 3, 2), and its own.
fn decorate(st: &mut Style, parent: &Style) {
    let alone = st.is_abs() || st.float != Float::None || matches!(st.display, Display::InlineBlock | Display::InlineTable | Display::InlineFlex | Display::InlineGrid);
    let mut decos = if alone { None } else { parent.decos.clone() };
    if st.text_decoration != 0 {
        let px = |p: Prop| match st.said(p) {
            Some(crate::rare::R::Len(l)) => Some(l.or0(st.font_size)),
            _ => None,
        };
        let own = Deco {
            lines: st.text_decoration,
            color: st.tint(Prop::DecorationColor).unwrap_or(st.color),
            style: Stroke::parse(st.word(Prop::DecorationStyle)).unwrap_or(Stroke::Solid),
            thick: px(Prop::DecorationThickness).unwrap_or(st.font_size / 10.0).max(0.0),
            auto: px(Prop::DecorationThickness).is_none(),
            offset: px(Prop::UnderlineOffset),
            under: st.word(Prop::UnderlinePosition).starts_with("under"),
        };
        decos.get_or_insert_with(Rc::default);
        decos.as_mut().map(Rc::make_mut).unwrap().push(own);
    }
    if st.decos != decos {
        st.decos = decos;
    }
}

/// What a box is for the boxes inside it by what it says it holds, or says is going to change.
fn contain(st: &mut Style) {
    if st.rare.is_empty() {
        return;
    }
    // A box in a line of text has nothing to hold or to move.
    let boxed = !matches!(st.display, Display::Inline | Display::Contents | Display::None);
    let held = boxed && (st.contains("paint") || st.contains("layout"));
    let will = |of: &[&str]| st.word(Prop::WillChange).split(", ").any(|w| of.contains(&w));
    let moves = boxed && will(&["transform", "-webkit-transform", "translate", "rotate", "scale", "perspective"]);
    let (holds, stacks) = (
        held || moves || will(&["filter", "backdrop-filter", "-webkit-filter", "-webkit-backdrop-filter"]),
        st.word(Prop::Isolation) == "isolate" || will(&["opacity", "mix-blend-mode", "isolation", "clip-path", "mask", "mask-image", "position"]),
    );
    (st.holds, st.stacks) = (holds, holds || stacks);
}

fn finish(st: &mut Style, parent: &Style, is_root: bool) {
    st.join_overflow();
    contain(st);
    decorate(st, parent);
    if st.display == Display::None {
        return;
    }
    if matches!(st.display, Display::OldBox | Display::InlineOldBox) {
        let inline = st.display == Display::InlineOldBox;
        if st.line_clamp.is_some() && st.old.down {
            // The way to ask for a few lines of text only: not a flex container at all.
            st.display = if inline { Display::InlineBlock } else { Display::Block };
        } else {
            st.display = if inline { Display::InlineFlex } else { Display::Flex };
            st.old.on = true;
            st.flex_direction = match (st.old.down, st.old.back) {
                (false, false) => FlexDir::Row,
                (false, true) => FlexDir::RowReverse,
                (true, false) => FlexDir::Column,
                (true, true) => FlexDir::ColumnReverse,
            };
            (st.flex_wrap, st.flex_wrap_reverse) = (false, false);
            (st.justify_content, st.align_items) = (st.old.pack, st.old.align);
            (st.safety[3], st.safety[1]) = (0, 0);
        }
    }
    if st.is_abs() {
        st.float = Float::None;
    }
    if st.is_abs() || st.float != Float::None || is_root {
        st.in_line = matches!(st.display, Display::Inline | Display::InlineBlock | Display::InlineTable | Display::InlineFlex | Display::InlineGrid);
        st.display = blockify(st.display);
    }
}

/// Where a declaration comes from, as far as it matters once the rules are in order: `UA` for the
/// browser's own sheet, else a number that is the same for declarations of one origin and layer and
/// higher the more an important declaration from there counts.
type Tier = u16;
const UA: Tier = 0;
/// The style attribute: Cascade 5, 6.1, what is attached to the element beats what rules say of it.
const INLINE: Tier = Tier::MAX;

/// The declarations with their tiers in the order they apply: normal ones, then important author
/// ones, then important UA ones. Cascade 5, 6.4.3: among important declarations the layers are
/// turned round, the first layer winning and what is in no layer losing to them all.
fn in_order_tiered<'a>(matched: &'a [(&'a Decl, Tier)]) -> impl Iterator<Item = (&'a Decl, Tier)> {
    let normal = matched.iter().filter(|(d, _)| !d.2).copied();
    let mut author: Vec<(&Decl, Tier)> = matched.iter().filter(|(d, t)| d.2 && *t != UA).copied().collect();
    if author.windows(2).any(|w| w[0].1 > w[1].1) {
        author.sort_by_key(|(_, t)| *t);
    }
    let ua = matched.iter().filter(|(d, t)| d.2 && *t == UA).copied();
    normal.chain(author).chain(ua)
}

fn in_order<'a>(matched: &'a [(&'a Decl, Tier)]) -> impl Iterator<Item = &'a Decl> {
    in_order_tiered(matched).map(|(d, _)| d)
}

/// Set the element's custom properties, then turn each declaration that uses `var()` into
/// ordinary declarations. Returns the list to apply in place of `matched`.
fn expand(st: &mut Style, parent: &Style, matched: &[(&Decl, Tier)], cx: &Ctx) -> Vec<(Decl, Tier)> {
    use crate::cssx::{has_var, substitute, Vars};
    let mut vars: Option<Vars> = None;
    let mut local: Option<Vars> = None;
    let mut declared: Vec<Rc<str>> = Vec::new();
    // What a CSS-wide keyword makes of a custom property; `below` is what the layers under the
    // declaration's own came to (Cascade 5, 7.3.5, for `revert-layer`).
    let keyword_value = |toks: &[Tok], name: &Rc<str>, is_local: bool, below: &Option<Rc<[Tok]>>| -> Option<Option<Rc<[Tok]>>> {
        let keyword = match toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>().as_slice() {
            [Tok::Ident(k)] => k.to_ascii_lowercase(),
            _ => return None,
        };
        Some(match keyword.as_str() {
            "initial" => if is_local { cx.local_init.get(name).cloned() } else { cx.inherited_init.get(name).cloned() },
            "inherit" => parent.vars.get(name).or_else(|| parent.local_vars.get(name)).cloned(),
            "unset" | "revert" => if is_local { cx.local_init.get(name).cloned() } else { parent.vars.get(name).cloned() },
            "revert-layer" => below.clone(),
            _ => return None,
        })
    };
    // For each property, the tier that last set it and its value before that tier had its say.
    let mut below: HashMap<Rc<str>, (Tier, bool, Option<Rc<[Tok]>>)> = HashMap::default();
    for (d, tier) in in_order_tiered(matched).filter(|(d, _)| d.0 == Prop::Custom) {
        let Val::Tokens(t) = &d.1 else { continue };
        let name: Rc<str> = Rc::from(t.0.as_str());
        let is_local = cx.local_names.contains(&name);
        let map = if is_local { local.get_or_insert_with(|| (*st.local_vars).clone()) } else { vars.get_or_insert_with(|| (*st.vars).clone()) };
        if below.get(&name).is_none_or(|b| (b.0, b.1) != (tier, d.2)) {
            below.insert(name.clone(), (tier, d.2, map.get(&name).cloned()));
        }
        let value: Option<Rc<[Tok]>> = keyword_value(&t.1, &name, is_local, &below[&name].2).unwrap_or_else(|| Some(Rc::from(t.1.clone())));
        match value {
            Some(v) => {
                map.insert(name.clone(), v);
            }
            None => {
                map.remove(&name);
            }
        }
        declared.push(name);
    }
    if let Some(v) = vars {
        st.vars = Rc::new(v);
    }
    if let Some(v) = local {
        st.local_vars = Rc::new(v);
    }
    // A custom property's own var() references are settled here, on the element that declares it.
    for name in declared {
        let Some(value) = st.vars.get(&name).or_else(|| st.local_vars.get(&name)).cloned() else { continue };
        if !has_var(&value) {
            continue;
        }
        let mut out = Vec::new();
        let scope = scope_of(st);
        let resolved = substitute(&value, &scope, 0, &mut out).map(|_| Rc::<[Tok]>::from(out));
        let is_local = cx.local_names.contains(&name);
        // Variables 1, 3: a keyword that a var() left behind means what it would have if written there.
        let resolved = match &resolved {
            Some(v) => keyword_value(v, &name, is_local, &below.get(&name).and_then(|b| b.2.clone())).unwrap_or_else(|| resolved.clone()),
            None => None,
        };
        let map = if is_local { Rc::make_mut(&mut st.local_vars) } else { Rc::make_mut(&mut st.vars) };
        match resolved {
            Some(v) => {
                map.insert(name, v);
            }
            None => {
                map.remove(&name);
            }
        }
    }
    let scope = scope_of(st);
    let mut out: Vec<(Decl, Tier)> = Vec::with_capacity(matched.len());
    let mut toks = Vec::new();
    let mut parsed = Vec::new();
    for &(d, is_ua) in matched {
        match (d.0, &d.1) {
            (Prop::Custom, _) => {}
            (Prop::Deferred, Val::Tokens(t)) => {
                toks.clear();
                parsed.clear();
                // A declaration that comes to nothing is not as if it had not been written: the property is unset.
                if !(substitute(&t.1, &scope, 0, &mut toks).is_some() && parse_declaration(&t.0, &toks, &mut parsed)) {
                    parsed.clear();
                    parse_declaration(&t.0, &[Tok::Ident("unset".into())], &mut parsed);
                }
                out.extend(parsed.drain(..).map(|(p, v)| ((p, v, d.2), is_ua)));
            }
            _ => out.push((d.clone(), is_ua)),
        }
    }
    out
}

/// Every custom property an element sees: the inherited ones and its own non-inherited ones.
fn scope_of(st: &Style) -> crate::cssx::Vars {
    if st.local_vars.is_empty() {
        return (*st.vars).clone();
    }
    let mut all = (*st.vars).clone();
    all.extend(st.local_vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    all
}

/// The font sizes from `xx-small` to `xxx-large`, and those in `monospace`.
const FONT_WORDS: [(f32, f32); 8] = [(9.0, 9.0), (10.0, 10.0), (13.0, 12.0), (16.0, 13.0), (18.0, 16.0), (24.0, 20.0), (32.0, 26.0), (48.0, 39.0)];

/// Apply an ordered declaration list (normal, then important) to a style.
fn cascade(st: &mut Style, parent: &Style, matched: &[(&Decl, Tier)], cx: &Ctx) {
    if matched.iter().any(|(d, _)| matches!(d.0, Prop::Custom | Prop::Deferred)) {
        let owned = expand(st, parent, matched, cx);
        let refs: Vec<(&Decl, Tier)> = owned.iter().map(|(d, ua)| (d, *ua)).collect();
        return cascade_plain(st, parent, &refs, cx);
    }
    cascade_plain(st, parent, matched, cx)
}

fn cascade_plain(st: &mut Style, parent: &Style, matched: &[(&Decl, Tier)], cx: &Ctx) {
    // Font size first: other lengths may be relative to it. And it hangs on the family. And the colour, which others may take.
    for pass in 0..2 {
        let mut word = None;
        for d in in_order(matched) {
            if matches!(d.0, Prop::FontSize | Prop::FontFamily | Prop::Color) == (pass == 0) {
                if d.0 == Prop::FontSize {
                    word = if let Val::FontSize(FontSize::Word(n)) = d.1 { Some(n) } else { None };
                }
                apply(st, parent, d.0, &d.1, cx);
                // Back to what the browser's own sheet says of the property.
                if d.1 == Val::Revert {
                    for (ua, _) in matched.iter().filter(|(ua, tier)| *tier == UA && !ua.2 && ua.0 == d.0 && ua.1 != Val::Revert) {
                        apply(st, parent, ua.0, &ua.1, cx);
                    }
                }
            }
        }
        if pass == 0 && matched.iter().any(|(d, _)| matches!(d.0, Prop::FontSize | Prop::FontFamily)) {
            // Where nobody asked for so many pixels, text in `monospace` alone is smaller: 13 pixels for 16.
            let even = |s: &Style| matches!(&*s.font_family, [one] if one == "monospace");
            match (word, even(st), even(parent)) {
                (Some(n), true, _) => st.font_size = FONT_WORDS[n as usize % 8].1,
                (None, true, false) if !st.exact_size => st.font_size *= 13.0 / 16.0,
                (None, false, true) if !st.exact_size => st.font_size *= 16.0 / 13.0,
                _ => {}
            }
        }
    }
}

/// A colour of the browser's own sheet as it is on a dark page.
fn in_the_dark(d: &Decl) -> Option<Decl> {
    let Val::Color(Some(c)) = d.1 else { return None };
    let to = match (d.0, c.r, c.g, c.b) {
        (Prop::Color, 0, 0, 0) => Color::WHITE,
        (Prop::Color, 0, 0, 238) => Color::rgb(158, 158, 255),
        (Prop::Color, 85, 26, 139) => Color::rgb(208, 173, 240),
        (Prop::Color, 84, 84, 84) => Color::rgb(170, 170, 170),
        (Prop::BackgroundColor, 255, 255, 255) => Color::rgb(59, 59, 59),
        (Prop::BackgroundColor, 239, 239, 239) => Color::rgb(107, 107, 107),
        (_, 118, 118, 118) => Color::rgb(133, 133, 133),
        (_, 192, 192, 192) => Color::rgb(107, 107, 107),
        _ => return None,
    };
    Some((d.0, Val::Color(Some(Color { a: c.a, ..to })), d.2))
}

/// The style a keyframe's declarations give an element.
fn keyframe(base: &Style, parent: &Style, decls: &[Decl], cx: &Ctx) -> Style {
    let mut st = base.clone();
    let matched: Vec<(&Decl, Tier)> = decls.iter().map(|d| (d, INLINE)).collect();
    cascade(&mut st, parent, &matched, cx);
    st
}

/// The box a rule is for: a slotted element's or a part's own, or a pseudo-element's.
fn shows_as(sel: &Selector) -> PseudoEl {
    match sel.pseudo_el {
        PseudoEl::Slotted | PseudoEl::Part => PseudoEl::None,
        other => other,
    }
}

fn build<'a>(hit: &[&'a Entry<'a>], which: PseudoEl, hints: &'a [Decl], inline: &'a [Decl]) -> Vec<(&'a Decl, Tier)> {
    let mut m: Vec<(&Decl, Tier)> = Vec::new();
    let mut hints_done = false;
    for en in hit.iter().filter(|en| shows_as(en.sel) == which) {
        // The origin, then the layer the other way up: 1 for what is in no layer.
        let (origin, layer) = ((en.key >> 56) as Tier, ((en.key >> 48) & 0xFF) as Tier);
        let tier = if origin == 0 { UA } else { (origin << 9) | (0x100 - layer) };
        if tier != UA && !hints_done {
            hints_done = true;
            m.extend(hints.iter().map(|d| (d, 1)));
        }
        m.extend(en.decls.iter().map(|d| (d, tier)));
    }
    if !hints_done {
        m.extend(hints.iter().map(|d| (d, 1)));
    }
    m.extend(inline.iter().map(|d| (d, INLINE)));
    m
}

#[cfg(test)]
pub fn compute(dom: &Dom, author: &[Rc<Stylesheet>], vw: f32, vh: f32) -> StyleTree {
    Engine::new(author, vw, vh).compute_all(dom, Dom::ROOT)
}

/// What the arguments of the :has() selectors in a set of sheets mention. A change elsewhere in
/// the tree can only alter what such a selector matches if it involves one of these names.
#[derive(Default)]
pub struct HasDeps {
    /// Is there any :has() at all?
    pub any: bool,
    /// Some argument has a part that names nothing, or counts siblings: any element may affect it.
    pub wild: bool,
    /// Some argument is about siblings of the element.
    beside: bool,
    /// Some argument asks whether an element is :empty, which text decides too.
    pub text: bool,
    names: crate::map::HashSet<String>,
}

impl HasDeps {
    fn selector(&mut self, sel: &Selector, inside: bool) {
        for c in &sel.compounds {
            self.compound(c, inside);
        }
    }

    fn compound(&mut self, c: &Compound, inside: bool) {
        if inside {
            if c.tag.is_none() && c.id.is_none() && c.classes.is_empty() && c.attrs.is_empty() {
                self.wild = true;
            }
            self.names.extend(c.tag.iter().chain(&c.exact).cloned());
            // An attribute is known by its whole name, which a selector with a namespace does not say.
            self.wild |= c.attrs.iter().any(|a| a.space != crate::css::Space::No || a.exact.is_some());
            self.names.extend(c.id.iter().map(|i| format!("#{i}")));
            self.names.extend(c.classes.iter().map(|k| format!(".{k}")));
            self.names.extend(c.attrs.iter().map(|a| format!("[{}", a.name.to_ascii_lowercase())));
        }
        for p in &c.pseudos {
            match p {
                Pseudo::Has(list) => {
                    self.any = true;
                    for (comb, s) in list.iter() {
                        self.beside |= matches!(comb, Comb::Next | Comb::Later);
                        self.selector(s, true);
                    }
                }
                Pseudo::Is(list, _) | Pseudo::NotAny(list, _) => {
                    for s in list.iter() {
                        self.selector(s, inside);
                    }
                }
                Pseudo::NthOf(_, _, _, list) => {
                    for s in list.iter() {
                        self.selector(s, true);
                    }
                    self.wild |= inside;
                }
                Pseudo::Not(inner) => self.compound(inner, inside),
                Pseudo::Empty if inside => {
                    self.wild = true;
                    self.text = true;
                }
                Pseudo::FirstChild | Pseudo::LastChild | Pseudo::OnlyChild | Pseudo::FirstOfType | Pseudo::LastOfType | Pseudo::OnlyOfType | Pseudo::Nth(..) if inside => self.wild = true,
                _ => {}
            }
        }
    }

    /// Could a change to an element with this tag, id and classes alter what a :has() matches?
    pub fn element(&self, e: &crate::dom::Element) -> bool {
        // Scripts and metadata come and go without a rule caring, unless one names them.
        let quiet = matches!(e.tag.as_str(), "script" | "meta" | "title" | "noscript" | "template" | "base");
        self.any && ((self.wild && !quiet) || self.names.contains(e.tag.as_str()) || e.id.as_ref().is_some_and(|i| self.names.contains(&format!("#{i}"))) || e.classes.iter().any(|k| self.names.contains(&format!(".{k}"))) || e.attrs.iter().any(|(k, _)| k != "class" && k != "id" && k != "style" && self.names.contains(&format!("[{k}"))))
    }

    /// Could changing this attribute from `old` to `new` alter what a :has() matches?
    pub fn attribute(&self, name: &str, old: &str, new: &str) -> bool {
        // A part that names nothing looks at structure and state, which no other attribute changes.
        if !self.any {
            return false;
        }
        match name {
            "class" => {
                let (a, b): (Vec<&str>, Vec<&str>) = (old.split_ascii_whitespace().collect(), new.split_ascii_whitespace().collect());
                a.iter().filter(|k| !b.contains(k)).chain(b.iter().filter(|k| !a.contains(k))).any(|k| self.names.contains(&format!(".{k}")))
            }
            "id" => self.names.contains(&format!("#{old}")) || self.names.contains(&format!("#{new}")),
            // These drive pseudo-classes (:checked, :disabled, :link and the like) that carry no name.
            "checked" | "disabled" | "required" | "readonly" | "href" | "open" | "selected" | "value" | "type" | "lang" | "min" | "max" | "pattern" => true,
            _ => self.names.contains(&format!("[{name}")),
        }
    }
}

/// The rules of a set of sheets, indexed and ready to style elements: a whole document at once,
/// or one element at a time as a script asks about them.
/// The rules of a document and of the shadow trees in it.
struct Rules {
    index: Index<'static>,
    /// By shadow root.
    scopes: HashMap<NodeId, Rc<Scope>>,
}

impl Rules {
    /// The rules for the tree that `node` is in.
    fn index_for(&self, dom: &Dom, node: NodeId) -> &Index<'static> {
        if self.scopes.is_empty() {
            return &self.index;
        }
        self.scopes.get(&dom.tree_root(node)).map_or(&self.index, |s| &s.index)
    }

    /// The rules that reach an element from other trees: the shadow tree it hosts, those whose
    /// slots show it, and those outside that name the part it is.
    fn from_other_trees<'s>(&'s self, dom: &Dom, node: NodeId, e: &Element, out: &mut Vec<&'s Entry<'static>>) {
        if let Some(scope) = dom.shadow_of(node).and_then(|(root, _)| self.scopes.get(&root)) {
            out.extend(scope.index.host.iter().filter(|en| en.sel.compounds.len() == 1 && matches_compound(dom, node, e, &en.sel.compounds[0])));
        }
        let mut slot = dom.slot_of(node);
        while let Some(s) = slot {
            if let Some(scope) = self.scopes.get(&dom.tree_root(s)) {
                out.extend(scope.index.slotted.iter().filter(|en| {
                    let last = en.sel.compounds.len() - 1;
                    let wanted = en.sel.compounds[last].pseudos.iter().find_map(|p| if let Pseudo::Slotted(l) = p { Some(l) } else { None });
                    wanted.is_some_and(|l| any_matches(dom, node, l)) && matches(dom, s, en.sel, last)
                }));
            }
            slot = dom.slot_of(s);
        }
        let Some(part) = e.attr("part") else { return };
        let mut names: Vec<String> = part.split_ascii_whitespace().map(|p| p.to_string()).collect();
        let mut host = dom.host_of(dom.tree_root(node));
        while let Some(h) = host.filter(|_| !names.is_empty()) {
            out.extend(self.index_for(dom, h).parts.iter().filter(|en| {
                let last = en.sel.compounds.len() - 1;
                let c = &en.sel.compounds[last];
                let Some(at) = c.pseudos.iter().position(|p| matches!(p, Pseudo::Part(_))) else { return false };
                let Pseudo::Part(wanted) = &c.pseudos[at] else { return false };
                let rest = &c.pseudos[at + 1..];
                wanted.iter().all(|w| names.contains(w))
                    && matches(dom, h, en.sel, last)
                    && (rest.is_empty() || matches_compound(dom, node, e, &Compound { pseudos: rest.to_vec(), ..Default::default() }))
            }));
            // A host may pass parts on, under other names: "inner: outer, same".
            let exported = dom.element(h).and_then(|e| e.attr("exportparts")).unwrap_or("");
            names = exported
                .split(',')
                .filter_map(|x| {
                    let (inner, outer) = x.split_once(':').unwrap_or((x, x));
                    names.iter().any(|n| n == inner.trim()).then(|| outer.trim().to_string())
                })
                .collect();
            host = dom.host_of(dom.tree_root(h));
        }
    }
}

pub struct Engine {
    rules: Rules,
    /// Keeps alive what the index points into.
    pub sheets: Vec<Rc<Stylesheet>>,
    cx: Ctx,
    root_style: Rc<Style>,
    sizes: HashMap<NodeId, (f32, f32)>,
    pub viewport: (f32, f32),
    pub has: HasDeps,
    has_log: HasLog,
    /// How far a change to each name a selector mentions can reach (see `reach`).
    names: HashMap<String, u8>,
    /// The parts of selectors that depend on what the user is doing (`:hover`, `:focus`) or on what
    /// is in a form control, less those conditions, with how far a change reaches.
    states: Vec<(Compound, u8)>,
    keyframes: HashMap<String, Rc<crate::anim::Keyframes>>,
    pub clock: crate::anim::Clock,
    /// Such a condition stands inside a `:has()`.
    state_in_has: bool,
    /// The scopes whose names and states are noted above.
    noted: Vec<Rc<Scope>>,
}

/// Does this depend on the state of the page rather than on the document?
fn has_state(p: &Pseudo) -> bool {
    match p {
        Pseudo::Hover | Pseudo::Active | Pseudo::Focus | Pseudo::FocusVisible | Pseudo::FocusWithin | Pseudo::PlaceholderShown
        | Pseudo::Valid | Pseudo::Invalid | Pseudo::InRange | Pseudo::OutOfRange | Pseudo::Checked | Pseudo::Open => true,
        Pseudo::Not(c) => c.pseudos.iter().any(has_state),
        Pseudo::Is(l, _) | Pseudo::NotAny(l, _) => l.iter().any(|s| s.compounds.iter().any(|c| c.pseudos.iter().any(has_state))),
        Pseudo::Has(l) => l.iter().any(|(_, s)| s.compounds.iter().any(|c| c.pseudos.iter().any(has_state))),
        Pseudo::Host(Some(l)) | Pseudo::HostContext(l) => l.iter().any(|s| s.compounds.iter().any(|c| c.pseudos.iter().any(has_state))),
        _ => false,
    }
}

/// A compound without its state conditions: whatever matches the compound matches this.
fn stateless(c: &Compound) -> Compound {
    let mut out = c.clone();
    out.pseudos = c
        .pseudos
        .iter()
        .filter_map(|p| match p {
            Pseudo::Is(l, n) if has_state(p) => Some(Pseudo::Is(
                Rc::new(l.iter().map(|s| Selector { compounds: s.compounds.iter().map(stateless).collect(), ..s.clone() }).collect()),
                *n,
            )),
            Pseudo::Host(_) if has_state(p) => Some(Pseudo::Host(None)),
            _ if has_state(p) => None,
            _ => Some(p.clone()),
        })
        .collect();
    out
}

fn note_states(states: &mut Vec<(Compound, u8)>, in_has: &mut bool, sel: &Selector, outer: u8) {
    let last = sel.compounds.len() - 1;
    for (i, c) in sel.compounds.iter().enumerate() {
        if let Some(at) = c.pseudos.iter().position(|p| matches!(p, Pseudo::Part(_))) {
            // The states of a part are those of the element that carries the name.
            if c.pseudos[at..].iter().any(has_state) {
                states.push((Compound { attrs: vec![crate::css::AttrSel { name: "part".into(), exact: None, space: crate::css::Space::No, op: AttrOp::Exists, value: String::new(), fold: false }], ..Default::default() }, REACH_SELF));
            }
        }
        for p in &c.pseudos {
            if let Pseudo::Slotted(l) = p {
                l.iter().for_each(|s| note_states(states, in_has, s, REACH_SELF));
            }
        }
        if !c.pseudos.iter().any(has_state) {
            continue;
        }
        let through = c.pseudos.iter().any(|p| matches!(p, Pseudo::Slotted(_) | Pseudo::Part(_)));
        let reach = if i == last && !through {
            REACH_SELF
        } else if i < last && matches!(sel.combs[i], Comb::Next | Comb::Later) {
            REACH_SIBLINGS
        } else {
            REACH_UNDER
        }
        .max(outer);
        states.push((stateless(c), reach));
        for p in &c.pseudos {
            match p {
                Pseudo::Is(l, _) | Pseudo::NotAny(l, _) => l.iter().filter(|s| s.compounds.len() > 1).for_each(|s| note_states(states, in_has, s, reach)),
                Pseudo::Has(_) | Pseudo::HostContext(_) if has_state(p) => *in_has = true,
                _ => {}
            }
        }
    }
}

/// A change to a name restyles: only the element that carries it,
const REACH_SELF: u8 = 1;
/// the elements under it too,
const REACH_UNDER: u8 = 2;
/// or its later siblings and what is under them as well.
const REACH_SIBLINGS: u8 = 3;

fn note_selector(names: &mut HashMap<String, u8>, sel: &Selector, outer: u8) {
    let last = sel.compounds.len() - 1;
    for (i, c) in sel.compounds.iter().enumerate() {
        let through = c.pseudos.iter().any(|p| matches!(p, Pseudo::Slotted(_) | Pseudo::Part(_)));
        let reach = if i == last && !through {
            REACH_SELF
        } else if i < last && matches!(sel.combs[i], Comb::Next | Comb::Later) {
            REACH_SIBLINGS
        } else {
            REACH_UNDER
        };
        note_compound(names, c, reach.max(outer));
    }
}

fn note_compound(names: &mut HashMap<String, u8>, c: &Compound, reach: u8) {
    let keys = c.id.iter().map(|i| format!("#{i}")).chain(c.classes.iter().map(|k| format!(".{k}"))).chain(c.attrs.iter().map(|a| format!("[{}", a.name.to_ascii_lowercase())));
    for k in keys {
        let slot = names.entry(k).or_insert(0);
        *slot = (*slot).max(reach);
    }
    for p in &c.pseudos {
        match p {
            Pseudo::Is(list, _) | Pseudo::NotAny(list, _) => list.iter().for_each(|s| note_selector(names, s, reach)),
            Pseudo::Not(inner) => note_compound(names, inner, reach),
            Pseudo::Host(Some(list)) => list.iter().for_each(|s| note_selector(names, s, reach)),
            Pseudo::HostContext(list) => list.iter().for_each(|s| note_selector(names, s, REACH_UNDER)),
            Pseudo::Slotted(list) => list.iter().for_each(|s| note_selector(names, s, REACH_SELF)),
            _ => {}
        }
    }
}

/// The attributes that values are taken from: `attr(data-label)`.
fn note_attrs(names: &mut HashMap<String, u8>, decls: &[Decl]) {
    fn within(names: &mut HashMap<String, u8>, toks: &[Tok], in_attr: bool) {
        for t in toks {
            match t {
                Tok::Ident(n) if in_attr => {
                    names.entry(format!("[{}", n.to_ascii_lowercase())).or_insert(REACH_SELF);
                }
                Tok::Function(f, args) => within(names, args, in_attr || f.eq_ignore_ascii_case("attr")),
                Tok::Paren(l) | Tok::Square(l) | Tok::Curly(l) => within(names, l, in_attr),
                _ => {}
            }
        }
    }
    for d in decls {
        match &d.1 {
            Val::Content(Some(items)) => items.iter().for_each(|i| {
                if let crate::css::ContentItem::Attr(a) = i {
                    names.entry(format!("[{a}")).or_insert(REACH_SELF);
                }
            }),
            Val::Tokens(t) => within(names, &t.1, false),
            _ => {}
        }
    }
}

impl Engine {
    /// Something under `top`, or `top` itself, changed in a way that a `:has()` can see. Gives the
    /// elements for which one comes to something else than it did when they were styled.
    pub fn has_turned(&mut self, dom: &Dom, top: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let log = &mut self.has_log;
        let mut check = |n: NodeId| {
            let Some(of) = log.get_mut(&n) else { return };
            let mut turned = false;
            for (list, was) in of {
                let now = has_match(dom, n, list);
                turned |= now != *was;
                *was = now;
            }
            if turned {
                out.push(n);
            }
        };
        let mut at = Some(top);
        while let Some(n) = at {
            check(n);
            if self.has.beside {
                dom.nodes[n].children.iter().for_each(|&c| check(c));
            }
            at = dom.up(n);
        }
        out
    }

    pub fn new(author: &[Rc<Stylesheet>], vw: f32, vh: f32) -> Engine {
        // The `@media` rules are sorted out here, for this window.
        crate::css::set_media_viewport(vw, vh);
        let mut sheets = vec![UA_SHEET.with(|s| s.clone())];
        sheets.extend(author.iter().cloned());
        let mut index = Index::default();
        let mut has = HasDeps::default();
        let mut names = HashMap::default();
        let mut keyframes = HashMap::default();
        let (mut states, mut state_in_has) = (Vec::new(), false);
        let mut order = 0u64;
        let ranks = layer_ranks(&sheets);
        let mut local_init = crate::cssx::Vars::default();
        let mut inherited_init = crate::cssx::Vars::default();
        let mut local_names = crate::map::HashSet::default();
        for (i, s) in sheets.iter().enumerate() {
            // SAFETY: a sheet is never changed once parsed, it lives on the heap behind its Rc, and
            // the engine holds that Rc for as long as it holds the index.
            let s: &'static Stylesheet = unsafe { &*Rc::as_ptr(s) };
            index.add(s, if i == 0 { 0 } else { 2 }, &mut order, &ranks[i]);
            for sel in s.rules.iter().flat_map(|r| &r.selectors) {
                has.selector(sel, false);
                note_selector(&mut names, sel, 0);
                note_states(&mut states, &mut state_in_has, sel, 0);
            }
            s.rules.iter().for_each(|r| note_attrs(&mut names, &r.decls));
            if i == 0 {
                continue;
            }
            keyframes.extend(s.keyframes.iter().cloned());
            for p in &s.properties {
                if p.inherits {
                    if let Some(v) = &p.initial {
                        inherited_init.insert(p.name.clone(), v.clone());
                    }
                } else {
                    local_names.insert(p.name.clone());
                    if let Some(v) = &p.initial {
                        local_init.insert(p.name.clone(), v.clone());
                    }
                }
            }
        }
        let mut root = Style::initial();
        root.vars = Rc::new(inherited_init.clone());
        let cx = Ctx { root_font: 16.0, vw, vh, local_init: Rc::new(local_init), inherited_init, local_names };
        Engine { rules: Rules { index, scopes: HashMap::default() }, sheets, cx, root_style: Rc::new(root), sizes: CONTAINER_SIZES.with(|c| c.borrow().clone()), viewport: (vw, vh), has, has_log: HasLog::default(), names, states, state_in_has, keyframes, clock: Default::default(), noted: Vec::new() }
    }

    /// Give each shadow tree the sheets it brings.
    pub fn set_scopes(&mut self, scopes: Vec<(NodeId, Vec<Rc<Stylesheet>>)>) {
        self.rules.scopes = scopes.into_iter().map(|(root, sheets)| (root, Scope::of(sheets))).collect();
        for scope in self.rules.scopes.values() {
            if self.noted.iter().any(|s| Rc::ptr_eq(s, scope)) {
                continue;
            }
            for s in &scope.sheets[1..] {
                for sel in s.rules.iter().flat_map(|r| &r.selectors) {
                    self.has.selector(sel, false);
                    note_selector(&mut self.names, sel, 0);
                    note_states(&mut self.states, &mut self.state_in_has, sel, 0);
                }
                s.rules.iter().for_each(|r| note_attrs(&mut self.names, &r.decls));
                for (name, k) in &s.keyframes {
                    self.keyframes.entry(name.clone()).or_insert_with(|| k.clone());
                }
            }
            self.noted.push(scope.clone());
        }
    }

    /// Was the engine built from exactly these sheets?
    pub fn is_for(&self, author: &[Rc<Stylesheet>], vw: f32, vh: f32) -> bool {
        self.viewport == (vw, vh) && CONTAINER_SIZES.with(|c| *c.borrow() == self.sizes) && self.sheets.len() == author.len() + 1 && self.sheets[1..].iter().zip(author).all(|(a, b)| Rc::ptr_eq(a, b))
    }

    /// How far changing an attribute from `old` to `new` reaches: 0 if no style or box can hang
    /// on it, 1 for the element alone,
    /// 2 for what is under it too, 3 for its later siblings as well.
    pub fn reach(&self, name: &str, old: &str, new: &str) -> u8 {
        let of = |key: String| self.names.get(&key).copied().unwrap_or(REACH_SELF);
        match name {
            "style" => REACH_SELF,
            "class" => {
                let (a, b): (Vec<&str>, Vec<&str>) = (old.split_ascii_whitespace().collect(), new.split_ascii_whitespace().collect());
                a.iter().filter(|k| !b.contains(k)).chain(b.iter().filter(|k| !a.contains(k))).map(|k| of(format!(".{k}"))).max().unwrap_or(REACH_SELF)
            }
            "id" => of(format!("#{old}")).max(of(format!("#{new}"))),
            // These drive pseudo-classes that carry no name, wherever in a selector they stand.
            "checked" | "disabled" | "required" | "readonly" | "href" | "open" | "selected" | "value" | "type" | "lang" | "dir" | "min" | "max" | "pattern" => REACH_SIBLINGS,
            // Notes for scripts and for assistive technology.
            _ if name.starts_with("data-") || name.starts_with("aria-") || name.starts_with("on") || matches!(name, "role" | "rel" | "target" | "itemprop") => self.names.get(&format!("[{name}")).copied().unwrap_or(0),
            _ => of(format!("[{name}")),
        }
    }

    /// Style `node` again after a change that reaches no further than itself. What is under it
    /// keeps its styles unless something they inherit came out different.
    pub fn restyle(&mut self, dom: &Dom, tree: &mut StyleTree, node: NodeId) {
        let Some(old) = tree.styles.get_mut(node).and_then(|s| s.take()) else {
            // Never styled, so neither is anything under it.
            return;
        };
        tree.explicit.remove(&node);
        tree.before.remove(&node);
        tree.after.remove(&node);
        self.style_node(dom, tree, node, None);
        let Some(new) = tree.styles[node].clone() else { return };
        if *old == *new {
            return;
        }
        let hidden = |s: &Style| s.display == Display::None;
        if hidden(&old) != hidden(&new) || old.container_type != new.container_type || old.container_name != new.container_name || Style::inherit(&old) != Style::inherit(&new) {
            tree.forget(dom, node, false);
            return;
        }
        // Only children that ask to inherit what is not inherited can tell the difference.
        let mut below = dom.nodes[node].children.clone();
        if dom.has_shadows() {
            below.extend(dom.shown(node).iter());
        }
        for c in below {
            if tree.explicit.contains(&c) {
                self.restyle(dom, tree, c);
            }
        }
    }

    /// The user pointed at, pressed, focused or filled in these elements (or stopped). Style again
    /// what that can change, and say whether anything was.
    pub fn state_changed(&mut self, dom: &Dom, tree: &mut StyleTree, nodes: &[NodeId]) -> bool {
        if self.state_in_has && !nodes.is_empty() {
            *tree = self.compute_all(dom, Dom::ROOT);
            return true;
        }
        let mut any = false;
        for &n in nodes {
            let Some(e) = dom.element(n) else { continue };
            let reach = self.states.iter().filter(|(c, _)| matches_compound(dom, n, e, c)).map(|(_, r)| *r).max();
            match reach {
                None => continue,
                Some(REACH_SELF) => {
                    let old = tree.styles.get(n).cloned().flatten();
                    let pseudos = |tree: &StyleTree| (tree.before.get(&n).cloned(), tree.after.get(&n).cloned(), MORE.map(|which| tree.more.get(&(n, which)).cloned()));
                    let were = pseudos(tree);
                    self.restyle(dom, tree, n);
                    any |= old != tree.styles.get(n).cloned().flatten() || were != pseudos(tree);
                }
                Some(r) => {
                    let top = if r == REACH_UNDER { n } else { outer_element(dom, n).unwrap_or(n) };
                    tree.forget(dom, top, true);
                    any = true;
                }
            }
        }
        if any {
            self.fill(dom, tree, Dom::ROOT);
        }
        any
    }

    pub fn empty_tree(dom: &Dom) -> StyleTree {
        StyleTree { styles: (0..dom.nodes.len()).map(|_| None).collect(), before: HashMap::default(), after: HashMap::default(), more: HashMap::default(), explicit: Default::default(), said: HashMap::default(), said_cx: None }
    }

    /// Style one element, whose parent is already styled. `ancestors`, when given, is the set of
    /// names on the elements above it, which rules out most selectors without walking the tree.
    fn style_node(&mut self, dom: &Dom, tree: &mut StyleTree, node: NodeId, ancestors: Option<&Ancestors>) {
        if !self.has.any {
            return self.style_one(dom, tree, node, ancestors);
        }
        HAS_LOG.set(Some(std::mem::take(&mut self.has_log)));
        self.style_one(dom, tree, node, ancestors);
        self.has_log = HAS_LOG.take().unwrap_or_default();
    }

    fn style_one(&mut self, dom: &Dom, tree: &mut StyleTree, node: NodeId, ancestors: Option<&Ancestors>) {
        let Some(e) = dom.element(node) else { return };
        if tree.styles.len() < dom.nodes.len() {
            tree.styles.resize(dom.nodes.len(), None);
        }
        let parent_el = dom.shown_in(node);
        let parent: Rc<Style> = parent_el.and_then(|p| tree.styles[p].clone()).unwrap_or_else(|| self.root_style.clone());
        let hidden = parent_el.is_some() && parent.display == Display::None;
        // What is said of an SVG element is kept even so: it may be drawn elsewhere.
        let svg = e.ns.as_deref() == Some(crate::html::SVG_NS);
        if hidden && !svg {
            // Nothing under display:none generates boxes.
            self.clock.forget(node);
            tree.styles[node] = Some(parent.clone());
            return;
        }

        let index = self.rules.index_for(dom, node);
        let mut cands: Vec<&Entry> = Vec::new();
        if let Some(id) = &e.id {
            if let Some(v) = index.by_id.get(id.as_str()) {
                cands.extend(v);
            }
        }
        for c in &e.classes {
            if let Some(v) = index.by_class.get(c.as_str()) {
                cands.extend(v);
            }
        }
        if let Some(v) = index.by_tag.get(e.tag.as_str()) {
            cands.extend(v);
        }
        cands.extend(&index.universal);
        let mut hit: Vec<&Entry> = cands
            .into_iter()
            .filter(|en| ancestors.is_none_or(|a| a.may_have(en.need)))
            .filter(|en| matches(dom, node, en.sel, en.sel.compounds.len() - 1))
            .filter(|en| en.container.is_none_or(|qs| containers_match(dom, tree, node, qs, &self.sizes)))
            .collect();
        if dom.has_shadows() {
            let own = hit.len();
            self.rules.from_other_trees(dom, node, e, &mut hit);
            let mut i = own;
            while i < hit.len() {
                if hit[i].container.is_none_or(|qs| containers_match(dom, tree, node, qs, &self.sizes)) {
                    i += 1;
                } else {
                    hit.remove(i);
                }
            }
        }
        hit.sort_by_key(|en| en.key);
        hit.dedup_by_key(|en| (en.key, Rc::as_ptr(en.decls)));

        let mut hint_decls: Vec<Decl> = Vec::new();
        hints(dom, node, e, &mut hint_decls);
        let inline_decls = e.attr("style").map(|s| parse_declarations(&tokenize(s))).unwrap_or_default();

        let matched = build(&hit, PseudoEl::None, &hint_decls, &inline_decls);
        if svg {
            tree.say(node, &matched, &self.cx);
        }
        if hidden {
            self.clock.forget(node);
            tree.styles[node] = Some(parent.clone());
            return;
        }
        if matched.iter().any(|(d, _)| matches!(d.1, Val::Inherit)) {
            tree.explicit.insert(node);
        }
        let mut st = Style::inherit(&parent);
        // Controls start with a font of their own (the rest of it is in the sheet above): this is quicker than nine rules.
        if matches!(e.tag.as_str(), "input" | "button" | "select" | "textarea") {
            st.look = PLAIN_LOOK.with(|l| l.clone());
        }
        st.local_vars = self.cx.local_init.clone();
        cascade(&mut st, &parent, &matched, &self.cx);
        let is_root = parent_el.is_none();
        // Dark pages are few, so they are styled twice where that says something else of the colours.
        if st.dark() && (is_root || matches!(e.tag.as_str(), "input" | "button" | "select" | "textarea" | "a" | "fieldset")) {
            let dark: Vec<Option<Decl>> = matched.iter().map(|(d, t)| if *t == UA { in_the_dark(d) } else { None }).collect();
            let all: Vec<(&Decl, Tier)> = matched.iter().zip(&dark).map(|(m, dark)| (dark.as_ref().unwrap_or(m.0), m.1)).collect();
            let mut again = Style::inherit(&parent);
            (again.look, again.local_vars) = (st.look.clone(), self.cx.local_init.clone());
            if is_root {
                again.color = Color::WHITE;
            }
            cascade(&mut again, &parent, &all, &self.cx);
            st = again;
        }
        finish(&mut st, &parent, is_root);
        if is_root {
            self.cx.root_font = st.font_size;
        }
        let scripted = dom.animations.get(&node).map_or(&[][..], |l| l);
        let mut st = if st.anim.any() || !scripted.is_empty() || self.clock.knows(node, 0) {
            let frame = |base: &Style, decls: &[Decl]| keyframe(base, &parent, decls, &self.cx);
            let mut st = self.clock.show(node, 0, Rc::new(st), &self.keyframes, scripted, &frame);
            // What moves may be its lines, or the colour they have.
            if st.text_decoration != 0 {
                decorate(Rc::make_mut(&mut st), &parent);
            }
            st
        } else {
            Rc::new(st)
        };

        tree.before.remove(&node);
        tree.after.remove(&node);
        if st.display != Display::None {
            for which in [PseudoEl::Before, PseudoEl::After] {
                if hit.iter().any(|en| en.sel.pseudo_el == which) {
                    let m = build(&hit, which, &[], &[]);
                    let mut ps = Style::inherit(&st);
                    ps.local_vars = self.cx.local_init.clone();
                    cascade(&mut ps, &st, &m, &self.cx);
                    finish(&mut ps, &st, false);
                    if ps.content.is_some() && ps.display != Display::None {
                        let nth = if which == PseudoEl::Before { 1 } else { 2 };
                        let shown = (ps.anim.any() || self.clock.knows(node, nth)).then(|| {
                            let frame = |base: &Style, decls: &[Decl]| keyframe(base, &st, decls, &self.cx);
                            self.clock.show(node, nth, Rc::new(ps.clone()), &self.keyframes, &[], &frame)
                        });
                        let map = if which == PseudoEl::Before { &mut tree.before } else { &mut tree.after };
                        let ps = shown.unwrap_or_else(|| Rc::new(ps));
                        map.insert(node, ps);
                    }
                }
            }
        }
        for which in MORE {
            tree.more.remove(&(node, which));
            let wanted = match which {
                PseudoEl::Marker => st.display == Display::ListItem,
                // Only containers of blocks and lines have a first line.
                PseudoEl::FirstLetter | PseudoEl::FirstLine => matches!(st.display, Display::Block | Display::ListItem | Display::InlineBlock | Display::TableCell),
                _ => st.display != Display::None,
            };
            if wanted && hit.iter().any(|en| en.sel.pseudo_el == which) {
                let m = build(&hit, which, &[], &[]);
                let mut ps = Style::inherit(&st);
                ps.local_vars = self.cx.local_init.clone();
                cascade(&mut ps, &st, &m, &self.cx);
                finish(&mut ps, &st, false);
                tree.more.insert((node, which), Rc::new(ps));
            }
        }
        // CSS Pseudo 4, 3.6: what is not said of the selection here is as in the parent.
        if hit.iter().any(|en| en.sel.pseudo_el == PseudoEl::Selection) {
            let m = build(&hit, PseudoEl::Selection, &[], &[]);
            // Colours that nobody would ask for, to see which were.
            const NONE: Color = Color { r: 1, g: 2, b: 3, a: 0 };
            let mut ps = Style::inherit(&st);
            ps.local_vars = self.cx.local_init.clone();
            (ps.color, ps.background_color, ps.text_decoration, ps.text_shadow) = (NONE, NONE, 0x80, Default::default());
            cascade(&mut ps, &st, &m, &self.cx);
            let old = st.selection.as_deref().cloned().unwrap_or_default();
            let new = Selected {
                color: Some(ps.color).filter(|c| *c != NONE).or(old.color),
                background: Some(ps.background_color).filter(|c| *c != NONE).or(old.background),
                decoration: Some((ps.text_decoration, ps.tint(Prop::DecorationColor))).filter(|d| d.0 != 0x80).or(old.decoration),
                shadow: Some(ps.text_shadow).filter(|s| !s.is_empty()).or(old.shadow),
            };
            Rc::make_mut(&mut st).selection = Some(Rc::new(new));
        }
        tree.styles[node] = Some(st);
    }

    /// Move the animations on to `now` (milliseconds) and style again what they change.
    pub fn tick(&mut self, dom: &Dom, tree: &mut StyleTree, now: f64) {
        self.clock.now = now;
        let moving = std::mem::take(&mut self.clock.moving);
        let mut some = false;
        for n in moving {
            if n < dom.nodes.len() && dom.element(n).is_some() {
                self.restyle(dom, tree, n);
                some = true;
            }
        }
        if some {
            self.fill(dom, tree, Dom::ROOT);
        }
    }

    /// Style a whole document.
    pub fn compute_all(&mut self, dom: &Dom, doc_root: NodeId) -> StyleTree {
        let mut tree = Engine::empty_tree(dom);
        self.fill(dom, &mut tree, doc_root);
        tree
    }

    /// Style every element under `top` that has no style yet (the root of a document, or an element).
    pub fn fill(&mut self, dom: &Dom, tree: &mut StyleTree, top: NodeId) {
        let trace = std::env::var("BROWSER_TRACE").is_ok_and(|v| v == "2");
        let started = std::time::Instant::now();
        // Document order guarantees parents are styled before children. A node is seen twice: to be
        // styled, and again (marked) when its subtree is done, to leave the set of ancestors.
        const LEAVE: usize = 1 << (usize::BITS - 1);
        let mut ancestors = Ancestors::new();
        // Selectors may look past the root of a frame's document, where the set knows nothing.
        let filter = top == Dom::ROOT;
        let mut stack: Vec<NodeId> = dom.nodes[top].children.iter().rev().copied().collect();
        while let Some(node) = stack.pop() {
            if node & LEAVE != 0 {
                if let Some(e) = dom.element(node & !LEAVE) {
                    ancestors.change(e, false);
                }
                continue;
            }
            let Some(e) = dom.element(node) else { continue };
            if tree.styles.get(node).is_none_or(|s| s.is_none()) {
                self.style_node(dom, tree, node, filter.then_some(&ancestors));
            }
            let shadow = dom.shadow_of(node);
            if filter && (shadow.is_some() || !dom.nodes[node].children.is_empty()) {
                ancestors.change(e, true);
                stack.push(node | LEAVE);
            }
            stack.extend(dom.nodes[node].children.iter().rev().copied());
            // The shadow tree goes first: the children of the host inherit from its slots.
            if let Some((root, _)) = shadow {
                stack.extend(dom.nodes[root].children.iter().rev().copied());
            }
        }
        if trace {
            eprintln!("[trace] style: {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Make sure `node` has a style, styling only it and the elements above it.
    pub fn ensure(&mut self, dom: &Dom, tree: &mut StyleTree, node: NodeId) {
        let mut chain = Vec::new();
        let mut at = Some(node);
        while let Some(n) = at {
            if dom.element(n).is_none() || tree.styles.get(n).is_some_and(|s| s.is_some()) {
                break;
            }
            chain.push(n);
            at = dom.shown_in(n);
        }
        for n in chain.into_iter().rev() {
            self.style_node(dom, tree, n, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "<!DOCTYPE html><html id=h><body id=body><div id=a class='x y' title='Hello World' lang=en data-k='a-b'><p id=p1 class=x>one</p><p id=p2>two <span id=s1 class=y>s</span><em id=e1></em></p><span id=s2></span><p id=p3 class='x z'></p></div>\
        <ul id=u><li id=l1></li><li id=l2 class=x></li><li id=l3></li><li id=l4></li><li id=l5></li></ul><input id=i1 type=checkbox checked><input id=i2 disabled><input id=i3 required value=''><a id=k1 href='https://example.com/x.pdf'></a><a id=k2></a></body></html>";

    fn styles(css: &str, html: &str) -> (Dom, StyleTree) {
        let dom = crate::html::parse(html);
        let sheet = Rc::new(crate::css::parse_stylesheet(css));
        let tree = compute(&dom, &[sheet], 800.0, 600.0);
        (dom, tree)
    }

    /// The ids of the elements of the sample document that a selector picks, in document order.
    fn picks(sel: &str) -> String {
        let (dom, tree) = styles(&format!("{sel} {{ background-color: #010203 }}"), DOC);
        let hit = |n: NodeId| tree.styles.get(n).cloned().flatten().is_some_and(|s| (s.background_color.r, s.background_color.g, s.background_color.b) == (1, 2, 3));
        dom.descendants(Dom::ROOT).into_iter().filter(|&n| hit(n)).filter_map(|n| dom.element(n).and_then(|e| e.id.clone())).collect::<Vec<_>>().join(" ")
    }

    /// The style of the element with the id `t`.
    fn of(css: &str, html: &str) -> Rc<Style> {
        let (dom, tree) = styles(css, &format!("<!DOCTYPE html>{html}"));
        let n = dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some("t"))).expect("no element t");
        tree.styles[n].clone().expect("t has no style")
    }

    /// Which of the numbered rules won: the red of the background of `t`.
    fn won(css: &str, html: &str) -> u8 {
        of(&css.replace("{1}", "{background-color:#010000}").replace("{2}", "{background-color:#020000}").replace("{3}", "{background-color:#030000}").replace("{1!}", "{background-color:#010000 !important}").replace("{2!}", "{background-color:#020000 !important}"), html).background_color.r
    }

    const ALL: &str = "h body a p1 p2 s1 e1 s2 p3 u l1 l2 l3 l4 l5 i1 i2 i3 k1 k2";

    #[test]
    fn simple_selectors_pick_by_name_class_and_id() {
        assert_eq!(picks("*"), ALL);
        assert_eq!((picks("p"), picks("P"), picks("em"), picks("section")), ("p1 p2 p3".into(), "p1 p2 p3".into(), "e1".into(), String::new()));
        assert_eq!((picks(".x"), picks(".x.y"), picks(".y.x"), picks(".X"), picks("p.x"), picks(".z.x")), ("a p1 p3 l2".into(), "a".into(), "a".into(), String::new(), "p1 p3".into(), "p3".into()));
        assert_eq!((picks("#p2"), picks("p#p2"), picks("span#p2"), picks("#P2"), picks("#p2.x"), picks("*#p2")), ("p2".into(), "p2".into(), String::new(), String::new(), String::new(), "p2".into()));
        // Several selectors: any of them.
        assert_eq!((picks("em, #u, .z"), picks("p,em"), picks(" p , em ")), ("e1 p3 u".into(), "p1 p2 e1 p3".into(), "p1 p2 e1 p3".into()));
        // Escapes stand for the characters they name.
        assert_eq!((picks("#\\70 1"), picks(".\\78"), picks("#p\\31")), ("p1".into(), "a p1 p3 l2".into(), "p1".into()));
        // A list with a mistake in it picks nothing at all, unless it is a forgiving one.
        assert_eq!((picks("p, :no-such-thing"), picks("p, "), picks("p >"), picks("p..x"), picks("> p"), picks("p, 5")), Default::default());
        assert_eq!((picks(":is(p, :no-such-thing)"), picks(":where(em, 5)")), ("p1 p2 p3".into(), "e1".into()));
        // What picks a part of an element does not pick the element.
        assert_eq!((picks("p::before"), picks("p::first-line")), Default::default());
    }

    #[test]
    fn combinators_relate_elements() {
        assert_eq!((picks("div p"), picks("div span"), picks("div > span"), picks("body span"), picks("body > span")), ("p1 p2 p3".into(), "s1 s2".into(), "s2".into(), "s1 s2".into(), String::new()));
        assert_eq!((picks("p + span"), picks("p + p"), picks("p ~ p"), picks("#p1 ~ *"), picks("#p3 ~ *"), picks("span ~ p")), ("s2".into(), "p2".into(), "p2 p3".into(), "p2 s2 p3".into(), String::new(), "p3".into()));
        assert_eq!((picks("div > p > span"), picks("body > div > p em"), picks("ul li + li + li"), picks("html > body > ul > li ~ .x ~ li"), picks("div>p+p>em"), picks("div   >   p")), ("s1".into(), "e1".into(), "l3 l4 l5".into(), "l3 l4 l5".into(), "e1".into(), "p1 p2 p3".into()));
        // The one picked is the last in the chain, whatever the rest need to look at.
        assert_eq!((picks(".x p"), picks(".x .x"), picks(".y .y"), picks("* * * * *"), picks("p *")), ("p1 p2 p3".into(), "p1 p3".into(), "s1".into(), "s1 e1".into(), "s1 e1".into()));
    }

    #[test]
    fn attribute_selectors_compare_values() {
        let a = String::from("a");
        assert_eq!((picks("[title]"), picks("[TITLE]"), picks("[title='Hello World']"), picks("[title=\"Hello World\"]"), picks("div[title]"), picks("p[title]")), (a.clone(), a.clone(), a.clone(), a.clone(), a.clone(), String::new()));
        // One word of a list, a beginning, an end, a part.
        assert_eq!((picks("[title~=World]"), picks("[title~=Hello]"), picks("[title~='Hello World']"), picks("[title~=Wor]"), picks("[class~=y]")), (a.clone(), a.clone(), String::new(), String::new(), "a s1".into()));
        assert_eq!((picks("[title^=Hell]"), picks("[title$=rld]"), picks("[title*='o W']"), picks("[title^=World]"), picks("[title$=Hello]"), picks("[title*=xyz]")), (a.clone(), a.clone(), a.clone(), String::new(), String::new(), String::new()));
        // The empty text is the beginning, end and part of nothing.
        assert_eq!((picks("[title^='']"), picks("[title$='']"), picks("[title*='']"), picks("[title~='']")), Default::default());
        // The whole value, or the value up to a hyphen.
        assert_eq!((picks("[lang|=en]"), picks("[data-k|=a]"), picks("[data-k|=b]"), picks("[data-k|='a-b']"), picks("[data-k|='a-']")), (a.clone(), a.clone(), String::new(), a.clone(), String::new()));
        // Values are compared exactly unless told not to mind the case.
        assert_eq!((picks("[title='hello world']"), picks("[title='Hello World' s]"), picks("[title='Hello World' x]")), (String::new(), a.clone(), String::new()));
        assert_eq!((picks("[class='x y']"), picks("[class=x]"), picks("a[href$='.pdf']"), picks("a[href]"), picks("a:not([href])"), picks("[value]"), picks("[value='']"), picks("[disabled]")), (a.clone(), "p1 l2".into(), "k1".into(), "k1".into(), "k2".into(), "i3".into(), "i3".into(), "i2".into()));
        assert_eq!((picks("[title=Hello World]"), picks("[=x]"), picks("[title=]"), picks("[1a]")), Default::default());
    }

    #[test]
    fn positions_among_siblings() {
        assert_eq!((picks("li:first-child"), picks("li:last-child"), picks("li:only-child"), picks("span:first-child"), picks("em:last-child"), picks("p:last-child")), ("l1".into(), "l5".into(), String::new(), "s1".into(), "e1".into(), "p3".into()));
        assert_eq!((picks("p:first-of-type"), picks("p:last-of-type"), picks("span:only-of-type"), picks("em:only-of-type"), picks("p:only-of-type"), picks("div :first-of-type")), ("p1".into(), "p3".into(), "s1 s2".into(), "e1".into(), String::new(), "p1 s1 e1 s2".into()));
        assert_eq!((picks("p:nth-child(2)"), picks("p:nth-child(3)"), picks("p:nth-child(4)"), picks("p:nth-of-type(3)"), picks("p:nth-last-of-type(1)"), picks("span:nth-last-child(2)")), ("p2".into(), String::new(), "p3".into(), "p3".into(), "p3".into(), "s1 s2".into()));
        let li = |n: &str| picks(&format!("li:nth-child({n})"));
        assert_eq!((li("odd"), li("even"), li("2n+1"), li("2n"), li("ODD"), li("2N+1")), ("l1 l3 l5".into(), "l2 l4".into(), "l1 l3 l5".into(), "l2 l4".into(), "l1 l3 l5".into(), "l1 l3 l5".into()));
        assert_eq!((li("-n+2"), li("n+4"), li("3n"), li("3n-1"), li("+3"), li("n"), li("-n"), li("0"), li("0n+2"), li("-2n+5")), ("l1 l2".into(), "l4 l5".into(), "l3".into(), "l2 l5".into(), "l3".into(), "l1 l2 l3 l4 l5".into(), String::new(), String::new(), "l2".into(), "l1 l3 l5".into()));
        assert_eq!((li(" 2n + 1 "), li("2n- 1"), li("+n+4"), li("n + 4")), ("l1 l3 l5".into(), "l1 l3 l5".into(), "l4 l5".into(), "l4 l5".into()));
        // Not numbers of this kind: the whole rule is dropped.
        assert_eq!((li("n+"), li("1.5"), li("")), Default::default());
        assert_eq!((picks("li:nth-last-child(2)"), picks("li:nth-last-child(-n+2)"), picks("li:nth-last-child(odd)")), ("l4".into(), "l4 l5".into(), "l1 l3 l5".into()));
        assert_eq!((picks(":root"), picks("div:root"), picks(":root > body"), picks(":empty"), picks("p:empty"), picks("ul:empty")), ("h".into(), String::new(), "body".into(), "e1 s2 p3 l1 l2 l3 l4 l5 i1 i2 i3 k1 k2".into(), "p3".into(), String::new()));
    }

    #[test]
    fn selectors_inside_selectors() {
        assert_eq!((picks("p:not(.x)"), picks("p:not(.x, #p2)"), picks("p:not(:first-child):not(:last-child)"), picks(":not(p, span, li, input, a, em, head)"), picks("p:not(*)"), picks(":not(:not(em))")), ("p2".into(), String::new(), "p2".into(), "h body a u".into(), String::new(), "e1".into()));
        assert_eq!((picks(":is(p, span).x"), picks(":is(ul, div) > :is(.x, .y)"), picks(":where(.x)"), picks(":is(div p, ul li):first-child"), picks(":is()"), picks("p:is(.x):is(.z)")), ("p1 p3".into(), "p1 p3 l2".into(), "a p1 p3 l2".into(), "p1 l1".into(), String::new(), "p3".into()));
        // :has looks down and forward from the element.
        assert_eq!((picks("div:has(> span)"), picks("p:has(em)"), picks("p:has(> em)"), picks("div:has(em)"), picks("div:has(> em)"), picks("p:has(+ span)"), picks("p:has(~ span)"), picks("li:has(+ .x)"), picks(":has(> .z)")), ("a".into(), "p2".into(), "p2".into(), "a".into(), String::new(), "p2".into(), "p1 p2".into(), "l1".into(), "a".into()));
        assert_eq!((picks("ul:not(:has(p))"), picks("div:has(.y, .nothing)"), picks("p:has(span):has(em)"), picks("p:has(span + em)"), picks("p:has(em + span)"), picks("body:has(#p1):has(#l5) em")), ("u".into(), "a".into(), "p2".into(), "p2".into(), String::new(), "e1".into()));
        assert_eq!((picks(":checked"), picks(":disabled"), picks("input:enabled"), picks(":required"), picks("input:optional"), picks(":any-link"), picks("a:not(:any-link)")), ("i1".into(), "i2".into(), "i1 i3".into(), "i3".into(), "i1 i2".into(), "k1".into(), "k2".into()));
        assert_eq!((picks(":lang(en)"), picks(":lang(fr)"), picks("p:lang(en)"), picks(":lang(EN)")), ("a p1 p2 s1 e1 s2 p3".into(), String::new(), "p1 p2 p3".into(), "a p1 p2 s1 e1 s2 p3".into()));
    }

    #[test]
    fn the_more_specific_rule_wins() {
        let t = "<div id=t class=c>";
        // Ids over classes over names, wherever they stand in the sheet.
        assert_eq!((won("#t{1} .c{2} div{3}", t), won("div{3} .c{2} #t{1}", t), won(".c{2} div{3}", t), won("div{3} .c{2}", t)), (1, 1, 2, 2));
        // Many of a lesser kind never add up to one of a greater.
        assert_eq!(won("#t{1} div.c.c.c.c.c.c.c.c.c.c.c.c{2}", t), 1);
        assert_eq!(won(".c{1} html body div{2}", &format!("<html><body>{t}")), 1);
        // Equal: the later wins; more of the same kind: the more wins.
        assert_eq!((won("div{1} div{2}", t), won(".c.c{1} .c{2}", t), won("body div{1} div{2}", t), won("div.c{1} .c{2}", t), won("[class]{1} div{2}", t), won("div:first-child{1} div{2}", t)), (2, 1, 1, 1, 1, 1));
        // The universal selector and combinators count for nothing.
        assert_eq!((won("div{1} *{2}", t), won("div{1} * > *{2}", t), won("body > div{1} body div{2}", t)), (1, 1, 2));
        // :where counts for nothing, :is and :not for their most specific argument, even one that did not match.
        assert_eq!((won(":where(#t){1} div{2}", t), won(":is(#nope, div){1} .c{2}", t), won("div:not(#nope){1} div.c.c{2}", t), won(":is(div){1} .c{2}", t), won("div:has(#nope, p){1} .c{2}", "<div id=t class=c><p>")), (2, 1, 1, 2, 1));
        // Of a list, each selector is weighed by itself.
        assert_eq!(won("#nope, div{1} .c{2}", t), 2);
        // Marked important, a declaration beats all that are not; among the important, the usual order holds.
        assert_eq!((won("div{2!} #t{1}", t), won("#t{1!} div{2!}", t), won("div{1!} div{2!}", t), won("div{background-color:#020000!important} #t{1}", t), won("div{background-color:#020000 ! important} #t{1}", t)), (2, 1, 2, 2, 2));
        // The style attribute beats the sheet, but not what the sheet marks important.
        let inline = "<div id=t class=c style='background-color:#030000'>";
        assert_eq!((won("#t{1}", inline), won("div{2!}", inline), won("div{2!}", "<div id=t style='background-color:#030000 !important'>")), (3, 2, 3));
        // A declaration that cannot be understood does not unseat the one before it.
        assert_eq!((won("div{background-color:#010000;background-color:nonsense}", t), won("div{1} div{background-color:12px}", t), won("div{1} div{backgroundcolor:#020000}", t), won("div{1} div{background-color:#020000 !imported}", t)), (1, 1, 1, 1));
        // Nor does a rule that cannot be understood spoil those around it.
        assert_eq!((won("div{1} div:nonsense{2} ", t), won("div{1} }}} div{2}", t), won("div{1} @nonsense { div{2} } ", t), won("@nonsense; div{1}", t), won("div{1} <!-- div{2} -->", t)), (1, 1, 1, 1, 2));
    }

    #[test]
    fn layers_are_weighed_before_specificity() {
        let t = "<div id=t class=c>";
        // What is in no layer beats what is in one; of layers, the later beats the earlier.
        assert_eq!((won("@layer a { #t{1} } div{2}", t), won("div{2} @layer a { #t{1} }", t), won("@layer a { #t{1} } @layer b { div{2} }", t), won("@layer b { div{2} } @layer a { #t{1} }", t)), (2, 2, 2, 1));
        // The order is that in which the names were first met.
        assert_eq!((won("@layer b, a; @layer a { div{1} } @layer b { #t{2} }", t), won("@layer a { div{1} } @layer b { #t{2} } @layer a { #t{3} }", t)), (1, 2));
        // Layers inside layers: what is straight in the outer one beats what is in its inner ones.
        assert_eq!((won("@layer a.b { #t{1} } @layer a { div{2} }", t), won("@layer a { @layer b { #t{1} } } @layer c { div{2} }", t)), (2, 2));
        // A layer without a name is one by itself.
        assert_eq!(won("@layer { #t{1} } @layer { div{2} }", t), 2);
        // What is marked important beats what is not, layers or no.
        assert_eq!(won("@layer a { div{1!} } #t{2}", t), 1);
    }

    #[test]
    fn rules_apply_only_where_their_conditions_hold() {
        let t = "<div id=t>";
        /// Those that should hold and do not, and those that should not and do.
        #[track_caller]
        fn check(holds: &dyn Fn(&str) -> bool, yes: &[&str], no: &[&str]) {
            let wrong: Vec<String> = yes.iter().filter(|q| !holds(q)).map(|q| format!("false: {q}")).chain(no.iter().filter(|q| holds(q)).map(|q| format!("true: {q}"))).collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }
        // The window of these tests is 800 by 600.
        let media = |q: &str| won(&format!("div{{1}} @media {q} {{ div{{2}} }}"), t) == 2;
        check(&media, &["(min-width: 500px)", "(max-width: 800px)", "(min-width: 800px)", "(width: 800px)", "(height: 600px)"], &[]);
        check(&media, &[], &["(max-width: 500px)", "(min-width: 801px)", "(width: 801px)", "(min-height: 601px)"]);
        check(&media, &["screen", "all", "screen and (min-width: 100px)", "only screen", "SCREEN", "not print", "(min-width: 50em)"], &[]);
        check(&media, &[], &["print", "not screen", "screen and (max-width: 100px)", "speech", "not all", "(min-width: 51em)"]);
        check(&media, &["print, screen", "(max-width: 1px), (min-width: 1px)"], &["print, (max-width: 1px)"]);
        check(&media, &["(orientation: landscape)", "(min-aspect-ratio: 4/3)", "(aspect-ratio: 4/3)"], &["(orientation: portrait)", "(min-aspect-ratio: 16/9)"]);
        // Comparisons written out, and the words that join conditions.
        check(&media, &["(width >= 500px)", "(width <= 800px)", "(400px < width < 900px)", "(900px > width >= 800px)", "(width = 800px)"], &["(width < 800px)", "(width > 800px)", "(400px < width < 800px)"]);
        check(&media, &["(min-width: 1px) and (max-width: 900px)", "(max-width: 9px) or (min-width: 1px)", "not (max-width: 9px)", "((min-width: 1px))", "(not (max-width: 9px)) and (min-width: 1px)"], &["(min-width: 1px) and (max-width: 9px)", "not (min-width: 9px)"]);
        // A feature by itself asks whether it is other than nothing.
        check(&media, &["(width)", "(color)"], &["(monochrome)"]);
        // A query that cannot be understood is false, alone or negated, but does not spoil the others in the list.
        check(&media, &["(nonsense), screen"], &["(nonsense)", "(nonsense: 1px)", "screen and", "not (nonsense)", "and"]);
        // With no query at all, the rules apply.
        assert_eq!(won("@media { div{1} }", t), 1);
        // One inside another: both must hold.
        assert_eq!((won("@media screen { @media (min-width: 1px) { div{1} } }", t), won("div{2} @media screen { @media print { div{1} } }", t), won("div{2} @media print { @media screen { div{1} } }", t)), (1, 2, 2));
        let supports = |q: &str| won(&format!("div{{1}} @supports {q} {{ div{{2}} }}"), t) == 2;
        check(&supports, &["(display: grid)", "(display: grid) and (color: red)", "(display: nonsense) or (color: red)", "not (display: nonsense)", "selector(a > b)", "(--x: anything at all)"], &[]);
        check(&supports, &[], &["(display: nonsense)", "(nonsense: 1)", "not (display: grid)", "(display: grid) and (display: nonsense)", "selector(:nonsense)", "(display)"]);
    }

    #[test]
    fn rules_nest_inside_rules() {
        let t = "<div class=o><p id=t class=c>";
        assert_eq!((won(".o { p {1} }", t), won(".o { & p {1} }", t), won(".o { > p {1} }", t), won(".o { + p {1} } p{2}", t), won("p { &.c {1} }", t), won("p { .o & {1} }", t), won("p { .x & {1} } p{2}", t), won("p { &{1} }", t)), (1, 1, 1, 2, 1, 1, 2, 1));
        // The parent's own declarations still apply to the parent, before and after the nested rule.
        assert_eq!((won("p { background-color:#010000; span {2} }", t), won("p { span {2} background-color:#010000 }", t), won("p { span {2}; background-color:#010000 }", t)), (1, 1, 1));
        // Nested, the parent selector weighs as :is() would: by its most specific part.
        assert_eq!((won("#nope, p { & {1} } .c{2}", t), won(".c{2} p { & {1} }", t), won("p { &.c {1} } p.c{2}", t)), (1, 2, 2));
        // Conditions nest too, and apply to the parent's element.
        assert_eq!((won("p { @media screen {1} }", t), won("p {2} p { @media print {1} }", t), won("p { @media screen { &.c {1} } }", t), won("p { @supports (display: grid) { background-color:#010000 } }", t)), (1, 2, 1, 1));
        assert_eq!((won(".o { p { &.c {1} } }", t), won(".o { .x, p { .y, & {1} } }", t)), (1, 1));
    }

    #[test]
    fn values_are_inherited_or_begin_anew() {
        let st = |css: &str| of(css, "<div class=o><p id=t>x</p></div>");
        let rgb = |c: crate::css::Color| (c.r, c.g, c.b, c.a);
        // Colour comes down from the parent; the background does not.
        let s = st(".o { color: #010203; background-color: #040506 }");
        assert_eq!((rgb(s.color), rgb(s.background_color)), ((1, 2, 3, 255), (0, 0, 0, 0)));
        // Asked to inherit, it does; asked to begin anew, colour forgets the parent.
        let s = st(".o { color: #010203; background-color: #040506 } p { background-color: inherit; color: initial }");
        assert_eq!((rgb(s.background_color), rgb(s.color)), ((4, 5, 6, 255), (0, 0, 0, 255)));
        // unset is whichever of the two the property does by itself.
        let s = st(".o { color: #010203; background-color: #040506; display: flex } p { background-color: unset; color: unset; display: unset }");
        assert_eq!((rgb(s.background_color), rgb(s.color), format!("{:?}", s.display)), ((0, 0, 0, 0), (1, 2, 3, 255), "Inline".into()));
        // Font sizes: an em is the parent's size, and what is inherited is the size worked out, not the factor.
        assert_eq!((st(".o { font-size: 20px }").font_size, st(".o { font-size: 20px } p { font-size: 2em }").font_size, st(".o { font-size: 20px } p { font-size: 50% }").font_size, st(".o { font-size: 2em } p { font-size: 2em }").font_size, st("p { font-size: 2rem }").font_size, st("html { font-size: 10px } .o { font-size: 30px } p { font-size: 2rem }").font_size), (20.0, 40.0, 10.0, 64.0, 32.0, 20.0));
        assert_eq!((st("p { font-size: medium }").font_size, st("p { font-size: large }").font_size, st("p { font-size: small }").font_size, st("p { font-size: xx-large }").font_size, st("p { font-size: x-small }").font_size, st(".o { font-size: 10px } p { font-size: larger }").font_size, st("p { font-size: 20px; font-size: -1px }").font_size), (16.0, 18.0, 13.0, 32.0, 10.0, 12.0, 20.0));
        // Lengths in em on other properties use the element's own font size.
        assert_eq!((st(".o { font-size: 10px } p { font-size: 20px; width: 2em }").width, st(".o { font-size: 10px; width: 2em } p { width: inherit; font-size: 30px }").width), (Size::Px(40.0), Size::Px(20.0)));
        // Weights: by name, by number, and one step from the parent's.
        let w = |css: &str| st(css).font_weight;
        assert_eq!((w(""), w("p { font-weight: bold }"), w("p { font-weight: 350 }"), w(".o { font-weight: bold } p { font-weight: normal }"), w(".o { font-weight: 300 }"), w("p { font-weight: bolder }"), w(".o { font-weight: 700 } p { font-weight: bolder }"), w(".o { font-weight: 700 } p { font-weight: lighter }"), w(".o { font-weight: 300 } p { font-weight: lighter }"), w("p { font-weight: 500; font-weight: 1001 }"), w("p { font-weight: 500; font-weight: 0 }")), (400, 700, 350, 400, 300, 700, 900, 400, 100, 500, 500));
        // currentColor follows the element's own colour, even when the background that names it was inherited.
        let s = st(".o { color: #010203; background-color: currentColor } p { color: #070809; background-color: inherit; border: 1px solid }");
        assert_eq!((rgb(s.background_color), rgb(s.bc(0))), ((1, 2, 3, 255), (7, 8, 9, 255)));
        // Custom properties come down too, and are looked up where they are used.
        let s = st(".o { --c: #010203 } p { color: var(--c) }");
        assert_eq!(rgb(s.color), (1, 2, 3, 255));
        let s = st(".o { --c: #010203; color: var(--c) } p { --c: #040506 }");
        assert_eq!(rgb(s.color), (1, 2, 3, 255));
    }

    #[test]
    fn the_browser_has_styles_of_its_own() {
        let show = |html: &str| format!("{:?}", of("", html).display);
        assert_eq!((show("<div id=t>"), show("<span id=t>"), show("<p id=t>"), show("<ul><li id=t>"), show("<table id=t>"), show("<table><tr id=t>"), show("<table><tr><td id=t>"), show("<table><tbody id=t>"), show("<table><caption id=t>")), ("Block".into(), "Inline".into(), "Block".into(), "ListItem".into(), "Table".into(), "TableRow".into(), "TableCell".into(), "TableRowGroup".into(), "TableCaption".into()));
        assert_eq!((show("<head id=t>"), show("<script id=t></script>"), show("<style id=t></style>"), show("<title id=t>x</title>"), show("<div id=t hidden>"), show("<template id=t></template>"), show("<input id=t type=hidden>"), show("<dialog id=t>"), show("<dialog id=t open>")), ("None".into(), "None".into(), "None".into(), "None".into(), "None".into(), "None".into(), "None".into(), "None".into(), "Block".into()));
        assert_eq!((show("<button id=t>"), show("<h1 id=t>"), show("<pre id=t>"), show("<b id=t>"), show("<unknown-thing id=t>"), show("<summary id=t>")), ("InlineBlock".into(), "Block".into(), "Block".into(), "Inline".into(), "Inline".into(), "Block".into()));
        // The page may say otherwise, the hidden attribute included.
        assert_eq!(format!("{:?}", of("[hidden] { display: block } ", "<div id=t hidden>").display), "Block");
        // Bold, slanted, big and small.
        let font = |html: &str| { let s = of("", html); (s.font_weight, s.italic, s.font_size) };
        assert_eq!((font("<b id=t>"), font("<strong id=t>"), font("<i id=t>"), font("<em id=t>"), font("<h1 id=t>"), font("<h2 id=t>"), font("<h3 id=t>"), font("<h4 id=t>"), font("<h6 id=t>"), font("<table><th id=t>"), font("<p id=t>")), ((700, false, 16.0), (700, false, 16.0), (400, true, 16.0), (400, true, 16.0), (700, false, 32.0), (700, false, 24.0), (700, false, 18.72), (700, false, 16.0), (700, false, 10.72), (700, false, 16.0), (400, false, 16.0)));
        assert_eq!((font("<small id=t>").2 < 16.0, font("<sub id=t>").2 < 16.0, font("<big id=t>").2 > 16.0, font("<code id=t>").2, font("<pre id=t>").2), (true, true, true, 13.0, 13.0));
        // Margins.
        let m = |html: &str| { let s = of("", html); [0, 1, 2, 3].map(|i| s.margin[i].or0(0.0)) };
        assert_eq!((m("<body id=t>"), m("<p id=t>"), m("<h1 id=t>"), m("<ul id=t>"), m("<blockquote id=t>"), m("<div id=t>"), m("<ul><li><ul id=t>")), ([8.0; 4], [16.0, 0.0, 16.0, 0.0], [21.44, 0.0, 21.44, 0.0], [16.0, 0.0, 16.0, 0.0], [16.0, 40.0, 16.0, 40.0], [0.0; 4], [0.0; 4]));
        // Links, and a few oddments.
        let s = of("", "<a id=t href='https://example.com/never-visited'>");
        assert_eq!(((s.color.r, s.color.g, s.color.b), s.text_decoration & 1, format!("{:?}", s.cursor)), ((0, 0, 238), 1, "Pointer".into()));
        let s = of("", "<a id=t>");
        assert_eq!(((s.color.r, s.color.g, s.color.b), s.text_decoration), ((0, 0, 0), 0));
        assert_eq!((format!("{:?}", of("", "<pre id=t>").white_space), format!("{:?}", of("", "<center id=t>").text_align), format!("{:?}", of("", "<table><th id=t>").text_align), of("", "<u id=t>").text_decoration & 1, of("", "<s id=t>").text_decoration & 4, of("", "<ins id=t>").text_decoration & 1, of("", "<del id=t>").text_decoration & 4), ("Pre".into(), "Center".into(), "Center".into(), 1, 4, 1, 4));
    }

    #[test]
    fn old_attributes_still_style() {
        let rgb = |c: crate::css::Color| (c.r, c.g, c.b);
        assert_eq!(rgb(of("", "<body id=t bgcolor='#010203'>").background_color), (1, 2, 3));
        assert_eq!(rgb(of("", "<body id=t text=red>").color), (255, 0, 0));
        assert_eq!(rgb(of("", "<table><tr><td id=t bgcolor=#040506>").background_color), (4, 5, 6));
        assert_eq!(rgb(of("", "<font id=t color=#070809>").color), (7, 8, 9));
        // The old way of reading colours: missing digits are nothing, and names still count.
        assert_eq!((rgb(of("", "<font id=t color=010203>").color), rgb(of("", "<font id=t color=blue>").color), rgb(of("", "<font id=t color=#f00>").color)), ((1, 2, 3), (0, 0, 255), (255, 0, 0)));
        assert_eq!((of("", "<img id=t width=50 height=30>").width, of("", "<img id=t width=50 height=30>").height, of("", "<table id=t width=50%>").width, of("", "<table><tr><td id=t width=70>").width, of("", "<hr id=t width=40>").width), (Size::Px(50.0), Size::Px(30.0), Size::Pct(50.0), Size::Px(70.0), Size::Px(40.0)));
        assert_eq!((format!("{:?}", of("", "<p id=t align=right>").text_align), format!("{:?}", of("", "<div id=t align=center>").text_align), format!("{:?}", of("", "<table><tr><td id=t align=right>").text_align), format!("{:?}", of("", "<table><tr><td id=t nowrap>").white_space)), ("Right".into(), "Center".into(), "Right".into(), "Nowrap".into()));
        assert_eq!((of("", "<table id=t border=3>").bw(0), of("", "<table border=3><tr><td id=t>").bw(0), of("", "<table id=t border>").bw(0), of("", "<table><tr><td id=t>").bw(0)), (3.0, 1.0, 1.0, 0.0));
        assert_eq!((of("", "<font id=t size=5>").font_size, of("", "<font id=t size=1>").font_size, of("", "<font id=t size=+1>").font_size, of("", "<font id=t size=7>").font_size), (24.0, 10.0, 18.0, 48.0));
        // Any rule of the page's beats them, however weak.
        assert_eq!(rgb(of("* { color: #010203 }", "<font id=t color=red>").color), (1, 2, 3));
        assert_eq!(of("img { width: 10px }", "<img id=t width=50>").width, Size::Px(10.0));
        // But they beat what would otherwise be inherited or the browser's own.
        assert_eq!(rgb(of("body { color: #010203 }", "<font id=t color=red>").color), (255, 0, 0));
    }

    #[test]
    fn shorthands_set_their_parts() {
        let st = |css: &str| of(&format!("div {{ {css} }}"), "<div id=t>");
        let m = |css: &str| { let s = st(css); [0, 1, 2, 3].map(|i| s.margin[i]) };
        let px = Size::Px;
        // One to four values go round from the top: all; top and bottom, sides; top, sides, bottom; each.
        assert_eq!((m("margin: 1px"), m("margin: 1px 2px"), m("margin: 1px 2px 3px"), m("margin: 1px 2px 3px 4px")), ([px(1.0); 4], [px(1.0), px(2.0), px(1.0), px(2.0)], [px(1.0), px(2.0), px(3.0), px(2.0)], [px(1.0), px(2.0), px(3.0), px(4.0)]));
        assert_eq!((m("margin: 1px 2px 3px 4px 5px"), m("margin: 1px, 2px"), m("margin: auto 10%"), m("margin: 5px; margin-left: 9px"), m("margin-left: 9px; margin: 5px"), m("margin: -5px")), ([px(0.0); 4], [px(0.0); 4], [Size::Auto, Size::Pct(10.0), Size::Auto, Size::Pct(10.0)], [px(5.0), px(5.0), px(5.0), px(9.0)], [px(5.0); 4], [px(-5.0); 4]));
        // By flow, in a page written left to right and top to bottom.
        assert_eq!((m("margin-inline: 1px 2px"), m("margin-block: 3px"), m("margin-inline-start: 4px; margin-block-end: 5px")), ([px(0.0), px(2.0), px(0.0), px(1.0)], [px(3.0), px(0.0), px(3.0), px(0.0)], [px(0.0), px(0.0), px(5.0), px(4.0)]));
        let p = |css: &str| { let s = st(css); [0, 1, 2, 3].map(|i| s.padding[i]) };
        assert_eq!((p("padding: 1px 2px"), p("padding: 5px; padding: -1px"), p("padding: 5px; padding: auto"), p("padding-inline: 7px")), ([px(1.0), px(2.0), px(1.0), px(2.0)], [px(5.0); 4], [px(5.0); 4], [px(0.0), px(7.0), px(0.0), px(7.0)]));
        // Borders: width, style and colour in any order; what is left out begins anew.
        let b = |css: &str| { let s = st(css); [0, 1, 2, 3].map(|i| (s.bw(i), (s.bc(i).r, s.bc(i).g, s.bc(i).b))) };
        assert_eq!((b("border: 2px solid #010203"), b("border: #010203 solid 2px"), b("border: solid"), b("color: #040506; border: 1px dashed"), b("border: 2px #010203"), b("border: 5px solid #010203; border: dotted")), ([(2.0, (1, 2, 3)); 4], [(2.0, (1, 2, 3)); 4], [(3.0, (0, 0, 0)); 4], [(1.0, (4, 5, 6)); 4], [(0.0, (1, 2, 3)); 4], [(3.0, (0, 0, 0)); 4]));
        assert_eq!((b("border: 1px solid #010203; border-left: 4px double #040506"), b("border-style: solid; border-width: 1px 2px 3px 4px"), b("border: thin solid"), b("border: medium solid"), b("border: thick solid"), b("border-style: solid none; border-width: 6px")), ([(1.0, (1, 2, 3)), (1.0, (1, 2, 3)), (1.0, (1, 2, 3)), (4.0, (4, 5, 6))], [(1.0, (0, 0, 0)), (2.0, (0, 0, 0)), (3.0, (0, 0, 0)), (4.0, (0, 0, 0))], [(1.0, (0, 0, 0)); 4], [(3.0, (0, 0, 0)); 4], [(5.0, (0, 0, 0)); 4], [(6.0, (0, 0, 0)), (0.0, (0, 0, 0)), (6.0, (0, 0, 0)), (0.0, (0, 0, 0))]));
        // The font shorthand: size and family are needed; the rest may come before the size; the line height after a slash.
        let f = |css: &str| { let s = st(css); (s.font_size, s.font_weight, s.italic, s.font_family.first().cloned().unwrap_or_default()) };
        assert_eq!((f("font: 20px serif"), f("font: italic bold 20px/2 serif"), f("font: bold italic 20px Arial, sans-serif"), f("font: 900 1.5em 'Some Font'"), f("font-weight: bold; font-style: italic; font: 20px serif")), ((20.0, 400, false, "serif".into()), (20.0, 700, true, "serif".into()), (20.0, 700, true, "Arial".into()), (24.0, 900, false, "Some Font".into()), (20.0, 400, false, "serif".into())));
        assert_eq!((f("font: 20px"), f("font: serif")), (f(""), f("")));
        // The background shorthand sets the colour and clears the rest.
        let s = st("background-image: linear-gradient(red, blue); background: #010203");
        assert_eq!(((s.background_color.r, s.background_color.g, s.background_color.b), s.bg.has_gradient()), ((1, 2, 3), false));
        let s = st("background-color: #010203; background: linear-gradient(red, blue)");
        assert_eq!((s.background_color.a, s.bg.has_gradient()), (0, true));
        // Places.
        let s = st("position: absolute; inset: 1px 2px 3px 4px");
        assert_eq!((format!("{:?}", s.position), s.offset), ("Absolute".into(), [px(1.0), px(2.0), px(3.0), px(4.0)]));
        let s = st("inset: 5px; inset-inline: 7px; top: auto");
        assert_eq!(s.offset, [Size::Auto, px(7.0), px(5.0), px(7.0)]);
        // Flex.
        let fl = |css: &str| { let s = st(css); (s.flex_grow, s.flex_shrink, s.flex_basis) };
        assert_eq!((fl(""), fl("flex: 1"), fl("flex: 2 3"), fl("flex: 2 3 10px"), fl("flex: 10px"), fl("flex: none"), fl("flex: auto"), fl("flex: 0 auto"), fl("flex: 1 30%"), fl("flex: initial")), ((0.0, 1.0, Size::Auto), (1.0, 1.0, Size::Pct(0.0)), (2.0, 3.0, Size::Pct(0.0)), (2.0, 3.0, px(10.0)), (1.0, 1.0, px(10.0)), (0.0, 0.0, Size::Auto), (1.0, 1.0, Size::Auto), (0.0, 1.0, Size::Auto), (1.0, 1.0, Size::Pct(30.0)), (0.0, 1.0, Size::Auto)));
        // overflow, gap and the like give one value to both.
        let s = st("gap: 3px 7px; opacity: 50%; z-index: 5; visibility: hidden");
        assert_eq!((s.gap.0, s.gap.1, s.opacity, s.z_index, format!("{:?}", s.visibility)), (px(3.0), px(7.0), 0.5, Some(5), "Hidden".into()));
        let s = st("gap: 4px; opacity: 3; z-index: 1.5; z-index: auto");
        assert_eq!((s.gap.0, s.gap.1, s.opacity, s.z_index), (px(4.0), px(4.0), 1.0, None));
    }

    #[test]
    fn attribute_values_may_be_compared_without_case() {
        // Selectors 4, 6.3: with the flag i the value is compared ASCII case-insensitively.
        assert_eq!((picks("[title='hello world' i]"), picks("[title*=WORLD i]"), picks("[title='hello world' I]")), ("a".into(), "a".into(), "a".into()));
    }

    #[test]
    #[ignore = "an+b with spaces or signs in the wrong places is taken: see the report"]
    fn child_numbers_must_be_well_formed() {
        // CSS Syntax 3, 6: no white space between the number and n, and one sign only.
        assert_eq!((picks("li:nth-child(2 n)"), picks("li:nth-child(2n + - 1)")), Default::default());
    }

    #[test]
    fn a_layers_own_rules_beat_its_inner_layers() {
        // Cascade 5, 6.4.3: a layer's own rules come after those of all its nested layers.
        let t = "<div id=t class=c>";
        assert_eq!(won("@layer a { @layer b { #t{1} } div{2} }", t), 2);
        // A layer stands where it was first named, whatever is put inside it later.
        assert_eq!((won("@layer a { div{1} } @layer c { div{2} } @layer a.b { #t{3} }", t), won("@layer b, a.b, a.a; @layer a { @layer a { div{2} } @layer b { #t{1} } } @layer b { #t{3} }", t)), (2, 2));
        // Layers without a name are each their own, also inside one another.
        assert_eq!(won("@layer { @layer { #t{1} } div{1} } @layer { @layer { @layer { #t{1} } } div{2} }", t), 2);
    }

    #[test]
    fn the_end_of_the_sheet_closes_what_is_open() {
        // CSS Syntax 3, 5.4.8: at the end of the input a block is taken as closed.
        assert_eq!(won("div{1} div{background-color:#020000", "<div id=t>"), 2);
    }

    #[test]
    fn important_declarations_reverse_the_layers() {
        // Cascade 5, 6.4.3: for important declarations the earliest layer wins, and any layer beats what is in none.
        let t = "<div id=t class=c>";
        assert_eq!((won("@layer a { div{1!} } @layer b { #t{2!} }", t), won("@layer a { div{1!} } #t{2!}", t)), (1, 1));
        // Within one layer the usual order holds, and the style attribute beats them all.
        assert_eq!((won("@layer a { #t{1!} div{2!} }", t), won("@layer a { div{2!} }", "<div id=t style='background-color:#030000 !important'>")), (1, 3));
    }

    #[test]
    fn dir_goes_by_the_attribute_and_what_is_above() {
        // Selectors 4, 9.1 and HTML, 3.2.6.4.
        let (dom, tree) = styles(":dir(rtl) { background-color: #010203 }", "<!DOCTYPE html><div id=a><p id=b dir=rtl><i id=c></i><b id=d dir=ltr></b></p><p id=e dir=nonsense></p><p id=f dir=auto>\u{5d0}</p><p id=g dir=auto>a</p></div>");
        let hit = |n: NodeId| tree.styles.get(n).cloned().flatten().is_some_and(|s| s.background_color.r == 1);
        let ids: Vec<String> = dom.descendants(Dom::ROOT).into_iter().filter(|&n| hit(n)).filter_map(|n| dom.element(n).and_then(|e| e.id.clone())).collect();
        assert_eq!(ids.join(" "), "b c f");
        let parses = |sel: &str| crate::css::parse_selector_list(&crate::css::tokenize(sel)).is_some();
        assert!(parses(":dir(ltr)") && parses(":dir( other )") && !parses(":dir()") && !parses(":dir(ltr, rtl)") && !parses(":dir('ltr')"));
    }

    #[test]
    fn an_imported_sheet_can_be_put_in_a_layer() {
        // Cascade 5, 2: "@import url() layer(a)" is as if the sheet were written inside "@layer a".
        let mut inner = crate::css::parse_stylesheet("#t{background-color:#010000} @layer b { #t{background-color:#020000} }");
        inner.into_layer("a");
        let outer = crate::css::parse_stylesheet("@layer c { div{background-color:#030000} }");
        let dom = crate::html::parse("<!DOCTYPE html><div id=t>");
        let tree = compute(&dom, &[Rc::new(inner), Rc::new(outer)], 800.0, 600.0);
        let t = dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.is_some())).unwrap();
        assert_eq!(tree.styles[t].as_ref().unwrap().background_color.r, 3);
        let imports = |css: &str| crate::css::parse_stylesheet(css).imports;
        assert_eq!(imports("@import 'a.css' layer(x.y) supports(display: grid) screen; @import url(b.css) layer; @import 'c.css';"), [("a.css".to_string(), Some("x.y".to_string())), ("b.css".to_string(), Some(String::new())), ("c.css".to_string(), None)]);
        // A condition that does not hold, or is out of place, keeps the sheet out.
        assert_eq!(imports("@import 'a.css' supports(nonsense: 1); @import 'b.css' print; @import 'c.css' (min-width: 0px) supports(display: grid);"), []);
    }

    #[test]
    fn an_element_without_a_parent_is_an_only_child() {
        // Selectors 4, 13.3: the child-indexed pseudo-classes do not ask for a parent.
        let dom = crate::html::parse("<!DOCTYPE html><p>x");
        let root = dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.tag(n) == "html").unwrap();
        let fits = |sel: &str| crate::css::parse_selector_list(&crate::css::tokenize(sel)).is_some_and(|l| any_matches(&dom, root, &l));
        for sel in [":first-child", ":last-child", ":only-child", ":first-of-type", ":only-of-type", ":nth-child(1)", ":nth-last-child(n)", ":nth-of-type(1)", ":nth-child(1 of html)"] {
            assert!(fits(sel), "{sel}");
        }
        assert!(!fits(":nth-child(2)") && !fits(":nth-child(0)") && !fits(":nth-last-of-type(2)"));
    }

    #[test]
    fn a_custom_property_can_go_back_a_layer() {
        // Cascade 5, 7.3.5: revert-layer gives what the layers below came to. Variables 1, 3: a
        // CSS-wide keyword that a var() fallback leaves behind means the same as if written.
        let colour = |css: &str| of(&format!("body{{--c:#030000;--none:initial}} #t{{background-color:var(--c, #090000)}} {css}"), "<div id=t>").background_color.r;
        assert_eq!(colour("@layer { #t{--c:#010000} } @layer { #t{--c:revert-layer} }"), 1);
        assert_eq!(colour("@layer { #t{--c:#010000} } @layer { #t{--c:var(--none, revert-layer)} }"), 1);
        assert_eq!((colour("#t{--c:var(--none, initial)}"), colour("#t{--c:var(--none, inherit)}"), colour("#t{--c:var(--none, unset)}")), (9, 3, 3));
    }

    #[test]
    fn revert_goes_back_to_the_browsers_own_style() {
        // Cascade 4, 7.3.4: revert rolls the cascade back to the user-agent origin, where a p is a block.
        let s = of("p { display: flex; font-weight: 900 } p { display: revert; font-weight: revert }", "<p id=t>x</p>");
        assert_eq!((format!("{:?}", s.display), s.font_weight), ("Block".into(), 400));
    }

    #[test]
    fn children_counted_among_those_that_match() {
        // Selectors 4, 14.3.1.
        assert_eq!((picks("li:nth-child(1 of .x)"), picks(":nth-child(2 of p)"), picks(":nth-last-child(1 of p, span)")), ("l2".into(), "p2".into(), "s1 p3".into()));
    }

    #[test]
    fn all_sets_every_property_at_once() {
        // Cascade 4, 3.2: all resets every property but the custom ones (and direction and unicode-bidi).
        let s = of(".o { color: #010203 } p { background-color: #040506; float: left; --w: 7px; all: initial; width: var(--w) }", "<div class=o><p id=t>x</p></div>");
        assert_eq!(((s.background_color.r, s.background_color.a), (s.color.r, s.color.g, s.color.b), format!("{:?}", s.float), s.width), ((0, 0), (0, 0, 0), "None".into(), Size::Px(7.0)));
    }

    #[test]
    fn a_variable_that_comes_to_nothing_unsets_the_property() {
        // CSS Variables 1, 3.1 and 2.3: such a declaration is invalid at computed-value time, and the property
        // is then as if unset: inherited for colour, initial for the background. A cycle makes both variables invalid.
        let s = of(".o { color: #010203 } p { --a: var(--b); --b: var(--a); color: #040506; color: var(--a); background-color: #070809; background-color: var(--nothing) }", "<div class=o><p id=t>x</p></div>");
        assert_eq!(((s.color.r, s.color.g, s.color.b), s.background_color.a), ((1, 2, 3), 0));
    }
}
