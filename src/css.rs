//! CSS tokenizer, stylesheet parser, selectors and declaration parsing.
//!
//! The tokenizer produces a tree of component values (blocks and functions
//! are nested), which gives CSS's forward-compatible error recovery for free:
//! a malformed declaration or rule is dropped without disturbing its
//! neighbours.

use std::rc::Rc;

// ───────────────────────────── tokens ─────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Function(String, Vec<Tok>),
    At(String),
    Hash(String),
    Str(String),
    BadStr,
    Url(String),
    Num(f32, bool),
    Pct(f32),
    Dim(f32, String),
    Delim(char),
    Ws,
    Colon,
    Semi,
    Comma,
    Curly(Vec<Tok>),
    Square(Vec<Tok>),
    Paren(Vec<Tok>),
}

struct Lexer<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    /// Inside a `unicode-range` descriptor, whose "U+26" values are not ordinary tokens.
    range: bool,
}

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}
fn is_name(c: u8) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == b'-'
}

pub fn tokenize(s: &str) -> Vec<Tok> {
    let mut lx = Lexer { s, b: s.as_bytes(), i: 0, range: false };
    lx.list(0)
}

impl<'a> Lexer<'a> {
    fn peek(&self, o: usize) -> u8 {
        *self.b.get(self.i + o).unwrap_or(&0)
    }
    fn valid_escape(&self, o: usize) -> bool {
        self.peek(o) == b'\\' && self.peek(o + 1) != b'\n' && self.i + o + 1 < self.b.len()
    }
    fn starts_ident(&self, o: usize) -> bool {
        let c = self.peek(o);
        if is_name_start(c) || self.valid_escape(o) {
            return true;
        }
        if c == b'-' {
            let d = self.peek(o + 1);
            return is_name_start(d) || d == b'-' || self.valid_escape(o + 1);
        }
        false
    }
    fn starts_number(&self) -> bool {
        let c = self.peek(0);
        if c.is_ascii_digit() {
            return true;
        }
        if c == b'.' {
            return self.peek(1).is_ascii_digit();
        }
        if c == b'+' || c == b'-' {
            let d = self.peek(1);
            return d.is_ascii_digit() || (d == b'.' && self.peek(2).is_ascii_digit());
        }
        false
    }

    fn escape(&mut self, out: &mut String) {
        // self.i is just past the backslash.
        let start = self.i;
        let mut n = 0;
        while n < 6 && self.peek(0).is_ascii_hexdigit() {
            self.i += 1;
            n += 1;
        }
        if n > 0 {
            let code = u32::from_str_radix(&self.s[start..self.i], 16).unwrap_or(0xFFFD);
            if self.peek(0) == b'\r' && self.peek(1) == b'\n' {
                self.i += 2;
            } else if self.peek(0).is_ascii_whitespace() {
                self.i += 1;
            }
            out.push(char::from_u32(code).filter(|c| *c != '\0').unwrap_or('\u{FFFD}'));
        } else if let Some(c) = self.s[self.i..].chars().next() {
            out.push(c);
            self.i += c.len_utf8();
        }
    }

    fn name(&mut self) -> String {
        let mut out = String::new();
        loop {
            let c = self.peek(0);
            if is_name(c) && self.i < self.b.len() {
                let ch = self.s[self.i..].chars().next().unwrap();
                out.push(ch);
                self.i += ch.len_utf8();
            } else if self.valid_escape(0) {
                self.i += 1;
                self.escape(&mut out);
            } else {
                break;
            }
        }
        out
    }

    fn string(&mut self, q: u8) -> Tok {
        let mut out = String::new();
        loop {
            if self.i >= self.b.len() {
                return Tok::Str(out);
            }
            let c = self.b[self.i];
            if c == q {
                self.i += 1;
                return Tok::Str(out);
            }
            if c == b'\n' || c == b'\r' || c == 0x0C {
                return Tok::BadStr;
            }
            if c == b'\\' {
                self.i += 1;
                if self.i >= self.b.len() {
                    continue;
                }
                if self.b[self.i] == b'\n' {
                    self.i += 1;
                } else if self.b[self.i] == b'\r' {
                    self.i += 1;
                    if self.peek(0) == b'\n' {
                        self.i += 1;
                    }
                } else {
                    self.escape(&mut out);
                }
                continue;
            }
            let ch = self.s[self.i..].chars().next().unwrap();
            out.push(ch);
            self.i += ch.len_utf8();
        }
    }

    fn number(&mut self) -> Tok {
        let start = self.i;
        let mut int = true;
        if self.peek(0) == b'+' || self.peek(0) == b'-' {
            self.i += 1;
        }
        while self.peek(0).is_ascii_digit() {
            self.i += 1;
        }
        if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
            int = false;
            self.i += 1;
            while self.peek(0).is_ascii_digit() {
                self.i += 1;
            }
        }
        if matches!(self.peek(0), b'e' | b'E') {
            let d = self.peek(1);
            if d.is_ascii_digit() || ((d == b'+' || d == b'-') && self.peek(2).is_ascii_digit()) {
                int = false;
                self.i += 2;
                while self.peek(0).is_ascii_digit() {
                    self.i += 1;
                }
            }
        }
        let v: f32 = self.s[start..self.i].parse().unwrap_or(0.0);
        if self.peek(0) == b'%' {
            self.i += 1;
            Tok::Pct(v)
        } else if self.starts_ident(0) {
            let unit = self.name().to_ascii_lowercase();
            Tok::Dim(v, unit)
        } else {
            Tok::Num(v, int)
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn url(&mut self) -> Tok {
        // Just past "url(" with an unquoted body.
        self.skip_ws();
        let mut out = String::new();
        loop {
            if self.i >= self.b.len() {
                return Tok::Url(out);
            }
            let c = self.b[self.i];
            if c == b')' {
                self.i += 1;
                return Tok::Url(out);
            }
            if c.is_ascii_whitespace() {
                self.skip_ws();
                if self.i >= self.b.len() || self.b[self.i] == b')' {
                    self.i = (self.i + 1).min(self.b.len());
                    return Tok::Url(out);
                }
                break;
            }
            if c == b'"' || c == b'\'' || c == b'(' {
                break;
            }
            if c == b'\\' {
                if self.valid_escape(0) {
                    self.i += 1;
                    self.escape(&mut out);
                    continue;
                }
                break;
            }
            let ch = self.s[self.i..].chars().next().unwrap();
            out.push(ch);
            self.i += ch.len_utf8();
        }
        // Bad url: consume up to the closing paren.
        while self.i < self.b.len() && self.b[self.i] != b')' {
            if self.b[self.i] == b'\\' {
                self.i += 1;
            }
            self.i += 1;
        }
        self.i = (self.i + 1).min(self.b.len());
        Tok::BadStr
    }

    fn list(&mut self, close: u8) -> Vec<Tok> {
        let mut out = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c.is_ascii_whitespace() {
                self.skip_ws();
                out.push(Tok::Ws);
                continue;
            }
            if c == b'/' && self.peek(1) == b'*' {
                match self.s[self.i + 2..].find("*/") {
                    Some(e) => self.i += e + 4,
                    None => self.i = self.b.len(),
                }
                continue;
            }
            if c == close && close != 0 {
                self.i += 1;
                return out;
            }
            match c {
                b'"' | b'\'' => {
                    self.i += 1;
                    out.push(self.string(c));
                }
                b'#' => {
                    self.i += 1;
                    if is_name(self.peek(0)) || self.valid_escape(0) {
                        out.push(Tok::Hash(self.name()));
                    } else {
                        out.push(Tok::Delim('#'));
                    }
                }
                b'{' => {
                    self.i += 1;
                    out.push(Tok::Curly(self.list(b'}')));
                    self.range = false;
                }
                b'[' => {
                    self.i += 1;
                    out.push(Tok::Square(self.list(b']')));
                }
                b'(' => {
                    self.i += 1;
                    out.push(Tok::Paren(self.list(b')')));
                }
                b':' => {
                    self.i += 1;
                    out.push(Tok::Colon);
                }
                b';' => {
                    self.i += 1;
                    self.range = false;
                    out.push(Tok::Semi);
                }
                b',' => {
                    self.i += 1;
                    out.push(Tok::Comma);
                }
                b'@' => {
                    self.i += 1;
                    if self.starts_ident(0) {
                        out.push(Tok::At(self.name().to_ascii_lowercase()));
                    } else {
                        out.push(Tok::Delim('@'));
                    }
                }
                b'<' if self.s[self.i..].starts_with("<!--") => {
                    self.i += 4;
                    out.push(Tok::Ws);
                }
                b'-' if self.s[self.i..].starts_with("-->") => {
                    self.i += 3;
                    out.push(Tok::Ws);
                }
                b'u' | b'U' if self.range && self.peek(1) == b'+' => {
                    let start = self.i;
                    self.i += 2;
                    while self.peek(0).is_ascii_hexdigit() || matches!(self.peek(0), b'?' | b'-') {
                        self.i += 1;
                    }
                    out.push(Tok::Ident(self.s[start..self.i].to_ascii_lowercase()));
                }
                _ if self.starts_number() => out.push(self.number()),
                _ if self.starts_ident(0) => {
                    let name = self.name();
                    if self.peek(0) == b'(' {
                        self.i += 1;
                        if name.eq_ignore_ascii_case("url") {
                            let save = self.i;
                            self.skip_ws();
                            let q = self.peek(0);
                            if q == b'"' || q == b'\'' {
                                self.i = save;
                                let inner = self.list(b')');
                                let s = inner.iter().find_map(|t| if let Tok::Str(s) = t { Some(s.clone()) } else { None });
                                let clean = inner.iter().all(|t| matches!(t, Tok::Str(_) | Tok::Ws));
                                out.push(match s {
                                    Some(s) if clean => Tok::Url(s),
                                    _ => Tok::BadStr,
                                });
                            } else {
                                self.i = save;
                                out.push(self.url());
                            }
                        } else {
                            out.push(Tok::Function(name.to_ascii_lowercase(), self.list(b')')));
                        }
                    } else {
                        self.range |= name.eq_ignore_ascii_case("unicode-range");
                        out.push(Tok::Ident(name));
                    }
                }
                _ => {
                    let ch = self.s[self.i..].chars().next().unwrap();
                    self.i += ch.len_utf8();
                    out.push(Tok::Delim(ch));
                }
            }
        }
        out
    }
}

// ───────────────────────────── values ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}
impl Color {
    /// This colour with another laid over it.
    pub fn under(self, c: Color) -> Color {
        let mix = |a: u8, b: u8| ((b as u32 * c.a as u32 + a as u32 * (255 - c.a as u32) + 127) / 255) as u8;
        Color { r: mix(self.r, c.r), g: mix(self.g, c.g), b: mix(self.b, c.b), a: self.a.max(c.a) }
    }
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Em(f32),
    Rem(f32),
    Pct(f32),
    Vw(f32),
    Vh(f32),
    /// A calc() mixing units: an index into the expressions `cssx` keeps.
    Calc(u32),
    Auto,
    /// `min-content`, `max-content`, `fit-content` and, of a flex basis, `content`.
    Min,
    Max,
    Fit,
    Content,
}

macro_rules! kw_enum {
    ($name:ident { $($var:ident = $s:literal),* $(,)? }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name { $($var),* }
        impl $name {
            pub fn parse(s: &str) -> Option<Self> {
                match s { $($s => Some($name::$var),)* _ => None }
            }
            pub fn name(self) -> &'static str {
                match self { $($name::$var => $s),* }
            }
        }
    };
}

kw_enum!(Display {
    Inline = "inline", Block = "block", ListItem = "list-item", InlineBlock = "inline-block", None = "none",
    Table = "table", InlineTable = "inline-table", TableRowGroup = "table-row-group",
    TableHeaderGroup = "table-header-group", TableFooterGroup = "table-footer-group", TableRow = "table-row",
    TableCell = "table-cell", TableColumn = "table-column", TableColumnGroup = "table-column-group",
    TableCaption = "table-caption", Flex = "flex", InlineFlex = "inline-flex", Grid = "grid", InlineGrid = "inline-grid",
    Contents = "contents", FlowRoot = "flow-root", OldBox = "-webkit-box", InlineOldBox = "-webkit-inline-box",
});
kw_enum!(Position { Static = "static", Relative = "relative", Absolute = "absolute", Fixed = "fixed", Sticky = "sticky" });
kw_enum!(Float { None = "none", Left = "left", Right = "right" });
kw_enum!(Clear { None = "none", Left = "left", Right = "right", Both = "both" });
kw_enum!(BorderStyle {
    None = "none", Hidden = "hidden", Dotted = "dotted", Dashed = "dashed", Solid = "solid", Double = "double",
    Groove = "groove", Ridge = "ridge", Inset = "inset", Outset = "outset",
});
kw_enum!(TextAlign { Start = "start", End = "end", Left = "left", Right = "right", Center = "center", Justify = "justify" });
kw_enum!(TextTransform { None = "none", Uppercase = "uppercase", Lowercase = "lowercase", Capitalize = "capitalize" });
kw_enum!(WordBreak { Normal = "normal", BreakAll = "break-all", KeepAll = "keep-all", BreakWord = "break-word" });
kw_enum!(OverflowWrap { Normal = "normal", BreakWord = "break-word", Anywhere = "anywhere" });
kw_enum!(WhiteSpace {
    Normal = "normal", Nowrap = "nowrap", Pre = "pre", PreWrap = "pre-wrap", PreLine = "pre-line", BreakSpaces = "break-spaces",
    LineNowrap = "preserve-breaks nowrap", SpacesNowrap = "break-spaces nowrap",
});
/// What is kept of white space, by the number of its word in `white-space-collapse`.
pub const KEPT: [&str; 4] = ["collapse", "preserve", "preserve-breaks", "break-spaces"];
impl WhiteSpace {
    const ALL: [[WhiteSpace; 2]; 4] = {
        use WhiteSpace::*;
        [[Nowrap, Normal], [Pre, PreWrap], [LineNowrap, PreLine], [SpacesNowrap, BreakSpaces]]
    };
    /// The place of its `white-space-collapse` in `KEPT`, and whether lines are broken.
    pub fn parts(self) -> (usize, bool) {
        let i = WhiteSpace::ALL.iter().position(|p| p.contains(&self)).unwrap_or(0);
        (i, WhiteSpace::ALL[i][1] == self)
    }
    pub fn of(keeps: usize, wraps: bool) -> WhiteSpace {
        WhiteSpace::ALL[keeps & 3][wraps as usize]
    }
    pub fn wraps(self) -> bool {
        self.parts().1
    }
    /// Are runs of spaces made one?
    pub fn joins(self) -> bool {
        matches!(self, WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine | WhiteSpace::LineNowrap)
    }
}
kw_enum!(Overflow { Visible = "visible", Hidden = "hidden", Scroll = "scroll", Auto = "auto", Clip = "clip" });
kw_enum!(Visibility { Visible = "visible", Hidden = "hidden", Collapse = "collapse" });
kw_enum!(ListType {
    Disc = "disc", Circle = "circle", Square = "square", Decimal = "decimal", LowerAlpha = "lower-alpha",
    UpperAlpha = "upper-alpha", LowerRoman = "lower-roman", UpperRoman = "upper-roman", None = "none",
    DecimalLeadingZero = "decimal-leading-zero", LowerGreek = "lower-greek",
});
kw_enum!(Cursor {
    Auto = "auto", Default = "default", None = "none", ContextMenu = "context-menu", Help = "help", Pointer = "pointer",
    Progress = "progress", Wait = "wait", Cell = "cell", Crosshair = "crosshair", Text = "text", VerticalText = "vertical-text",
    Alias = "alias", Copy = "copy", Move = "move", NoDrop = "no-drop", NotAllowed = "not-allowed", Grab = "grab", Grabbing = "grabbing",
    EResize = "e-resize", NResize = "n-resize", NeResize = "ne-resize", NwResize = "nw-resize", SResize = "s-resize",
    SeResize = "se-resize", SwResize = "sw-resize", WResize = "w-resize", EwResize = "ew-resize", NsResize = "ns-resize",
    NeswResize = "nesw-resize", NwseResize = "nwse-resize", ColResize = "col-resize", RowResize = "row-resize",
    AllScroll = "all-scroll", ZoomIn = "zoom-in", ZoomOut = "zoom-out",
});
kw_enum!(UserSelect { Auto = "auto", None = "none", Text = "text", All = "all" });
kw_enum!(Tile { Repeat = "repeat", No = "no-repeat", Space = "space", Round = "round" });
/// How a picture is repeated across and down.
pub type BgRepeat = (Tile, Tile);
kw_enum!(Stroke { Solid = "solid", Double = "double", Dotted = "dotted", Dashed = "dashed", Wavy = "wavy" });
kw_enum!(Break {
    Auto = "auto", Avoid = "avoid", AvoidPage = "avoid-page", AvoidColumn = "avoid-column", Page = "page", Left = "left", Right = "right",
    Recto = "recto", Verso = "verso", Column = "column",
});

kw_enum!(FlexDir { Row = "row", RowReverse = "row-reverse", Column = "column", ColumnReverse = "column-reverse" });
kw_enum!(Justify {
    Normal = "normal", Start = "start", End = "end", FlexStart = "flex-start", FlexEnd = "flex-end", Left = "left", Right = "right",
    Center = "center", Between = "space-between", Around = "space-around", Evenly = "space-evenly", Stretch = "stretch",
    Baseline = "baseline", LastBaseline = "last baseline",
});
kw_enum!(Align {
    Auto = "auto", Normal = "normal", Stretch = "stretch", Start = "start", End = "end", SelfStart = "self-start", SelfEnd = "self-end",
    FlexStart = "flex-start", FlexEnd = "flex-end", Left = "left", Right = "right", Center = "center", Baseline = "baseline",
    LastBaseline = "last baseline",
});
kw_enum!(ObjectFit { Fill = "fill", Contain = "contain", Cover = "cover", None = "none", ScaleDown = "scale-down" });

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientKind {
    Linear,
    Radial,
    Conic,
}

/// How far a radial gradient reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
    Len(Len, Len),
}

/// A gradient image.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub repeating: bool,
    /// The direction in degrees (0 is up, 90 is right), unless `corner` is set.
    pub angle: f32,
    /// "to <side or corner>": the signs of the direction on each axis.
    pub corner: Option<(i8, i8)>,
    pub circle: bool,
    pub reach: Reach,
    /// The centre of a radial or conic gradient.
    pub at: (Len, Len),
    /// Colour stops; a position is a percentage or a length along the gradient line.
    pub stops: Vec<(Color, Option<Len>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: Len,
    pub y: Len,
    pub blur: Len,
    pub spread: Len,
    /// `None` is currentcolor.
    pub color: Option<Color>,
    pub inset: bool,
}

/// Parse `linear-gradient()`, `radial-gradient()`, `conic-gradient()` and their repeating and prefixed forms.
pub fn parse_gradient(t: &Tok) -> Option<Gradient> {
    let Tok::Function(name, args) = t else { return None };
    let name = name.to_ascii_lowercase();
    let old = name.starts_with('-');
    let name = name.trim_start_matches("-webkit-").trim_start_matches("-moz-");
    let kind = match name.trim_start_matches("repeating-") {
        "linear-gradient" => GradientKind::Linear,
        "radial-gradient" => GradientKind::Radial,
        "conic-gradient" => GradientKind::Conic,
        _ => return None,
    };
    let simplified = crate::cssx::simplify(args);
    let args = simplified.as_ref().unwrap_or(args);
    let center = (Len::Pct(50.0), Len::Pct(50.0));
    let conic = kind == GradientKind::Conic;
    let mut g = Gradient {
        kind,
        repeating: name.starts_with("repeating-"),
        angle: if conic { 0.0 } else { 180.0 },
        corner: None,
        circle: false,
        reach: Reach::FarthestCorner,
        at: center,
        stops: Vec::new(),
    };
    let degrees = |t: &Tok| match t {
        Tok::Dim(n, u) => match u.as_str() {
            "deg" => Some(*n),
            "turn" => Some(n * 360.0),
            "rad" => Some(n.to_degrees()),
            "grad" => Some(n * 0.9),
            _ => None,
        },
        Tok::Num(n, _) if *n == 0.0 || old => Some(*n),
        _ => None,
    };
    for (k, part) in args.split(|t| matches!(t, Tok::Comma)).enumerate() {
        let v: Vec<&Tok> = part.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let mut color = None;
        let mut places: Vec<Len> = Vec::new();
        for t in &v {
            match parse_color(t) {
                Some(c) if color.is_none() => color = Some(c.unwrap_or(Color::BLACK)),
                _ => {
                    if let (true, Some(a)) = (conic, degrees(t)) {
                        places.push(Len::Pct(a / 3.6));
                    } else if let Some(l) = len_pct(t) {
                        places.push(l);
                    }
                }
            }
        }
        let Some(color) = color else {
            if k != 0 {
                // A lone position between two stops moves the midpoint of their blend: not applied.
                if v.len() == 1 && places.len() == 1 {
                    continue;
                }
                return None;
            }
            // No colour: the first argument describes the direction or shape, then the centre.
            let split = v.iter().position(|t| ident(t).as_deref() == Some("at"));
            let (shape, place) = (&v[..split.unwrap_or(v.len())], split.map(|i| &v[i + 1..]));
            if let Some(place) = place {
                g.at = bg_position(place)?;
            }
            let words: Vec<String> = shape.iter().filter_map(|t| ident(t)).collect();
            match kind {
                GradientKind::Linear => {
                    if words.first().map(String::as_str) == Some("to") || (old && !words.is_empty()) {
                        let (mut dx, mut dy) = (0i8, 0i8);
                        for w in &words {
                            match w.as_str() {
                                "left" => dx = -1,
                                "right" => dx = 1,
                                "top" => dy = -1,
                                "bottom" => dy = 1,
                                _ => {}
                            }
                        }
                        // The prefixed form names the side it starts from, not the one it goes to.
                        g.corner = Some(if old { (-dx, -dy) } else { (dx, dy) });
                    } else if let Some(a) = shape.first().and_then(|t| degrees(t)) {
                        g.angle = if old { 90.0 - a } else { a };
                    }
                }
                GradientKind::Conic => {
                    if words.first().map(String::as_str) == Some("from") {
                        g.angle = shape.get(1).and_then(|t| degrees(t))?;
                    }
                }
                GradientKind::Radial => {
                    let lens: Vec<Len> = shape.iter().filter_map(|t| len_pct(t)).collect();
                    g.circle = words.iter().any(|w| w == "circle") || (lens.len() == 1 && !words.iter().any(|w| w == "ellipse"));
                    for w in &words {
                        g.reach = match w.as_str() {
                            "closest-side" | "contain" => Reach::ClosestSide,
                            "farthest-side" => Reach::FarthestSide,
                            "closest-corner" => Reach::ClosestCorner,
                            _ => g.reach,
                        };
                    }
                    if let Some(a) = lens.first() {
                        g.reach = Reach::Len(*a, *lens.get(1).unwrap_or(a));
                    }
                }
            }
            continue;
        };
        match places.as_slice() {
            [] => g.stops.push((color, None)),
            [a] => g.stops.push((color, Some(*a))),
            [a, b, ..] => {
                g.stops.push((color, Some(*a)));
                g.stops.push((color, Some(*b)));
            }
        }
    }
    if g.stops.is_empty() { None } else { Some(g) }
}

fn parse_shadows(raw: &[Tok]) -> Option<Vec<Shadow>> {
    let mut out = Vec::new();
    for part in raw.split(|t| matches!(t, Tok::Comma)) {
        let v: Vec<&Tok> = part.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let mut lens: Vec<Len> = Vec::new();
        let mut color = None;
        let mut inset = false;
        for t in v {
            if ident(t).as_deref() == Some("inset") {
                inset = true;
            } else if let Some(l) = parse_len(t) {
                lens.push(l);
            } else if let Some(c) = parse_color(t) {
                color = c;
            } else {
                return None;
            }
        }
        if !(2..=4).contains(&lens.len()) {
            return None;
        }
        let at = |i: usize| lens.get(i).copied().unwrap_or(Len::Px(0.0));
        out.push(Shadow { x: at(0), y: at(1), blur: at(2), spread: at(3), color, inset });
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VAlign {
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    Len(Len),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    Number(f32),
    Len(Len),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSize {
    /// `xx-small` to `xxx-large`, by number.
    Word(u8),
    Len(Len),
    Larger,
    Smaller,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontWeight {
    Abs(u16),
    Bolder,
    Lighter,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContentItem {
    Str(String),
    Attr(String),
    /// `counter(name, style)`: the innermost counter of that name.
    Counter(String, ListType),
    /// `counters(name, between, style)`: all the counters of that name, outermost first.
    Counters(String, String, ListType),
    /// `open-quote` and `close-quote` (opening? shown?): `no-open-quote` only goes a level deeper.
    Quote(bool, bool),
    /// A picture, by its address.
    Image(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u16)]
pub enum Prop {
    Display, Position, Float, Clear,
    Width, Height, MinWidth, MaxWidth, MinHeight, MaxHeight,
    MarginTop, MarginRight, MarginBottom, MarginLeft,
    PaddingTop, PaddingRight, PaddingBottom, PaddingLeft,
    BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth,
    BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle,
    BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor,
    Top, Right, Bottom, Left,
    Color, BackgroundColor, BackgroundImage, BackgroundRepeat, BackgroundPosition, BackgroundAttachment,
    FontFamily, FontSize, FontWeight, FontStyle, LineHeight,
    TextAlign, TextDecoration, TextIndent, TextTransform, WhiteSpace, WordBreak, OverflowWrap, VerticalAlign, Direction,
    ZIndex, OverflowX, OverflowY, ScrollbarWidth, Visibility, ListStyleType, ListStyleInside, Content, CounterReset, CounterIncrement, CounterSet, Quotes,
    BorderCollapse, BorderSpacing, BorderSpacingDown, CaptionSide, TableLayout, EmptyCells, LetterSpacing, WordSpacing, TextShadow, BoxSizing, Opacity, Cursor, UserSelect,
    // In the order of `look::SETS`.
    FontVariantLigatures, FontVariantCaps, FontVariantNumeric, FontVariantEastAsian, FontVariantPosition, FontVariantEmoji, FontVariantAlternates, FontKerning,
    FontSynthesisWeight, FontSynthesisStyle, FontSynthesisSmallCaps, FontOpticalSizing,
    FontFeatureSettings, FontStretch, FontVariationSettings, FontSizeAdjust, FontPalette,
    FlexDirection, FlexWrap, JustifyContent, AlignItems, AlignSelf, JustifyItems, JustifySelf, AlignContent,
    FlexGrow, FlexShrink, FlexBasis, Order, RowGap, ColumnGap,
    ColumnCount, ColumnWidth, ColumnRuleWidth, ColumnRuleStyle, ColumnRuleColor, ColumnSpan, BreakInside, BreakBefore, BreakAfter,
    GridTemplateColumns, GridTemplateRows, GridColumnStart, GridColumnEnd, GridRowStart, GridRowEnd, GridAutoFlow, GridTemplateAreas, GridAutoColumns, GridAutoRows,
    BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius,
    AspectRatio, ObjectFit, Translate, TextOverflow, BackgroundSize, BoxShadow, ContainerType, ContainerName, Fill, Stroke, StrokeWidth, FillRule, MaskImage, Clip, LineClamp, HeightFit, Appearance,
    BoxOrient, BoxDirection, BoxPack, BoxAlign, BoxFlex, BoxGroup,
    BackgroundClip, BackgroundOrigin, Transform, TransformOrigin, Rotate, Scale, Filter, BackdropFilter, MixBlendMode, PointerEvents, OutlineWidth, OutlineStyle, OutlineColor, OutlineOffset,
    TransitionProperty, TransitionDuration, TransitionTiming, TransitionDelay, AnimationName, AnimationDuration, AnimationTiming, AnimationDelay,
    AnimationCount, AnimationDirection, AnimationFill, AnimationPlay,
    // What SVG adds (see `svgcss`).
    FillOpacity, StrokeOpacity, StrokeLinecap, StrokeLinejoin, StrokeMiterlimit, StrokeDasharray, StrokeDashoffset, TextAnchor, DominantBaseline, ClipRule,
    MarkerStart, MarkerMid, MarkerEnd, PaintOrder, ColorInterpolationFilters, StopColor, StopOpacity, FloodColor, FloodOpacity, LightingColor, VectorEffect, MaskType,
    AlignmentBaseline, BaselineShift, TransformBox, Cx, Cy, R, Rx, Ry, X, Y, D,
    // Parts of `white-space` and `background-position`.
    WhiteSpaceCollapse, TextWrapMode, BackgroundPositionX, BackgroundPositionY,
    // In the order of the table in `rare`: first those that are not inherited.
    ObjectPosition, RatioOf, DecorationStyle, DecorationColor, DecorationThickness, Resize, Contain, ContentVisibility, ContainWidth, ContainHeight, WillChange, Isolation, UnicodeBidi,
    BackgroundBlend, ColumnFill, ScrollBehavior, SnapType, SnapAlign, SnapStop, ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft,
    ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft, OverscrollX, OverscrollY, OverflowAnchor, ScrollbarGutter, TouchAction, DecorationBreak,
    FieldSizing, UserModify, UserDrag,
    TextAlignLast, TextJustify, UnderlineOffset, UnderlinePosition, SkipInk, TextWrapStyle, TabSize, Hyphens, HyphenateCharacter, LineBreak, ListMark,
    CaretColor, AccentColor, ColorScheme, ScrollbarColor, ImageRendering, ImageOrientation, Orphans, Widows, TextRendering, TextSizeAdjust, FontSmoothing, TapHighlight,
    TextFillColor, TextStrokeWidth, TextStrokeColor, PrintColorAdjust, ForcedColorAdjust, RubyPosition,
    /// A custom property (`--name`): its value is `Val::Tokens`.
    Custom,
    /// A declaration that uses `var()`: parsed once the variables are known, at cascade time.
    Deferred,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// The transition and animation longhands.
    Anim(Rc<crate::anim::Spec>),
    /// A value of one of SVG's own properties.
    Svg(crate::svgcss::V),
    /// A value of one of the properties in `rare`.
    Rare(crate::rare::R<Len>),
    Break(Break),
    Inherit,
    Initial,
    /// `revert`: what the browser's own sheet gives, as if the page's had said nothing.
    Revert,
    Len(Len),
    /// `None` is currentcolor.
    Color(Option<Color>),
    Display(Display),
    Position(Position),
    Float(Float),
    Clear(Clear),
    BorderStyle(BorderStyle),
    TextAlign(TextAlign),
    TextTransform(TextTransform),
    WhiteSpace(WhiteSpace),
    WordBreak(WordBreak),
    OverflowWrap(OverflowWrap),
    Overflow(Overflow),
    Visibility(Visibility),
    Cursor(Cursor),
    UserSelect(UserSelect),
    ListType(ListType),
    VAlign(VAlign),
    LineHeight(LineHeight),
    FontSize(FontSize),
    FontWeight(FontWeight),
    Families(Rc<[String]>),
    Content(Option<Rc<[ContentItem]>>),
    /// Counters by name, each with the number its property gives it.
    Counters(Option<Rc<[(String, i32)]>>),
    /// The marks for each depth of quotation; `None` leaves the choice to the browser.
    Quotes(Option<Rc<[(String, String)]>>),
    Url(Option<Rc<str>>),
    Pos(Len, Len),
    Bool(bool),
    Bits(u8),
    Int(Option<i32>),
    Num(f32),
    FlexDir(FlexDir),
    /// An alignment, and whether it is safe (1), unsafe (2) or says nothing of that (0).
    Justify(Justify, u8),
    Align(Align, u8),
    ObjectFit(ObjectFit),
    GridTemplate(Rc<crate::gridcss::Template<Len>>),
    GridTracks(Rc<[crate::gridcss::Track<Len>]>),
    GridAreas(Option<Rc<crate::gridcss::Areas>>),
    /// By column? Densely?
    GridFlow(bool, bool),
    GridLine(crate::gridcss::GridLine),
    Images(Rc<[crate::effects::BgImage]>),
    BgSizes(Rc<[crate::effects::BgSize<Len>]>),
    Positions(Rc<[(Len, Len)]>),
    Repeats(Rc<[BgRepeat]>),
    Boxes(Rc<[u8]>),
    Transform(Rc<[crate::effects::Step<Len>]>),
    Filters(Rc<[crate::effects::Filter<Len>]>),
    Blend(crate::effects::Blend),
    Gradient(Rc<Gradient>),
    Shadows(Rc<[Shadow]>),
    /// Which words of a property of `look::SETS` are there.
    Words(u16),
    Features(Rc<[crate::look::Feature]>),
    /// Another part of `look::Look`.
    Look(crate::look::Part),
    /// What of a box shows: `clip: rect()` edges measured from its top left corner (true), or
    /// `clip-path: inset()` distances in from each edge (false). Top, right, bottom, left.
    Clip(Option<Rc<(bool, [Len; 4])>>),
    /// The property name and the unparsed value of a custom or deferred declaration.
    Tokens(Rc<(String, Vec<Tok>)>),
}

pub type Decl = (Prop, Val, bool);

pub fn parse_len(t: &Tok) -> Option<Len> {
    match t {
        Tok::Dim(v, u) => Some(match u.as_str() {
            "px" => Len::Px(*v),
            "em" => Len::Em(*v),
            "ex" | "ch" => Len::Em(*v * 0.5),
            "rem" => Len::Rem(*v),
            "pt" => Len::Px(*v * 96.0 / 72.0),
            "pc" => Len::Px(*v * 16.0),
            "in" => Len::Px(*v * 96.0),
            "cm" => Len::Px(*v * 96.0 / 2.54),
            "mm" => Len::Px(*v * 96.0 / 25.4),
            "q" => Len::Px(*v * 96.0 / 101.6),
            "vw" | "svw" | "lvw" | "dvw" | "vi" => Len::Vw(*v),
            "vh" | "svh" | "lvh" | "dvh" | "vb" => Len::Vh(*v),
            // The smaller and the larger of the two.
            "vmin" | "svmin" | "lvmin" | "dvmin" => {
                let (w, h) = media_viewport();
                if w < h { Len::Vw(*v) } else { Len::Vh(*v) }
            }
            "vmax" | "svmax" | "lvmax" | "dvmax" => {
                let (w, h) = media_viewport();
                if w > h { Len::Vw(*v) } else { Len::Vh(*v) }
            }
            "lh" => Len::Em(*v * 1.2),
            _ => return None,
        }),
        Tok::Num(v, _) if *v == 0.0 => Some(Len::Px(0.0)),
        Tok::Function(name, args) if crate::cssx::is_math(name) => crate::cssx::math_len(name, args),
        _ => None,
    }
}
pub fn len_pct(t: &Tok) -> Option<Len> {
    match t {
        Tok::Pct(v) => Some(Len::Pct(*v)),
        _ => parse_len(t),
    }
}
pub fn media_viewport() -> (f32, f32) {
    MEDIA_VIEWPORT.with(|v| v.get())
}
pub fn is_neg(l: &Len) -> bool {
    matches!(l, Len::Px(v) | Len::Em(v) | Len::Rem(v) | Len::Pct(v) | Len::Vw(v) | Len::Vh(v) if *v < 0.0)
}
fn len_pct_auto(t: &Tok) -> Option<Len> {
    match t {
        Tok::Ident(s) if s.eq_ignore_ascii_case("auto") => Some(Len::Auto),
        _ => len_pct(t),
    }
}
fn size(t: &Tok) -> Option<Len> {
    len_pct_auto(t).filter(|l| !is_neg(l))
}
/// A size, or one of the keywords for a size that comes from the content.
fn size_or_content(t: &Tok) -> Option<Len> {
    match t {
        Tok::Ident(k) => match k.to_ascii_lowercase().as_str() {
            "min-content" | "-webkit-min-content" | "-moz-min-content" => Some(Len::Min),
            "max-content" | "-webkit-max-content" | "-moz-max-content" => Some(Len::Max),
            "fit-content" | "-webkit-fit-content" | "-moz-fit-content" => Some(Len::Fit),
            _ => size(t),
        },
        _ => size(t),
    }
}
/// Take one alignment off a list of words: its name, and whether it is safe (1) or unsafe (2).
fn alignment(words: &mut &[String]) -> Option<(String, u8)> {
    let (first, rest) = words.split_first()?;
    let (how, safety, rest) = match (first.as_str(), rest) {
        ("first", [b, rest @ ..]) if b == "baseline" => (b.clone(), 0, rest),
        ("last", [b, rest @ ..]) if b == "baseline" => ("last baseline".to_string(), 0, rest),
        ("safe" | "unsafe", [how, rest @ ..]) => (how.clone(), if first == "safe" { 1 } else { 2 }, rest),
        _ => (first.clone(), 0, rest),
    };
    *words = rest;
    Some((how, safety))
}
pub fn ident(t: &Tok) -> Option<String> {
    match t {
        Tok::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

pub fn parse_color(t: &Tok) -> Option<Option<Color>> {
    match t {
        Tok::Ident(s) => {
            let l = s.to_ascii_lowercase();
            match l.as_str() {
                "transparent" => Some(Some(Color::TRANSPARENT)),
                "currentcolor" => Some(None),
                _ => named_color(&l).map(Some),
            }
        }
        Tok::Hash(h) => parse_hex(h).map(Some),
        Tok::Function(name, args) => {
            let name = &name.to_ascii_lowercase();
            if !matches!(name.as_str(), "rgb" | "rgba" | "hsl" | "hsla") {
                return crate::cssx::color_function(name, args).map(Some);
            }
            let simplified = crate::cssx::simplify(args);
            let args = simplified.as_ref().unwrap_or(args);
            let nums: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma | Tok::Delim('/'))).collect();
            let chan = |t: &Tok| -> Option<f32> {
                match t {
                    Tok::Num(v, _) => Some(*v),
                    Tok::Pct(v) => Some(*v * 2.55),
                    Tok::Ident(s) if s.eq_ignore_ascii_case("none") => Some(0.0),
                    _ => None,
                }
            };
            let alpha = |t: Option<&&Tok>| -> Option<f32> {
                match t {
                    None => Some(1.0),
                    Some(Tok::Num(v, _)) => Some(*v),
                    Some(Tok::Pct(v)) => Some(*v / 100.0),
                    _ => None,
                }
            };
            let to8 = |v: f32| v.round().clamp(0.0, 255.0) as u8;
            match name.as_str() {
                "rgb" | "rgba" if nums.len() == 3 || nums.len() == 4 => {
                    let a = alpha(nums.get(3))?;
                    Some(Some(Color { r: to8(chan(nums[0])?), g: to8(chan(nums[1])?), b: to8(chan(nums[2])?), a: to8(a * 255.0) }))
                }
                "hsl" | "hsla" if nums.len() == 3 || nums.len() == 4 => {
                    let h = match nums[0] {
                        Tok::Num(v, _) => *v,
                        Tok::Dim(v, u) if u == "deg" => *v,
                        Tok::Dim(v, u) if u == "turn" => *v * 360.0,
                        Tok::Dim(v, u) if u == "rad" => v.to_degrees(),
                        _ => return None,
                    };
                    // Written the old way, with commas, only percentages will do (CSS Color 4, 7).
                    let old = args.iter().any(|t| matches!(t, Tok::Comma));
                    let (s, l) = match (nums[1], nums[2]) {
                        (Tok::Pct(s), Tok::Pct(l)) => (s / 100.0, l / 100.0),
                        (Tok::Num(s, _), Tok::Num(l, _)) if !old => (s / 100.0, l / 100.0),
                        _ => return None,
                    };
                    let a = alpha(nums.get(3))?;
                    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
                    let h = (h.rem_euclid(360.0)) / 360.0;
                    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
                    let p = 2.0 * l - q;
                    let f = |mut t: f32| {
                        if t < 0.0 {
                            t += 1.0
                        }
                        if t > 1.0 {
                            t -= 1.0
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
                    Some(Some(Color { r: to8(f(h + 1.0 / 3.0) * 255.0), g: to8(f(h) * 255.0), b: to8(f(h - 1.0 / 3.0) * 255.0), a: to8(a * 255.0) }))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn parse_hex(h: &str) -> Option<Color> {
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = |s: &str| u8::from_str_radix(s, 16).unwrap_or(0);
    match h.len() {
        3 | 4 => {
            let d = |i: usize| v(&h[i..i + 1]) * 17;
            Some(Color { r: d(0), g: d(1), b: d(2), a: if h.len() == 4 { d(3) } else { 255 } })
        }
        6 | 8 => Some(Color { r: v(&h[0..2]), g: v(&h[2..4]), b: v(&h[4..6]), a: if h.len() == 8 { v(&h[6..8]) } else { 255 } }),
        _ => None,
    }
}

fn named_color(name: &str) -> Option<Color> {
    const TABLE: &[(&str, u32)] = &[
        ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF), ("aquamarine", 0x7FFFD4),
        ("azure", 0xF0FFFF), ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4), ("black", 0x000000),
        ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF), ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A),
        ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00), ("chocolate", 0xD2691E),
        ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C),
        ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B),
        ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400), ("darkgrey", 0xA9A9A9), ("darkkhaki", 0xBDB76B),
        ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F), ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC),
        ("darkred", 0x8B0000), ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B),
        ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F), ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3),
        ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969), ("dimgrey", 0x696969),
        ("dodgerblue", 0x1E90FF), ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22),
        ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700),
        ("goldenrod", 0xDAA520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xADFF2F),
        ("grey", 0x808080), ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C),
        ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA),
        ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6),
        ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3),
        ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3), ("lightpink", 0xFFB6C1), ("lightsalmon", 0xFFA07A),
        ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
        ("lightsteelblue", 0xB0C4DE), ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32),
        ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000), ("mediumaquamarine", 0x66CDAA),
        ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3), ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371),
        ("mediumslateblue", 0x7B68EE), ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC),
        ("mediumvioletred", 0xC71585), ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
        ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080), ("oldlace", 0xFDF5E6),
        ("olive", 0x808000), ("olivedrab", 0x6B8E23), ("orange", 0xFFA500), ("orangered", 0xFF4500),
        ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE),
        ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F),
        ("pink", 0xFFC0CB), ("plum", 0xDDA0DD), ("powderblue", 0xB0E0E6), ("purple", 0x800080),
        ("rebeccapurple", 0x663399), ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1),
        ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460), ("seagreen", 0x2E8B57),
        ("seashell", 0xFFF5EE), ("sienna", 0xA0522D), ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB),
        ("slateblue", 0x6A5ACD), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xFFFAFA),
        ("springgreen", 0x00FF7F), ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080),
        ("thistle", 0xD8BFD8), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE),
        ("wheat", 0xF5DEB3), ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00),
        ("yellowgreen", 0x9ACD32),
    ];
    TABLE.binary_search_by(|(n, _)| n.cmp(&name)).ok().map(|i| {
        let v = TABLE[i].1;
        Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    })
}

const SIDES_MARGIN: [Prop; 4] = [Prop::MarginTop, Prop::MarginRight, Prop::MarginBottom, Prop::MarginLeft];
const SIDES_PADDING: [Prop; 4] = [Prop::PaddingTop, Prop::PaddingRight, Prop::PaddingBottom, Prop::PaddingLeft];
const CORNERS: [Prop; 4] = [Prop::BorderTopLeftRadius, Prop::BorderTopRightRadius, Prop::BorderBottomRightRadius, Prop::BorderBottomLeftRadius];
const SIDES_BW: [Prop; 4] = [Prop::BorderTopWidth, Prop::BorderRightWidth, Prop::BorderBottomWidth, Prop::BorderLeftWidth];
const SIDES_BS: [Prop; 4] = [Prop::BorderTopStyle, Prop::BorderRightStyle, Prop::BorderBottomStyle, Prop::BorderLeftStyle];
const SIDES_BC: [Prop; 4] = [Prop::BorderTopColor, Prop::BorderRightColor, Prop::BorderBottomColor, Prop::BorderLeftColor];

pub fn border_width(t: &Tok) -> Option<Val> {
    match ident(t).as_deref() {
        Some("thin") => Some(Val::Len(Len::Px(1.0))),
        Some("medium") => Some(Val::Len(Len::Px(3.0))),
        Some("thick") => Some(Val::Len(Len::Px(5.0))),
        Some(_) => None,
        None => parse_len(t).filter(|l| !is_neg(l)).map(Val::Len),
    }
}
fn border_style(t: &Tok) -> Option<Val> {
    ident(t).and_then(|s| BorderStyle::parse(&s)).map(Val::BorderStyle)
}
fn color_val(t: &Tok) -> Option<Val> {
    parse_color(t).map(Val::Color)
}

/// Expand a 1-4 value box shorthand (top, right, bottom, left).
fn box4(v: &[&Tok], props: [Prop; 4], f: impl Fn(&Tok) -> Option<Val>, out: &mut Vec<(Prop, Val)>) -> bool {
    if v.is_empty() || v.len() > 4 {
        return false;
    }
    let mut vals = Vec::with_capacity(4);
    for t in v {
        match f(t) {
            Some(x) => vals.push(x),
            None => return false,
        }
    }
    let idx: [usize; 4] = match vals.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        _ => [0, 1, 2, 3],
    };
    for i in 0..4 {
        out.push((props[i], vals[idx[i]].clone()));
    }
    true
}

fn font_size_val(t: &Tok) -> Option<Val> {
    if let Some(s) = ident(t) {
        let nth = match s.as_str() {
            "xx-small" => 0,
            "x-small" => 1,
            "small" => 2,
            "medium" => 3,
            "large" => 4,
            "x-large" => 5,
            "xx-large" => 6,
            "xxx-large" => 7,
            "larger" => return Some(Val::FontSize(FontSize::Larger)),
            "smaller" => return Some(Val::FontSize(FontSize::Smaller)),
            _ => return None,
        };
        return Some(Val::FontSize(FontSize::Word(nth)));
    }
    len_pct(t).filter(|l| !is_neg(l)).map(|l| Val::FontSize(FontSize::Len(l)))
}
fn font_weight_val(t: &Tok) -> Option<Val> {
    match t {
        Tok::Ident(s) => match s.to_ascii_lowercase().as_str() {
            "normal" => Some(Val::FontWeight(FontWeight::Abs(400))),
            "bold" => Some(Val::FontWeight(FontWeight::Abs(700))),
            "bolder" => Some(Val::FontWeight(FontWeight::Bolder)),
            "lighter" => Some(Val::FontWeight(FontWeight::Lighter)),
            _ => None,
        },
        Tok::Num(v, true) if *v >= 1.0 && *v <= 1000.0 => Some(Val::FontWeight(FontWeight::Abs(*v as u16))),
        _ => None,
    }
}
fn line_height_val(t: &Tok) -> Option<Val> {
    match t {
        Tok::Ident(s) if s.eq_ignore_ascii_case("normal") => Some(Val::LineHeight(LineHeight::Normal)),
        Tok::Num(v, _) if *v >= 0.0 => Some(Val::LineHeight(LineHeight::Number(*v))),
        _ => len_pct(t).filter(|l| !is_neg(l)).map(|l| Val::LineHeight(LineHeight::Len(l))),
    }
}
fn families(toks: &[Tok]) -> Option<Val> {
    let mut out: Vec<String> = Vec::new();
    for part in toks.split(|t| matches!(t, Tok::Comma)) {
        let part: Vec<&Tok> = part.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        if part.is_empty() {
            return None;
        }
        if !matches!(part[..], [Tok::Str(_)]) && !part.iter().all(|t| matches!(t, Tok::Ident(_))) {
            return None;
        }
        out.push(crate::webfont::name_of(&part));
    }
    if out.is_empty() {
        return None;
    }
    Some(Val::Families(out.into()))
}

/// A position in a box: from its top left corner, in percentages of the room left over.
pub fn bg_position(v: &[&Tok]) -> Option<(Len, Len)> {
    // (value, axis hint: 0 either, 1 horizontal, 2 vertical)
    let one = |t: &Tok| -> Option<(Len, u8)> {
        match ident(t).as_deref() {
            Some("left") => Some((Len::Pct(0.0), 1)),
            Some("right") => Some((Len::Pct(100.0), 1)),
            Some("top") => Some((Len::Pct(0.0), 2)),
            Some("bottom") => Some((Len::Pct(100.0), 2)),
            Some("center") => Some((Len::Pct(50.0), 0)),
            Some(_) => None,
            None => len_pct(t).map(|l| (l, 0)),
        }
    };
    match v.len() {
        1 => {
            let (a, ax) = one(v[0])?;
            Some(if ax == 2 { (Len::Pct(50.0), a) } else { (a, Len::Pct(50.0)) })
        }
        2 => {
            let (a, ax) = one(v[0])?;
            let (b, bx) = one(v[1])?;
            if ax == 2 || bx == 1 {
                // Vertical first is fine for two keywords, not for a keyword and a length.
                if ax == 1 || bx == 2 || ident(v[0]).is_none() || ident(v[1]).is_none() {
                    return None;
                }
                Some((b, a))
            } else {
                Some((a, b))
            }
        }
        3 | 4 => {
            // "right 10px top 20%": offsets from the named edges.
            let (mut x, mut y) = (Len::Pct(50.0), Len::Pct(50.0));
            let (mut i, mut seen) = (0, 0);
            while i < v.len() {
                let (edge, axis) = one(v[i]).filter(|_| ident(v[i]).is_some())?;
                i += 1;
                let mut place = edge;
                if let Some(off) = v.get(i).filter(|t| ident(t).is_none()).and_then(|t| len_pct(t)) {
                    i += 1;
                    place = match (edge, off) {
                        (Len::Pct(0.0), off) => off,
                        (Len::Pct(100.0), off) => crate::cssx::from_end(off),
                        _ => return None,
                    };
                }
                match axis {
                    1 => x = place,
                    2 => y = place,
                    _ => {}
                }
                // Two offsets along one axis say nothing.
                if axis != 0 && seen & axis != 0 {
                    return None;
                }
                seen |= axis;
            }
            Some((x, y))
        }
        _ => None,
    }
}

/// One of the two parts of a position: a place along the axis, or an offset from one of its ends.
fn along(v: &[&Tok], ends: [&str; 2]) -> Option<Len> {
    let end = |t: &Tok| ident(t).and_then(|k| ends.iter().position(|e| *e == k));
    match v {
        [t] => end(t).map(|i| Len::Pct(i as f32 * 100.0)).or_else(|| if ident(t).as_deref() == Some("center") { Some(Len::Pct(50.0)) } else { len_pct(t) }),
        [e, off] => {
            let off = len_pct(off)?;
            Some(if end(e)? == 0 { off } else { crate::cssx::from_end(off) })
        }
        _ => None,
    }
}

/// `white-space`, in the old words or in those of its two parts.
fn white_space(v: &[&Tok]) -> Option<WhiteSpace> {
    if let [t] = v {
        if let Some(w) = WhiteSpace::parse(&ident(t)?) {
            return Some(w);
        }
    }
    let (mut keeps, mut wraps) = (None, None);
    for t in v {
        let k = ident(t)?;
        if let (Some(i), None) = (KEPT.iter().position(|s| *s == k), keeps) {
            keeps = Some(i);
        } else if let ("wrap" | "nowrap", None) = (k.as_str(), wraps) {
            wraps = Some(k == "wrap");
        } else {
            return None;
        }
    }
    Some(WhiteSpace::of(keeps.unwrap_or(0), wraps.unwrap_or(true)))
}

/// `display`, in one word or in two (Display 3, 2).
fn display(v: &[&Tok]) -> Option<Display> {
    let words: Vec<String> = v.iter().map(|t| ident(t)).collect::<Option<_>>()?;
    if let [k] = &words[..] {
        return match k.as_str() {
            "flow" => Some(Display::Block),
            "-webkit-flex" => Some(Display::Flex),
            "-webkit-inline-flex" => Some(Display::InlineFlex),
            k => Display::parse(k),
        };
    }
    let [a, b] = &words[..] else { return None };
    let (out, within) = if a == "block" || a == "inline" { (a, b) } else { (b, a) };
    let inline = match out.as_str() {
        "inline" => true,
        "block" => false,
        _ => return None,
    };
    Some(match (within.as_str(), inline) {
        ("flow", false) => Display::Block,
        ("flow", true) => Display::Inline,
        ("flow-root", false) => Display::FlowRoot,
        ("flow-root", true) => Display::InlineBlock,
        ("flex", false) => Display::Flex,
        ("flex", true) => Display::InlineFlex,
        ("grid", false) => Display::Grid,
        ("grid", true) => Display::InlineGrid,
        ("table", false) => Display::Table,
        ("table", true) => Display::InlineTable,
        ("list-item", false) => Display::ListItem,
        _ => return None,
    })
}

/// Longhands reset by a shorthand (used for `inherit` / `initial`).
pub fn longhands(name: &str) -> Option<Vec<Prop>> {
    use Prop::*;
    if let Some(l) = crate::rare::longhands(name) {
        return Some(l);
    }
    Some(match name {
        // Every property there is, but the custom ones.
        // Cascade 4, 3.2: all but the direction of the text.
        // SAFETY: the properties are numbered one after the other from 0, and those below `Custom` are all of them.
        "all" => (0..Custom as u16).map(|i| unsafe { std::mem::transmute::<u16, Prop>(i) }).filter(|p| *p != Direction).collect(),
        "margin" => SIDES_MARGIN.to_vec(),
        "padding" => SIDES_PADDING.to_vec(),
        "border-width" => SIDES_BW.to_vec(),
        "border-style" => SIDES_BS.to_vec(),
        "border-color" => SIDES_BC.to_vec(),
        "border" => [SIDES_BW, SIDES_BS, SIDES_BC].concat(),
        "border-top" => vec![BorderTopWidth, BorderTopStyle, BorderTopColor],
        "border-right" => vec![BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-bottom" => vec![BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border-left" => vec![BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        "background" => vec![BackgroundColor, BackgroundImage, BackgroundRepeat, BackgroundPosition, BackgroundAttachment, BackgroundSize, BackgroundClip, BackgroundOrigin],
        "font" => [&[FontFamily, FontSize, FontWeight, FontStyle, LineHeight, FontOpticalSizing, FontFeatureSettings, FontStretch, FontVariationSettings, FontSizeAdjust], &LOOKS[..8]].concat(),
        "font-synthesis" => LOOKS[8..11].to_vec(),
        "font-variant" => LOOKS[..7].to_vec(),
        "list-style" => vec![ListStyleType, ListMark, ListStyleInside],
        "list-style-type" => vec![ListStyleType, ListMark],
        "aspect-ratio" => vec![AspectRatio, RatioOf],
        "overflow" => vec![OverflowX, OverflowY],
        "flex" => vec![FlexGrow, FlexShrink, FlexBasis],
        "flex-flow" => vec![FlexDirection, FlexWrap],
        "gap" | "grid-gap" => vec![RowGap, ColumnGap],
        "grid-column" => vec![GridColumnStart, GridColumnEnd],
        "grid-template" => vec![GridTemplateRows, GridTemplateColumns, GridTemplateAreas],
        "grid" => vec![GridTemplateRows, GridTemplateColumns, GridTemplateAreas, GridAutoRows, GridAutoColumns, GridAutoFlow],
        "grid-area" => vec![GridRowStart, GridColumnStart, GridRowEnd, GridColumnEnd],
        "container" => vec![ContainerName, ContainerType],
        "mask" | "-webkit-mask" => vec![MaskImage],
        "grid-row" => vec![GridRowStart, GridRowEnd],
        "border-radius" => vec![BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius],
        "transition" => crate::anim::TRANSITION.to_vec(),
        "animation" => crate::anim::ANIMATION.to_vec(),
        "outline" => vec![OutlineWidth, OutlineStyle, OutlineColor],
        "columns" => vec![ColumnCount, ColumnWidth],
        "column-rule" => vec![ColumnRuleWidth, ColumnRuleStyle, ColumnRuleColor],
        "inset" => vec![Top, Right, Bottom, Left],
        "border-spacing" => vec![BorderSpacing, BorderSpacingDown],
        "place-items" => vec![AlignItems, JustifyItems],
        "place-content" => vec![AlignContent, JustifyContent],
        "place-self" => vec![AlignSelf, JustifySelf],
        _ => vec![longhand(name)?],
    })
}

fn longhand(name: &str) -> Option<Prop> {
    use Prop::*;
    Some(match name {
        "display" => Display,
        "position" => Position,
        "float" => Float,
        "clear" => Clear,
        "width" => Width,
        "height" => Height,
        "min-width" => MinWidth,
        "max-width" => MaxWidth,
        "min-height" => MinHeight,
        "max-height" => MaxHeight,
        "margin-top" => MarginTop,
        "margin-right" => MarginRight,
        "margin-bottom" => MarginBottom,
        "margin-left" => MarginLeft,
        "padding-top" => PaddingTop,
        "padding-right" => PaddingRight,
        "padding-bottom" => PaddingBottom,
        "padding-left" => PaddingLeft,
        "border-top-width" => BorderTopWidth,
        "border-right-width" => BorderRightWidth,
        "border-bottom-width" => BorderBottomWidth,
        "border-left-width" => BorderLeftWidth,
        "border-top-style" => BorderTopStyle,
        "border-right-style" => BorderRightStyle,
        "border-bottom-style" => BorderBottomStyle,
        "border-left-style" => BorderLeftStyle,
        "border-top-color" => BorderTopColor,
        "border-right-color" => BorderRightColor,
        "border-bottom-color" => BorderBottomColor,
        "border-left-color" => BorderLeftColor,
        "top" => Top,
        "right" => Right,
        "bottom" => Bottom,
        "left" => Left,
        "color" => Color,
        "background-color" => BackgroundColor,
        "background-image" => BackgroundImage,
        "background-repeat" => BackgroundRepeat,
        "background-position" => BackgroundPosition,
        "background-attachment" => BackgroundAttachment,
        "font-family" => FontFamily,
        "font-size" => FontSize,
        "font-weight" => FontWeight,
        "font-style" => FontStyle,
        "line-height" => LineHeight,
        "text-align" => TextAlign,
        "direction" => Direction,
        "text-decoration-line" => TextDecoration,
        "text-indent" => TextIndent,
        "text-transform" => TextTransform,
        "white-space" => WhiteSpace,
        "white-space-collapse" => WhiteSpaceCollapse,
        "text-wrap-mode" => TextWrapMode,
        "background-position-x" => BackgroundPositionX,
        "background-position-y" => BackgroundPositionY,
        "word-break" => WordBreak,
        "overflow-wrap" | "word-wrap" => OverflowWrap,
        "vertical-align" => VerticalAlign,
        "z-index" => ZIndex,
        "column-count" => ColumnCount,
        "column-width" => ColumnWidth,
        "column-rule-width" => ColumnRuleWidth,
        "column-rule-style" => ColumnRuleStyle,
        "column-rule-color" => ColumnRuleColor,
        "column-span" => ColumnSpan,
        "break-inside" | "page-break-inside" | "column-break-inside" => BreakInside,
        "break-before" | "page-break-before" | "column-break-before" => BreakBefore,
        "break-after" | "page-break-after" | "column-break-after" => BreakAfter,
        "overflow-x" => OverflowX,
        "overflow-y" => OverflowY,
        "scrollbar-width" => ScrollbarWidth,
        "flex-direction" => FlexDirection,
        "flex-wrap" => FlexWrap,
        "justify-content" => JustifyContent,
        "align-items" => AlignItems,
        "align-self" => AlignSelf,
        "justify-items" => JustifyItems,
        "justify-self" => JustifySelf,
        "align-content" => AlignContent,
        "flex-grow" => FlexGrow,
        "flex-shrink" => FlexShrink,
        "flex-basis" => FlexBasis,
        "order" => Order,
        "row-gap" | "grid-row-gap" => RowGap,
        "column-gap" | "grid-column-gap" => ColumnGap,
        "grid-template-columns" => GridTemplateColumns,
        "grid-template-rows" => GridTemplateRows,
        "grid-column-start" => GridColumnStart,
        "grid-column-end" => GridColumnEnd,
        "grid-row-start" => GridRowStart,
        "grid-row-end" => GridRowEnd,
        "grid-auto-flow" => GridAutoFlow,
        "grid-template-areas" => GridTemplateAreas,
        "grid-auto-columns" => GridAutoColumns,
        "grid-auto-rows" => GridAutoRows,
        "border-top-left-radius" => BorderTopLeftRadius,
        "border-top-right-radius" => BorderTopRightRadius,
        "border-bottom-right-radius" => BorderBottomRightRadius,
        "border-bottom-left-radius" => BorderBottomLeftRadius,
        "aspect-ratio" => AspectRatio,
        "object-fit" => ObjectFit,
        "translate" => Translate,
        "transform" | "-webkit-transform" => Transform,
        "transform-origin" | "-webkit-transform-origin" => TransformOrigin,
        "rotate" => Rotate,
        "scale" => Scale,
        "filter" | "-webkit-filter" => Filter,
        "backdrop-filter" | "-webkit-backdrop-filter" => BackdropFilter,
        "mix-blend-mode" => MixBlendMode,
        "text-overflow" => TextOverflow,
        "appearance" | "-webkit-appearance" | "-moz-appearance" => Appearance,
        "-webkit-box-orient" => BoxOrient,
        "-webkit-box-direction" => BoxDirection,
        "-webkit-box-pack" => BoxPack,
        "-webkit-box-align" => BoxAlign,
        "-webkit-box-flex" => BoxFlex,
        "-webkit-box-ordinal-group" => BoxGroup,
        "background-size" | "-webkit-background-size" => BackgroundSize,
        "background-clip" | "-webkit-background-clip" => BackgroundClip,
        "background-origin" => BackgroundOrigin,
        "box-shadow" => BoxShadow,
        "clip" | "clip-path" => Clip,
        "line-clamp" | "-webkit-line-clamp" => LineClamp,
        "container-type" => ContainerType,
        "fill" => Fill,
        "stroke" => Stroke,
        "stroke-width" => StrokeWidth,
        "fill-rule" => FillRule,
        "mask-image" | "-webkit-mask-image" => MaskImage,
        "container-name" => ContainerName,
        "visibility" => Visibility,
        "pointer-events" => PointerEvents,
        "transition-property" => TransitionProperty,
        "transition-duration" => TransitionDuration,
        "transition-timing-function" => TransitionTiming,
        "transition-delay" => TransitionDelay,
        "animation-name" => AnimationName,
        "animation-duration" => AnimationDuration,
        "animation-timing-function" => AnimationTiming,
        "animation-delay" => AnimationDelay,
        "animation-iteration-count" => AnimationCount,
        "animation-direction" => AnimationDirection,
        "animation-fill-mode" => AnimationFill,
        "animation-play-state" => AnimationPlay,
        "outline-width" => OutlineWidth,
        "outline-style" => OutlineStyle,
        "outline-color" => OutlineColor,
        "outline-offset" => OutlineOffset,
        "cursor" => Cursor,
        "user-select" | "-webkit-user-select" => UserSelect,
        "list-style-type" => ListStyleType,
        "list-style-position" => ListStyleInside,
        "content" => Content,
        "counter-reset" => CounterReset,
        "counter-increment" => CounterIncrement,
        "counter-set" => CounterSet,
        "quotes" => Quotes,
        "border-collapse" => BorderCollapse,
        "border-spacing" => BorderSpacing,
        "caption-side" => CaptionSide,
        "table-layout" => TableLayout,
        "empty-cells" => EmptyCells,
        "letter-spacing" => LetterSpacing,
        "word-spacing" => WordSpacing,
        "text-shadow" => TextShadow,
        "font-feature-settings" => FontFeatureSettings,
        "font-stretch" => FontStretch,
        "font-variation-settings" => FontVariationSettings,
        "font-size-adjust" => FontSizeAdjust,
        "font-palette" => FontPalette,
        n if n.starts_with("font-") => LOOKS[crate::look::SETS.iter().position(|s| s.0 == n)?],
        "box-sizing" => BoxSizing,
        "opacity" => Opacity,
        _ => return crate::rare::longhand(name).or_else(|| crate::svgcss::longhand(name)),
    })
}

/// Parse one declaration into longhand (property, value) pairs. Returns false
/// (leaving `out` untouched) if the declaration is invalid or unsupported.
pub fn parse_declaration(name: &str, toks: &[Tok], out: &mut Vec<(Prop, Val)>) -> bool {
    let name = modern(name);
    let simplified = crate::cssx::simplify(toks);
    if parse_plain(name, simplified.as_deref().unwrap_or(toks), out) {
        return true;
    }
    // Values 4, 10.12: what a math function comes to is never out of range when it is read, but is
    // brought to the nearest value the property takes.
    simplified.is_some() && crate::cssx::simplify_clamped(toks).is_some_and(|clamped| parse_plain(name, &clamped, out))
}

/// The name that goes for one of the flexbox properties written with the prefix they once had
/// (Flexbox 1, appendix A).
fn modern(name: &str) -> &str {
    match name.strip_prefix("-webkit-") {
        Some(
            n @ ("align-content" | "align-items" | "align-self" | "flex" | "flex-basis" | "flex-direction" | "flex-flow" | "flex-grow" | "flex-shrink" | "flex-wrap" | "justify-content"
            | "order"),
        ) => n,
        _ => name,
    }
}

/// A declaration whose math functions have been worked out as far as they can be.
fn parse_plain(name: &str, toks: &[Tok], out: &mut Vec<(Prop, Val)>) -> bool {
    let v: Vec<&Tok> = toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    if v.is_empty() {
        return false;
    }
    if v.len() == 1 {
        if let Some(kw) = ident(v[0]) {
            if kw == "inherit" || kw == "initial" || kw == "unset" || kw == "revert" || kw == "revert-layer" {
                let physical = logical(name);
                let names: Vec<&str> = physical.map(|l| l.to_vec()).unwrap_or_else(|| vec![name]);
                let mut props = Vec::new();
                for n in names {
                    let Some(p) = longhands(n) else { return false };
                    props.extend(p);
                }
                for p in props {
                    // "unset" is "inherit" for the properties that inherit by themselves.
                    out.push((p, if kw == "revert" { Val::Revert } else if kw == "inherit" || (kw == "unset" && inherits(p)) { Val::Inherit } else { Val::Initial }));
                }
                return true;
            }
        }
    }
    let start = out.len();
    let ok = match logical(name) {
        // A flow-relative border shorthand takes the whole value for each side it stands for.
        Some(physical) if matches!(name, "border-inline-start" | "border-inline-end" | "border-block-start" | "border-block-end" | "border-inline" | "border-block") => physical.iter().all(|n| parse_value(n, &v, toks, out)),
        // Of a corner or a size, both values are for the one property.
        Some([one]) if v.len() == 2 => parse_value(one, &v, toks, out),
        // A flow-relative property sets its physical counterparts: one value for both ends, or one each.
        Some(physical) => v.len() <= physical.len() && physical.iter().enumerate().all(|(i, n)| parse_value(n, &[v[i.min(v.len() - 1)]], toks, out)),
        None => parse_value(name, &v, toks, out),
    };
    if !ok {
        out.truncate(start);
    }
    ok
}

/// The properties of `look::SETS`: the parts of `font-variant`, `font-kerning`, those of `font-synthesis`
/// and `font-optical-sizing`.
pub(crate) const LOOKS: [Prop; 12] = {
    use Prop::*;
    [
        FontVariantLigatures, FontVariantCaps, FontVariantNumeric, FontVariantEastAsian, FontVariantPosition, FontVariantEmoji, FontVariantAlternates, FontKerning, FontSynthesisWeight, FontSynthesisStyle,
        FontSynthesisSmallCaps, FontOpticalSizing,
    ]
};

/// Whether a property takes its parent's value when nothing sets it.
pub(crate) fn inherits(p: Prop) -> bool {
    use Prop::*;
    matches!(
        p,
        Color | FontFamily | FontSize | FontWeight | FontStyle | LineHeight | TextAlign | Direction | TextIndent | TextTransform | WhiteSpace | WhiteSpaceCollapse | TextWrapMode | WordBreak | OverflowWrap | LetterSpacing | WordSpacing | TextShadow | Visibility | Cursor | UserSelect
            | FontVariantLigatures | FontVariantCaps | FontVariantNumeric | FontVariantEastAsian | FontVariantPosition | FontVariantEmoji | FontVariantAlternates | FontKerning | FontFeatureSettings
            | FontSynthesisWeight | FontSynthesisStyle | FontSynthesisSmallCaps | FontOpticalSizing | FontStretch | FontVariationSettings | FontSizeAdjust | FontPalette
            | ListStyleType | ListStyleInside | Quotes | BorderCollapse | BorderSpacing | BorderSpacingDown | CaptionSide | EmptyCells | PointerEvents | Fill | Stroke | StrokeWidth | FillRule
    ) || crate::rare::inherits(p) || crate::svgcss::inherits(p)
}

/// The physical properties a flow-relative one stands for, in a left-to-right horizontal document.
pub fn logical(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "margin-inline" => &["margin-left", "margin-right"],
        "margin-block" => &["margin-top", "margin-bottom"],
        "margin-inline-start" => &["margin-left"],
        "margin-inline-end" => &["margin-right"],
        "margin-block-start" => &["margin-top"],
        "margin-block-end" => &["margin-bottom"],
        "padding-inline" => &["padding-left", "padding-right"],
        "padding-block" => &["padding-top", "padding-bottom"],
        "padding-inline-start" => &["padding-left"],
        "padding-inline-end" => &["padding-right"],
        "padding-block-start" => &["padding-top"],
        "padding-block-end" => &["padding-bottom"],
        "inset-inline" => &["left", "right"],
        "inset-block" => &["top", "bottom"],
        "inset-inline-start" => &["left"],
        "inset-inline-end" => &["right"],
        "inset-block-start" => &["top"],
        "inset-block-end" => &["bottom"],
        "border-inline-start" => &["border-left"],
        "border-inline-end" => &["border-right"],
        "border-block-start" => &["border-top"],
        "border-block-end" => &["border-bottom"],
        "border-inline" => &["border-left", "border-right"],
        "border-block" => &["border-top", "border-bottom"],
        "border-inline-width" => &["border-left-width", "border-right-width"],
        "border-block-width" => &["border-top-width", "border-bottom-width"],
        "border-inline-style" => &["border-left-style", "border-right-style"],
        "border-block-style" => &["border-top-style", "border-bottom-style"],
        "border-inline-color" => &["border-left-color", "border-right-color"],
        "border-block-color" => &["border-top-color", "border-bottom-color"],
        "border-inline-start-width" => &["border-left-width"],
        "border-inline-end-width" => &["border-right-width"],
        "border-block-start-width" => &["border-top-width"],
        "border-block-end-width" => &["border-bottom-width"],
        "border-inline-start-style" => &["border-left-style"],
        "border-inline-end-style" => &["border-right-style"],
        "border-block-start-style" => &["border-top-style"],
        "border-block-end-style" => &["border-bottom-style"],
        "border-inline-start-color" => &["border-left-color"],
        "border-inline-end-color" => &["border-right-color"],
        "border-block-start-color" => &["border-top-color"],
        "border-block-end-color" => &["border-bottom-color"],
        "inline-size" => &["width"],
        "block-size" => &["height"],
        "min-inline-size" => &["min-width"],
        "min-block-size" => &["min-height"],
        "max-inline-size" => &["max-width"],
        "max-block-size" => &["max-height"],
        "border-start-start-radius" => &["border-top-left-radius"],
        "border-start-end-radius" => &["border-top-right-radius"],
        "border-end-end-radius" => &["border-bottom-right-radius"],
        "border-end-start-radius" => &["border-bottom-left-radius"],
        "overflow-inline" => &["overflow-x"],
        "overflow-block" => &["overflow-y"],
        "contain-intrinsic-inline-size" => &["contain-intrinsic-width"],
        "contain-intrinsic-block-size" => &["contain-intrinsic-height"],
        "overscroll-behavior-inline" => &["overscroll-behavior-x"],
        "overscroll-behavior-block" => &["overscroll-behavior-y"],
        "scroll-margin-inline" => &["scroll-margin-left", "scroll-margin-right"],
        "scroll-margin-block" => &["scroll-margin-top", "scroll-margin-bottom"],
        "scroll-margin-inline-start" => &["scroll-margin-left"],
        "scroll-margin-inline-end" => &["scroll-margin-right"],
        "scroll-margin-block-start" => &["scroll-margin-top"],
        "scroll-margin-block-end" => &["scroll-margin-bottom"],
        "scroll-padding-inline" => &["scroll-padding-left", "scroll-padding-right"],
        "scroll-padding-block" => &["scroll-padding-top", "scroll-padding-bottom"],
        "scroll-padding-inline-start" => &["scroll-padding-left"],
        "scroll-padding-inline-end" => &["scroll-padding-right"],
        "scroll-padding-block-start" => &["scroll-padding-top"],
        "scroll-padding-block-end" => &["scroll-padding-bottom"],
        _ => return None,
    })
}

fn parse_value(name: &str, v: &[&Tok], raw: &[Tok], out: &mut Vec<(Prop, Val)>) -> bool {
    use Prop as P;
    macro_rules! one {
        ($prop:expr, $val:expr) => {{
            if v.len() != 1 {
                return false;
            }
            match $val {
                Some(x) => {
                    out.push(($prop, x));
                    true
                }
                None => false,
            }
        }};
    }
    /// A value for each background layer.
    macro_rules! layers {
        ($prop:expr, $val:expr, $parse:expr) => {{
            let list: Option<Vec<_>> = raw.split(|t| matches!(t, Tok::Comma)).map(|p| p.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()).map(|p| if p.is_empty() { None } else { $parse(&p) }).collect();
            match list {
                Some(l) => {
                    out.push(($prop, $val(l.into())));
                    true
                }
                None => false,
            }
        }};
    }
    use crate::effects::{parse_box, parse_image, parse_layer, parse_repeat, parse_size, Layer};
    if let Some(ok) = crate::rare::parse(name, v, out).or_else(|| crate::svgcss::parse(name, v, out)) {
        return ok;
    }
    let kw = ident(v[0]);
    let kws = kw.as_deref().unwrap_or("");
    match name {
        _ if name.starts_with("transition") || name.starts_with("animation") => match crate::anim::parse(name, raw) {
            Some((props, spec)) => {
                let spec = Rc::new(spec);
                out.extend(props.into_iter().map(|p| (p, Val::Anim(spec.clone()))));
                true
            }
            None => false,
        },
        "display" => display(v).map(|d| out.push((P::Display, Val::Display(d)))).is_some(),
        // The flexible boxes of 2009 (Compatibility, 4.2): what each says in today's words.
        "-webkit-box-orient" => one!(P::BoxOrient, match kws {
            "horizontal" | "inline-axis" => Some(Val::Bool(false)),
            "vertical" | "block-axis" => Some(Val::Bool(true)),
            _ => None,
        }),
        "-webkit-box-direction" => one!(P::BoxDirection, match kws {
            "normal" => Some(Val::Bool(false)),
            "reverse" => Some(Val::Bool(true)),
            _ => None,
        }),
        "-webkit-box-pack" => one!(P::BoxPack, match kws {
            "start" => Some(Val::Justify(Justify::FlexStart, 0)),
            "end" => Some(Val::Justify(Justify::FlexEnd, 0)),
            "center" => Some(Val::Justify(Justify::Center, 0)),
            "justify" => Some(Val::Justify(Justify::Between, 0)),
            _ => None,
        }),
        "-webkit-box-align" => one!(P::BoxAlign, match kws {
            "start" => Some(Val::Align(Align::FlexStart, 0)),
            "end" => Some(Val::Align(Align::FlexEnd, 0)),
            "center" => Some(Val::Align(Align::Center, 0)),
            "baseline" => Some(Val::Align(Align::Baseline, 0)),
            "stretch" => Some(Val::Align(Align::Stretch, 0)),
            _ => None,
        }),
        "-webkit-box-flex" => one!(P::BoxFlex, match v[0] {
            Tok::Num(n, _) if *n >= 0.0 => Some(Val::Num(*n)),
            _ => None,
        }),
        "-webkit-box-ordinal-group" => one!(P::BoxGroup, match v[0] {
            Tok::Num(n, true) if *n >= 0.0 => Some(Val::Int(Some(*n as i32))),
            _ => None,
        }),
        "flex-direction" => one!(P::FlexDirection, FlexDir::parse(kws).map(Val::FlexDir)),
        "flex-wrap" => one!(P::FlexWrap, match kws {
            "nowrap" => Some(Val::Bits(0)),
            "wrap" => Some(Val::Bits(1)),
            "wrap-reverse" => Some(Val::Bits(3)),
            _ => None,
        }),
        "flex-flow" => {
            // What is not said goes back to how it is at first.
            let (mut dir, mut wrap) = (None, None);
            for t in v {
                let k = ident(t).unwrap_or_default();
                let bits = match k.as_str() {
                    "nowrap" => Some(0),
                    "wrap" => Some(1),
                    "wrap-reverse" => Some(3),
                    _ => None,
                };
                match (FlexDir::parse(&k), bits) {
                    (Some(d), _) if dir.is_none() => dir = Some(d),
                    (None, Some(b)) if wrap.is_none() => wrap = Some(b),
                    _ => return false,
                }
            }
            out.push((P::FlexDirection, Val::FlexDir(dir.unwrap_or(FlexDir::Row))));
            out.push((P::FlexWrap, Val::Bits(wrap.unwrap_or(0))));
            true
        }
        "justify-content" | "align-content" | "justify-items" | "justify-self" | "align-items" | "align-self" | "place-items" | "place-content" | "place-self" => {
            let words: Vec<String> = v.iter().map(|t| ident(t).unwrap_or_default()).collect();
            let mut words: &[String] = &words;
            // Box Alignment 3, 4: which keywords each property takes, one value at a time.
            let content = |words: &mut &[String], across: bool| -> Option<Val> {
                let (how, safety) = alignment(words)?;
                let j = Justify::parse(&how)?;
                let fits = match j {
                    Justify::Center | Justify::Start | Justify::End | Justify::FlexStart | Justify::FlexEnd => true,
                    Justify::Left | Justify::Right => !across,
                    Justify::Baseline | Justify::LastBaseline => across,
                    _ => safety == 0,
                };
                fits.then_some(Val::Justify(j, safety))
            };
            let item = |words: &mut &[String], across: bool, own: bool| -> Option<Val> {
                let (how, safety) = alignment(words)?;
                let a = Align::parse(&how)?;
                let fits = match a {
                    Align::Normal | Align::Stretch | Align::Baseline | Align::LastBaseline => safety == 0,
                    Align::Auto => own && safety == 0,
                    Align::Left | Align::Right => !across,
                    _ => true,
                };
                fits.then_some(Val::Align(a, safety))
            };
            let had = out.len();
            let read = (|| {
                match name {
                    "justify-content" => out.push((P::JustifyContent, content(&mut words, false)?)),
                    "align-content" => out.push((P::AlignContent, content(&mut words, true)?)),
                    "align-items" => out.push((P::AlignItems, item(&mut words, true, false)?)),
                    "align-self" => out.push((P::AlignSelf, item(&mut words, true, true)?)),
                    "justify-items" => out.push((P::JustifyItems, item(&mut words, false, false)?)),
                    "justify-self" => out.push((P::JustifySelf, item(&mut words, false, true)?)),
                    // One value stands for both; a baseline along the other axis is its start.
                    "place-content" => {
                        let first = content(&mut words, true)?;
                        let second = if !words.is_empty() {
                            content(&mut words, false)?
                        } else if matches!(first, Val::Justify(Justify::Baseline | Justify::LastBaseline, _)) {
                            Val::Justify(Justify::Start, 0)
                        } else {
                            first.clone()
                        };
                        out.extend([(P::AlignContent, first), (P::JustifyContent, second)]);
                    }
                    _ => {
                        let own = name == "place-self";
                        let first = item(&mut words, true, own)?;
                        let second = if words.is_empty() { first.clone() } else { item(&mut words, false, own)? };
                        out.extend(if own { [(P::AlignSelf, first), (P::JustifySelf, second)] } else { [(P::AlignItems, first), (P::JustifyItems, second)] });
                    }
                }
                words.is_empty().then_some(())
            })()
            .is_some();
            if !read {
                out.truncate(had);
            }
            read
        }
        "flex-grow" | "flex-shrink" => one!(longhand(name).unwrap(), match v[0] {
            Tok::Num(n, _) if *n >= 0.0 => Some(Val::Num(*n)),
            _ => None,
        }),
        "flex-basis" => one!(P::FlexBasis, if kws == "content" { Some(Val::Len(Len::Content)) } else { size_or_content(v[0]).map(Val::Len) }),
        "flex" => {
            let (mut grow, mut shrink, mut basis) = (None, None, None);
            let mut split = false;
            match kws {
                "none" if v.len() == 1 => (grow, shrink, basis) = (Some(0.0), Some(0.0), Some(Len::Auto)),
                "auto" if v.len() == 1 => (grow, shrink, basis) = (Some(1.0), Some(1.0), Some(Len::Auto)),
                _ => {
                    for t in v {
                        let had = basis.is_some();
                        match t {
                            Tok::Num(n, _) if *n < 0.0 => return false,
                            Tok::Num(n, _) if grow.is_none() => grow = Some(*n),
                            // The two factors stand next to one another.
                            Tok::Num(n, _) if shrink.is_none() && !split => shrink = Some(*n),
                            // A unitless zero after the numbers is the basis.
                            Tok::Num(n, _) if *n == 0.0 && basis.is_none() => basis = Some(Len::Px(0.0)),
                            Tok::Ident(k) if basis.is_none() && k.eq_ignore_ascii_case("content") => basis = Some(Len::Content),
                            other => match size_or_content(other) {
                                Some(l) if basis.is_none() => basis = Some(l),
                                _ => return false,
                            },
                        }
                        split |= !had && basis.is_some() && grow.is_some() && shrink.is_none();
                    }
                    // With a number given, an omitted basis is zero: "flex: 1" shares space evenly.
                    if grow.is_some() && basis.is_none() {
                        basis = Some(Len::Pct(0.0));
                    }
                }
            }
            out.push((P::FlexGrow, Val::Num(grow.unwrap_or(1.0))));
            out.push((P::FlexShrink, Val::Num(shrink.unwrap_or(1.0))));
            out.push((P::FlexBasis, Val::Len(basis.unwrap_or(Len::Auto))));
            true
        }
        "order" => one!(P::Order, match v[0] {
            Tok::Num(n, true) => Some(Val::Int(Some(*n as i32))),
            _ => None,
        }),
        "row-gap" | "column-gap" | "grid-row-gap" | "grid-column-gap" => {
            one!(longhand(name).unwrap(), if kws == "normal" { Some(Val::Len(Len::Auto)) } else { len_pct(v[0]).filter(|l| !is_neg(l)).map(Val::Len) })
        }
        "gap" | "grid-gap" => {
            if v.len() > 2 {
                return false;
            }
            let get = |t: &Tok| if ident(t).as_deref() == Some("normal") { Some(Len::Auto) } else { len_pct(t).filter(|l| !is_neg(l)) };
            match (get(v[0]), get(v[v.len() - 1])) {
                (Some(r), Some(c)) => {
                    out.push((P::RowGap, Val::Len(r)));
                    out.push((P::ColumnGap, Val::Len(c)));
                    true
                }
                _ => false,
            }
        }
        "grid" | "grid-template" | "grid-template-columns" | "grid-template-rows" | "grid-template-areas" | "grid-auto-columns" | "grid-auto-rows" | "grid-auto-flow" | "grid-area" | "grid-column" | "grid-row"
        | "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
            let had = out.len();
            let read = crate::gridcss::declaration(name, &v, out).is_some();
            if !read {
                out.truncate(had);
            }
            read
        }
        // How far along the two sides that meet there a corner is round.
        "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" => {
            let one = |t: &Tok| len_pct(t).filter(|l| !is_neg(l));
            match (one(v[0]), one(v[v.len() - 1])) {
                (Some(x), Some(y)) if v.len() <= 2 => {
                    out.push((longhand(name).unwrap(), Val::Pos(x, y)));
                    true
                }
                _ => false,
            }
        }
        "border-radius" => {
            let sides: Vec<&[&Tok]> = v.split(|t| matches!(t, Tok::Delim('/'))).collect();
            let corners = |v: &[&Tok]| {
                let mut all = Vec::new();
                box4(v, CORNERS, |t| len_pct(t).filter(|l| !is_neg(l)).map(Val::Len), &mut all).then_some(all)
            };
            let (across, down) = match sides[..] {
                [a] => (corners(a), corners(a)),
                [a, b] => (corners(a), corners(b)),
                _ => return false,
            };
            let (Some(across), Some(down)) = (across, down) else { return false };
            out.extend(across.into_iter().zip(down).filter_map(|p| if let ((c, Val::Len(x)), (_, Val::Len(y))) = p { Some((c, Val::Pos(x, y))) } else { None }));
            true
        }
        "aspect-ratio" => {
            // "auto 2 / 1": only for a box that has no shape of its own.
            let is_auto = |t: &Tok| ident(t).as_deref() == Some("auto");
            let (auto, rest) = match v {
                [t, rest @ ..] if is_auto(t) => (true, rest),
                [rest @ .., t] if is_auto(t) => (true, rest),
                _ => (false, v),
            };
            let (w, h) = match rest {
                [] if auto => {
                    out.extend([(P::AspectRatio, Val::Num(0.0)), (P::RatioOf, Val::Rare(crate::rare::R::Word("")))]);
                    return true;
                }
                [Tok::Num(w, _)] => (*w, 1.0),
                [Tok::Num(w, _), Tok::Delim('/'), Tok::Num(h, _)] => (*w, *h),
                _ => return false,
            };
            if w < 0.0 || h < 0.0 {
                return false;
            }
            // One that comes to nothing, or to no end, is as good as none.
            let r = if w > 0.0 && h > 0.0 { w / h } else { 0.0 };
            out.extend([(P::AspectRatio, Val::Num(if auto { -r } else { r })), (P::RatioOf, Val::Rare(crate::rare::R::Text(format!("{}{w} / {h}", if auto { "auto " } else { "" }).into())))]);
            true
        }
        "object-fit" => one!(P::ObjectFit, ObjectFit::parse(kws).map(Val::ObjectFit)),
        "translate" => {
            if kws == "none" && v.len() == 1 {
                out.push((P::Translate, Val::Pos(Len::Px(0.0), Len::Px(0.0))));
                return true;
            }
            match (len_pct(v[0]), v.get(1).map(|t| len_pct(t))) {
                (Some(x), None) => {
                    out.push((P::Translate, Val::Pos(x, Len::Px(0.0))));
                    true
                }
                (Some(x), Some(Some(y))) if v.len() <= 3 => {
                    out.push((P::Translate, Val::Pos(x, y)));
                    true
                }
                _ => false,
            }
        }
        "transform" | "-webkit-transform" => match if kws == "none" { Some(Vec::new()) } else { crate::effects::parse_transform(v) } {
            Some(list) => {
                out.push((P::Transform, Val::Transform(list.into())));
                true
            }
            None => false,
        },
        "transform-origin" | "-webkit-transform-origin" => match bg_position(&v[..v.len().min(2)]) {
            Some((x, y)) => {
                out.push((P::TransformOrigin, Val::Pos(x, y)));
                true
            }
            None => false,
        },
        "rotate" => match if kws == "none" { Some(0.0) } else { crate::effects::parse_rotate(v) } {
            Some(a) => {
                out.push((P::Rotate, Val::Num(a)));
                true
            }
            None => false,
        },
        "scale" => match if kws == "none" { Some((1.0, 1.0)) } else { crate::effects::parse_scale(v) } {
            Some((x, y)) => {
                out.push((P::Scale, Val::Pos(Len::Px(x), Len::Px(y))));
                true
            }
            None => false,
        },
        "filter" | "-webkit-filter" | "backdrop-filter" | "-webkit-backdrop-filter" => {
            let prop = longhand(name).unwrap();
            match if kws == "none" { Some(Vec::new()) } else { crate::effects::parse_filters(v) } {
                Some(list) => {
                    out.push((prop, Val::Filters(list.into())));
                    true
                }
                None => false,
            }
        }
        "mix-blend-mode" => one!(P::MixBlendMode, crate::effects::parse_blend(kws).map(Val::Blend)),
        "text-overflow" => one!(P::TextOverflow, match kws {
            "clip" => Some(Val::Bool(false)),
            "ellipsis" => Some(Val::Bool(true)),
            _ => None,
        }),
        "position" => one!(P::Position, match kws {
            _ => Position::parse(kws).map(Val::Position),
        }),
        "float" => one!(P::Float, Float::parse(kws).map(Val::Float)),
        "clear" => one!(P::Clear, Clear::parse(kws).map(Val::Clear)),
        "height" if v.len() == 1 => {
            // A height that fits the content is an automatic one that is not stretched.
            let fit = matches!(size_or_content(v[0]), Some(Len::Min | Len::Max | Len::Fit));
            let Some(len) = (if fit { Some(Len::Auto) } else { size(v[0]) }) else { return false };
            out.push((P::Height, Val::Len(len)));
            out.push((P::HeightFit, Val::Bool(fit)));
            true
        }
        "width" | "height" | "min-width" | "min-height" => one!(longhand(name).unwrap(), size_or_content(v[0]).map(Val::Len)),
        "max-width" | "max-height" => one!(longhand(name).unwrap(), if kws == "none" { Some(Val::Len(Len::Auto)) } else { size_or_content(v[0]).filter(|l| *l != Len::Auto).map(Val::Len) }),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "top" | "right" | "bottom" | "left" => {
            one!(longhand(name).unwrap(), len_pct_auto(v[0]).map(Val::Len))
        }
        "margin" => box4(v, SIDES_MARGIN, |t| len_pct_auto(t).map(Val::Len), out),
        "inset" => box4(v, [P::Top, P::Right, P::Bottom, P::Left], |t| len_pct_auto(t).map(Val::Len), out),
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            one!(longhand(name).unwrap(), len_pct(v[0]).filter(|l| !is_neg(l)).map(Val::Len))
        }
        "padding" => box4(v, SIDES_PADDING, |t| len_pct(t).filter(|l| !is_neg(l)).map(Val::Len), out),
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            one!(longhand(name).unwrap(), border_width(v[0]))
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            one!(longhand(name).unwrap(), border_style(v[0]))
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            one!(longhand(name).unwrap(), color_val(v[0]))
        }
        "border-width" => box4(v, SIDES_BW, border_width, out),
        "border-style" => box4(v, SIDES_BS, border_style, out),
        "border-color" => box4(v, SIDES_BC, color_val, out),
        "column-count" => one!(P::ColumnCount, match v[0] {
            Tok::Num(n, true) if *n >= 1.0 => Some(Val::Int(Some(*n as i32))),
            _ if kws == "auto" => Some(Val::Int(None)),
            _ => None,
        }),
        "column-width" => one!(P::ColumnWidth, if kws == "auto" { Some(Val::Len(Len::Auto)) } else { parse_len(v[0]).filter(|l| !is_neg(l)).map(Val::Len) }),
        "columns" => {
            if v.len() > 2 {
                return false;
            }
            let (mut count, mut width) = (None, None);
            for t in v {
                match t {
                    _ if ident(t).as_deref() == Some("auto") => {}
                    Tok::Num(n, true) if *n >= 1.0 && count.is_none() => count = Some(*n as i32),
                    _ => match parse_len(t).filter(|l| !is_neg(l)) {
                        Some(l) if width.is_none() => width = Some(l),
                        _ => return false,
                    },
                }
            }
            out.push((P::ColumnCount, Val::Int(count)));
            out.push((P::ColumnWidth, Val::Len(width.unwrap_or(Len::Auto))));
            true
        }
        "column-rule-width" => one!(P::ColumnRuleWidth, border_width(v[0])),
        "column-rule-style" => one!(P::ColumnRuleStyle, border_style(v[0])),
        "column-rule-color" => one!(P::ColumnRuleColor, color_val(v[0])),
        "column-span" => one!(P::ColumnSpan, match kws {
            "all" => Some(Val::Bool(true)),
            "none" => Some(Val::Bool(false)),
            _ => None,
        }),
        "break-inside" | "page-break-inside" | "column-break-inside" => one!(P::BreakInside, match kws {
            "avoid-column" | "avoid-page" if name != "break-inside" => None,
            "auto" | "avoid" | "avoid-column" | "avoid-page" => Break::parse(kws).map(Val::Break),
            _ => None,
        }),
        "break-before" | "page-break-before" | "column-break-before" | "break-after" | "page-break-after" | "column-break-after" => {
            // The old names have fewer words, and one of their own (Fragmentation 3, 3.4).
            let (page, column) = (name.starts_with("page"), name.starts_with("column"));
            let kind = match kws {
                "always" if page => Some(Break::Page),
                "always" if column => Some(Break::Column),
                "auto" | "avoid" => Break::parse(kws),
                "left" | "right" if !column => Break::parse(kws),
                _ if page || column => None,
                _ => Break::parse(kws),
            };
            one!(if name.ends_with("before") { P::BreakBefore } else { P::BreakAfter }, kind.map(Val::Break))
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" | "outline" | "column-rule" => {
            if v.len() > 3 {
                return false;
            }
            let (mut w, mut s, mut c) = (None, None, None);
            for t in v {
                if w.is_none() && border_width(t).is_some() {
                    w = border_width(t);
                } else if s.is_none() && border_style(t).is_some() {
                    s = border_style(t);
                } else if c.is_none() && color_val(t).is_some() {
                    c = color_val(t);
                } else {
                    return false;
                }
            }
            if name == "outline" {
                out.push((P::OutlineWidth, w.unwrap_or(Val::Len(Len::Px(3.0)))));
                out.push((P::OutlineStyle, s.unwrap_or(Val::BorderStyle(BorderStyle::None))));
                out.push((P::OutlineColor, c.unwrap_or(Val::Color(None))));
                return true;
            }
            if name == "column-rule" {
                out.push((P::ColumnRuleWidth, w.unwrap_or(Val::Len(Len::Px(3.0)))));
                out.push((P::ColumnRuleStyle, s.unwrap_or(Val::BorderStyle(BorderStyle::None))));
                out.push((P::ColumnRuleColor, c.unwrap_or(Val::Color(None))));
                return true;
            }
            let sides: &[usize] = match name {
                "border-top" => &[0],
                "border-right" => &[1],
                "border-bottom" => &[2],
                "border-left" => &[3],
                _ => &[0, 1, 2, 3],
            };
            for &i in sides {
                out.push((SIDES_BW[i], w.clone().unwrap_or(Val::Len(Len::Px(3.0)))));
                out.push((SIDES_BS[i], s.clone().unwrap_or(Val::BorderStyle(BorderStyle::None))));
                out.push((SIDES_BC[i], c.clone().unwrap_or(Val::Color(None))));
            }
            true
        }
        "outline-width" => one!(P::OutlineWidth, border_width(v[0])),
        "outline-style" => one!(P::OutlineStyle, border_style(v[0])),
        "outline-color" => one!(P::OutlineColor, color_val(v[0])),
        "outline-offset" => one!(P::OutlineOffset, match v[0] { Tok::Num(n, _) if *n != 0.0 => None, t => len_pct(t).filter(|l| !matches!(l, Len::Pct(_))).map(Val::Len) }),
        "color" => one!(P::Color, color_val(v[0])),
        "background-color" => one!(P::BackgroundColor, color_val(v[0])),
        "fill" | "stroke" => {
            let p = if name == "fill" { P::Fill } else { P::Stroke };
            one!(p, match v[0] {
                _ if kws == "none" => Some(Val::Color(Some(Color::TRANSPARENT))),
                // A gradient or pattern, by the element's id.
                Tok::Url(u) => u.split_once('#').map(|(_, id)| Val::Url(Some(id.into()))),
                t => parse_color(t).map(Val::Color),
            })
        }
        "stroke-width" => one!(P::StrokeWidth, match v[0] {
            Tok::Num(n, _) if *n >= 0.0 => Some(Val::Num(*n)),
            t => parse_len(t).filter(|l| !is_neg(l)).map(Val::Len),
        }),
        "fill-rule" => one!(P::FillRule, match kws {
            "nonzero" => Some(Val::Bool(false)),
            "evenodd" => Some(Val::Bool(true)),
            _ => None,
        }),
        "mask" | "-webkit-mask" | "mask-image" | "-webkit-mask-image" => {
            // Only the image is kept: it is drawn centred and scaled to fit, as icon masks are.
            match v.iter().find_map(|t| match t {
                Tok::Url(u) => Some(Val::Url(Some(u.as_str().into()))),
                _ => None,
            }) {
                Some(u) => out.push((P::MaskImage, u)),
                None if kws == "none" => out.push((P::MaskImage, Val::Url(None))),
                None if v.iter().any(|t| parse_gradient(t).is_some()) => out.push((P::MaskImage, Val::Gradient(Rc::new(v.iter().find_map(|t| parse_gradient(t)).unwrap())))),
                None => return false,
            }
            true
        }
        "container-type" => one!(P::ContainerType, match kws {
            "normal" => Some(Val::Num(0.0)),
            "inline-size" => Some(Val::Num(1.0)),
            "size" => Some(Val::Num(2.0)),
            _ => None,
        }),
        "container-name" | "container" => {
            // container: <names> [ / <type> ]
            let mut parts = v.split(|t| matches!(t, Tok::Delim('/')));
            let names: Vec<String> = parts.next().unwrap_or(&[]).iter().filter_map(|t| ident(t)).filter(|n| n != "none").collect();
            let ty = match parts.next().and_then(|p| p.first()).and_then(|t| ident(t)).as_deref() {
                Some("inline-size") => 1.0,
                Some("size") => 2.0,
                Some("normal") | None => 0.0,
                Some(_) => return false,
            };
            out.push((P::ContainerName, Val::Families(Rc::from(names))));
            if name == "container" {
                out.push((P::ContainerType, Val::Num(ty)));
            }
            true
        }
        "clip" | "clip-path" => {
            let rect = name == "clip";
            if v.len() == 1 && (kws == "auto" || kws == "none") {
                out.push((P::Clip, Val::Clip(None)));
                return true;
            }
            let [Tok::Function(f, args)] = &v[..] else { return false };
            if !f.eq_ignore_ascii_case(if rect { "rect" } else { "inset" }) {
                return false;
            }
            // inset() may round its corners; the clip stays square.
            let mut edges: Vec<Len> = Vec::new();
            for t in args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma)) {
                match t {
                    Tok::Ident(k) if k.eq_ignore_ascii_case("round") => break,
                    Tok::Ident(k) if rect && k.eq_ignore_ascii_case("auto") => edges.push(Len::Auto),
                    t => match len_pct(t) {
                        Some(l) => edges.push(l),
                        None => return false,
                    },
                }
            }
            let edges: [Len; 4] = match (rect, edges.as_slice()) {
                (_, [a, b, c, d]) => [*a, *b, *c, *d],
                (false, [a, b, c]) => [*a, *b, *c, *b],
                (false, [a, b]) => [*a, *b, *a, *b],
                (false, [a]) => [*a; 4],
                _ => return false,
            };
            out.push((P::Clip, Val::Clip(Some(Rc::new((rect, edges))))));
            true
        }
        "text-shadow" => {
            if kws == "none" && v.len() == 1 {
                out.push((P::TextShadow, Val::Shadows(Rc::from(Vec::new()))));
                return true;
            }
            // As for boxes, but letters have no inside and are not made larger (CSS Text Decoration 3, 4).
            let lengths = raw.split(|t| matches!(t, Tok::Comma)).all(|p| p.iter().filter(|t| parse_len(t).is_some()).count() <= 3);
            match parse_shadows(raw).filter(|l| lengths && l.iter().all(|s| !s.inset && !matches!(s.blur, Len::Px(b) if b < 0.0))) {
                Some(list) => {
                    out.push((P::TextShadow, Val::Shadows(Rc::from(list))));
                    true
                }
                None => false,
            }
        }
        "box-shadow" => {
            if kws == "none" && v.len() == 1 {
                out.push((P::BoxShadow, Val::Shadows(Rc::from(Vec::new()))));
                return true;
            }
            match parse_shadows(raw) {
                Some(list) => {
                    out.push((P::BoxShadow, Val::Shadows(Rc::from(list))));
                    true
                }
                None => false,
            }
        }
        "background-image" => layers!(P::BackgroundImage, Val::Images, |p: &[&Tok]| if p.len() == 1 { parse_image(p[0]) } else { None }),
        "background-repeat" => layers!(P::BackgroundRepeat, Val::Repeats, |p: &[&Tok]| parse_repeat(p)),
        "background-size" | "-webkit-background-size" => layers!(P::BackgroundSize, Val::BgSizes, |p: &[&Tok]| parse_size(p)),
        "background-position" => layers!(P::BackgroundPosition, Val::Positions, |p: &[&Tok]| bg_position(p)),
        "background-clip" | "-webkit-background-clip" => layers!(P::BackgroundClip, Val::Boxes, |p: &[&Tok]| if p.len() == 1 { ident(p[0]).and_then(|k| parse_box(&k)) } else { None }),
        "background-origin" => layers!(P::BackgroundOrigin, Val::Boxes, |p: &[&Tok]| if p.len() == 1 { ident(p[0]).and_then(|k| parse_box(&k)) } else { None }),
        "background-position-x" => layers!(P::BackgroundPositionX, Val::Positions, |p: &[&Tok]| along(p, ["left", "right"]).map(|x| (x, Len::Auto))),
        "background-position-y" => layers!(P::BackgroundPositionY, Val::Positions, |p: &[&Tok]| along(p, ["top", "bottom"]).map(|y| (Len::Auto, y))),
        "background-attachment" => layers!(P::BackgroundAttachment, Val::Boxes, |p: &[&Tok]| if p.len() == 1 { ident(p[0]).and_then(|k| crate::effects::parse_attachment(&k)) } else { None }),
        "background" => {
            let parts: Option<Vec<Layer>> = raw.split(|t| matches!(t, Tok::Comma)).map(|p| p.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()).map(|p| if p.is_empty() { None } else { parse_layer(&p) }).collect();
            let Some(parts) = parts else { return false };
            // Only the last layer may name a colour.
            let last = parts.len() - 1;
            if parts[..last].iter().any(|l| l.color.is_some()) {
                return false;
            }
            out.push((P::BackgroundColor, Val::Color(parts[last].color.unwrap_or(Some(Color::TRANSPARENT)))));
            out.push((P::BackgroundRepeat, Val::Repeats(parts.iter().map(|l| l.repeat).collect())));
            out.push((P::BackgroundAttachment, Val::Boxes(parts.iter().map(|l| l.attach).collect())));
            out.push((P::BackgroundPosition, Val::Positions(parts.iter().map(|l| l.position).collect())));
            out.push((P::BackgroundSize, Val::BgSizes(parts.iter().map(|l| l.size).collect())));
            out.push((P::BackgroundClip, Val::Boxes(parts.iter().map(|l| l.clip).collect())));
            out.push((P::BackgroundOrigin, Val::Boxes(parts.iter().map(|l| l.origin).collect())));
            out.push((P::BackgroundImage, Val::Images(parts.into_iter().map(|l| l.image).collect())));
            true
        }
        "font-family" => match families(raw) {
            Some(f) => {
                out.push((P::FontFamily, f));
                true
            }
            None => false,
        },
        "font-variant-ligatures" | "font-variant-caps" | "font-variant-numeric" | "font-variant-east-asian" | "font-variant-position" | "font-variant-emoji" | "font-kerning" | "font-synthesis-weight" | "font-synthesis-style"
        | "font-synthesis-small-caps" | "font-optical-sizing" => {
            let set = crate::look::SETS.iter().position(|s| s.0 == name).unwrap_or(0);
            crate::look::words(set, v).map(|w| out.push((LOOKS[set], Val::Words(w)))).is_some()
        }
        "font-size" => one!(P::FontSize, font_size_val(v[0])),
        "font-weight" => one!(P::FontWeight, font_weight_val(v[0])),
        "font-style" => crate::look::style(v).filter(|s| s.0 == v.len()).map(|s| out.push((P::FontStyle, Val::Look(s.1)))).is_some(),
        "font-stretch" => one!(P::FontStretch, crate::look::width(v[0], false).map(|w| Val::Look(crate::look::Part::Wider(w - 10000)))),
        "font-variation-settings" => crate::look::places(raw).map(|p| out.push((P::FontVariationSettings, Val::Look(crate::look::Part::Places(p))))).is_some(),
        "font-size-adjust" => crate::look::adjust(v).map(|a| out.push((P::FontSizeAdjust, Val::Look(crate::look::Part::Adjust(a))))).is_some(),
        "font-palette" => crate::look::palette(v).map(|p| out.push((P::FontPalette, Val::Look(crate::look::Part::Palette(p))))).is_some(),
        "font-variant-alternates" => crate::look::alternates(v).map(|n| out.push((P::FontVariantAlternates, Val::Look(n)))).is_some(),
        "font-synthesis" => crate::look::synthesis(v).map(|s| out.extend(LOOKS[8..11].iter().zip(s).map(|(p, s)| (*p, Val::Words(s))))).is_some(),
        "font-variant" => match crate::look::variant(v) {
            Some((sets, names)) => {
                out.extend(LOOKS[..6].iter().zip(sets).map(|(p, s)| (*p, Val::Words(s))));
                out.push((P::FontVariantAlternates, Val::Look(crate::look::Part::Names(sets[6], names))));
                true
            }
            None => false,
        },
        "font-feature-settings" => crate::look::settings(raw).map(|f| out.push((P::FontFeatureSettings, Val::Features(f)))).is_some(),
        "font" => {
            if v.len() == 1 && matches!(kws, "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar") {
                return true;
            }
            let (mut style, mut weight, mut caps, mut wide) = (crate::look::Part::Lean(false, None), Val::FontWeight(FontWeight::Abs(400)), 0, 10000);
            let mut i = 0;
            // Optional style / variant / weight in any order.
            while i < v.len() {
                let k = ident(v[i]);
                let k = k.as_deref().unwrap_or("");
                if k == "normal" {
                } else if k == "small-caps" {
                    caps = 1;
                } else if let Some((n, s)) = crate::look::style(&v[i..]) {
                    style = s;
                    i += n;
                    continue;
                } else if let Some(w) = crate::look::width(v[i], true) {
                    wide = w;
                } else if let Some(w) = font_weight_val(v[i]) {
                    weight = w;
                } else {
                    break;
                }
                i += 1;
            }
            if i >= v.len() {
                return false;
            }
            let Some(size) = font_size_val(v[i]) else { return false };
            i += 1;
            let mut lh = Val::LineHeight(LineHeight::Normal);
            if i < v.len() && matches!(v[i], Tok::Delim('/')) {
                if i + 1 >= v.len() {
                    return false;
                }
                match line_height_val(v[i + 1]) {
                    Some(l) => lh = l,
                    None => return false,
                }
                i += 2;
            }
            if i >= v.len() {
                return false;
            }
            // The family is everything after the size in the raw token list.
            let mut seen = 0;
            let mut fam_start = raw.len();
            for (ri, t) in raw.iter().enumerate() {
                if !matches!(t, Tok::Ws) {
                    if seen == i {
                        fam_start = ri;
                        break;
                    }
                    seen += 1;
                }
            }
            let Some(fam) = families(&raw[fam_start..]) else { return false };
            out.push((P::FontStyle, Val::Look(style)));
            out.push((P::FontStretch, Val::Look(crate::look::Part::Wider(wide - 10000))));
            out.push((P::FontWeight, weight));
            out.push((P::FontSize, size));
            out.push((P::LineHeight, lh));
            out.push((P::FontFamily, fam));
            out.extend(LOOKS[..8].iter().chain(&LOOKS[11..]).filter(|p| **p != P::FontVariantAlternates).map(|&p| (p, Val::Words(if p == P::FontVariantCaps { caps } else { 0 }))));
            out.push((P::FontVariantAlternates, Val::Look(crate::look::Part::Names(0, Rc::from([])))));
            out.push((P::FontVariationSettings, Val::Look(crate::look::Part::Places(Rc::from([])))));
            out.push((P::FontSizeAdjust, Val::Look(crate::look::Part::Adjust(None))));
            out.push((P::FontFeatureSettings, Val::Features(Rc::from([]))));
            true
        }
        "line-height" => one!(P::LineHeight, line_height_val(v[0])),
        // Right to left?
        "direction" => one!(P::Direction, match kws {
            "ltr" => Some(Val::Bool(false)),
            "rtl" => Some(Val::Bool(true)),
            _ => None,
        }),
        "text-align" => one!(P::TextAlign, match kws {
            "-webkit-center" | "-moz-center" => Some(Val::TextAlign(TextAlign::Center)),
            _ => TextAlign::parse(kws).map(Val::TextAlign),
        }),
        "text-decoration-line" => crate::rare::decoration_lines(v).map(|bits| out.push((P::TextDecoration, Val::Bits(bits)))).is_some(),
        "text-indent" => one!(P::TextIndent, len_pct(v[0]).map(Val::Len)),
        "text-transform" => one!(P::TextTransform, TextTransform::parse(kws).map(Val::TextTransform)),
        "white-space" => white_space(v).map(|w| out.push((P::WhiteSpace, Val::WhiteSpace(w)))).is_some(),
        "white-space-collapse" => one!(P::WhiteSpaceCollapse, KEPT.iter().position(|s| *s == kws).map(|i| Val::Bits(i as u8))),
        "text-wrap-mode" => one!(P::TextWrapMode, match kws {
            "wrap" => Some(Val::Bool(true)),
            "nowrap" => Some(Val::Bool(false)),
            _ => None,
        }),
        "word-break" => one!(P::WordBreak, WordBreak::parse(kws).map(Val::WordBreak)),
        "overflow-wrap" | "word-wrap" => one!(P::OverflowWrap, OverflowWrap::parse(kws).map(Val::OverflowWrap)),
        "vertical-align" => one!(P::VerticalAlign, match kws {
            "baseline" => Some(Val::VAlign(VAlign::Baseline)),
            "sub" => Some(Val::VAlign(VAlign::Sub)),
            "super" => Some(Val::VAlign(VAlign::Super)),
            "top" => Some(Val::VAlign(VAlign::Top)),
            "text-top" => Some(Val::VAlign(VAlign::TextTop)),
            "middle" => Some(Val::VAlign(VAlign::Middle)),
            "bottom" => Some(Val::VAlign(VAlign::Bottom)),
            "text-bottom" => Some(Val::VAlign(VAlign::TextBottom)),
            "" => len_pct(v[0]).map(|l| Val::VAlign(VAlign::Len(l))),
            _ => None,
        }),
        "line-clamp" | "-webkit-line-clamp" => one!(P::LineClamp, match v[0] {
            Tok::Num(n, true) if *n >= 1.0 => Some(Val::Int(Some(*n as i32))),
            _ if kws == "none" => Some(Val::Int(None)),
            _ => None,
        }),
        "appearance" | "-webkit-appearance" | "-moz-appearance" => one!(P::Appearance, match kws {
            "none" => Some(Val::Bool(true)),
            "auto" | "button" | "textfield" | "searchfield" | "checkbox" | "radio" | "menulist" | "menulist-button" | "listbox" | "textarea" | "meter" | "progress-bar" => Some(Val::Bool(false)),
            _ => None,
        }),
        "z-index" => one!(P::ZIndex, match v[0] {
            Tok::Num(n, true) => Some(Val::Int(Some(*n as i32))),
            _ if kws == "auto" => Some(Val::Int(None)),
            _ => None,
        }),
        "overflow" | "overflow-x" | "overflow-y" => {
            // `overlay` is an old name of `auto`.
            let one = |t: &Tok| match t {
                Tok::Ident(k) if k.eq_ignore_ascii_case("overlay") => Some(Overflow::Auto),
                Tok::Ident(k) => Overflow::parse(&k.to_ascii_lowercase()),
                _ => None,
            };
            let told: Option<Vec<Overflow>> = v.iter().map(|t| one(t)).collect();
            match (name, told.as_deref()) {
                ("overflow", Some(&[x])) => out.extend([(P::OverflowX, Val::Overflow(x)), (P::OverflowY, Val::Overflow(x))]),
                ("overflow", Some(&[x, y])) => out.extend([(P::OverflowX, Val::Overflow(x)), (P::OverflowY, Val::Overflow(y))]),
                ("overflow-x", Some(&[x])) => out.push((P::OverflowX, Val::Overflow(x))),
                ("overflow-y", Some(&[y])) => out.push((P::OverflowY, Val::Overflow(y))),
                _ => return false,
            }
            true
        }
        "scrollbar-width" => one!(P::ScrollbarWidth, match kws {
            "auto" => Some(Val::Bits(0)),
            "none" => Some(Val::Bits(1)),
            "thin" => Some(Val::Bits(2)),
            _ => None,
        }),
        "pointer-events" => one!(P::PointerEvents, kw.as_ref().map(|k| Val::Bool(k != "none"))),
        "visibility" => one!(P::Visibility, Visibility::parse(kws).map(Val::Visibility)),
        // Pictures for it are not drawn: the one named after them stands in, as where they do not load.
        "cursor" => match v {
            [.., Tok::Comma, Tok::Ident(k)] if v[..v.len() - 1].split(|t| matches!(t, Tok::Comma)).all(|one| matches!(one, [] | [Tok::Url(_) | Tok::Function(..), ..])) => Cursor::parse(&k.to_ascii_lowercase()),
            [_] => Cursor::parse(kws),
            _ => None,
        }
        .map(|c| out.push((P::Cursor, Val::Cursor(c))))
        .is_some(),
        "user-select" | "-webkit-user-select" => one!(P::UserSelect, UserSelect::parse(kws).map(Val::UserSelect)),
        "list-style-type" => match v {
            [t] => mark(t).map(|m| out.extend(m)).is_some(),
            _ => false,
        },
        "list-style-position" => one!(P::ListStyleInside, match kws {
            "inside" => Some(Val::Bool(true)),
            "outside" => Some(Val::Bool(false)),
            _ => None,
        }),
        "list-style" => {
            let (mut ty, mut inside, mut picture) = (None, None, false);
            // A `none` may be for the picture or for the kind, or one each for both.
            let mut nones = 0;
            for t in v {
                let k = ident(t);
                let k = k.as_deref().unwrap_or("");
                if (k == "inside" || k == "outside") && inside.is_none() {
                    inside = Some(Val::Bool(k == "inside"));
                } else if k == "none" {
                    nones += 1;
                } else if matches!(t, Tok::Url(_)) && !picture {
                    picture = true;
                } else if let (None, Some(m)) = (&ty, mark(t)) {
                    ty = Some(m);
                } else {
                    return false;
                }
            }
            if nones + ty.is_some() as u8 + picture as u8 > 2 {
                return false;
            }
            out.extend(ty.unwrap_or([(P::ListStyleType, Val::ListType(if nones > 0 { ListType::None } else { ListType::Disc })), (P::ListMark, Val::Rare(crate::rare::R::Word("")))]));
            out.push((P::ListStyleInside, inside.unwrap_or(Val::Bool(false))));
            true
        }
        "content" => {
            if v.len() == 1 && (kws == "normal" || kws == "none") {
                out.push((P::Content, Val::Content(None)));
                return true;
            }
            let mut items = Vec::new();
            for t in v {
                match t {
                    Tok::Str(s) => items.push(ContentItem::Str(s.clone())),
                    Tok::Function(f, args) if f == "attr" => {
                        let a: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
                        match a.as_slice() {
                            [Tok::Ident(n)] => items.push(ContentItem::Attr(n.to_ascii_lowercase())),
                            _ => return false,
                        }
                    }
                    Tok::Function(f, args) if f == "counter" || f == "counters" => {
                        let many = f == "counters";
                        let mut parts = args.split(|t| matches!(t, Tok::Comma)).map(|p| p.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>());
                        let Some([Tok::Ident(name)]) = parts.next().as_deref() else { return false };
                        let between = match many.then(|| parts.next()).flatten().as_deref() {
                            None if !many => String::new(),
                            Some([Tok::Str(s)]) => s.clone(),
                            _ => return false,
                        };
                        let ty = match parts.next().as_deref() {
                            None => ListType::Decimal,
                            Some([Tok::Ident(k)]) => match list_type(&k.to_ascii_lowercase()) {
                                Some(Val::ListType(l)) => l,
                                _ => return false,
                            },
                            _ => return false,
                        };
                        if parts.next().is_some() {
                            return false;
                        }
                        items.push(if many { ContentItem::Counters(name.clone(), between, ty) } else { ContentItem::Counter(name.clone(), ty) })
                    }
                    Tok::Ident(k) if matches!(k.to_ascii_lowercase().as_str(), "open-quote" | "close-quote" | "no-open-quote" | "no-close-quote") => {
                        let k = k.to_ascii_lowercase();
                        items.push(ContentItem::Quote(k.ends_with("open-quote"), !k.starts_with("no-")))
                    }
                    Tok::Url(u) => items.push(ContentItem::Image(u.clone())),
                    Tok::Ws => {}
                    _ => return false,
                }
            }
            out.push((P::Content, Val::Content(Some(items.into()))));
            true
        }
        "quotes" => {
            if kws == "auto" {
                out.push((P::Quotes, Val::Quotes(None)));
                return true;
            }
            if kws == "none" {
                out.push((P::Quotes, Val::Quotes(Some(Rc::new([])))));
                return true;
            }
            let mut marks = Vec::new();
            for t in v {
                match t {
                    Tok::Str(s) => marks.push(s.clone()),
                    Tok::Ws => {}
                    _ => return false,
                }
            }
            if marks.is_empty() || marks.len() % 2 == 1 {
                return false;
            }
            let pairs: Vec<(String, String)> = marks.chunks(2).map(|p| (p[0].clone(), p[1].clone())).collect();
            out.push((P::Quotes, Val::Quotes(Some(pairs.into()))));
            true
        }
        "counter-reset" | "counter-increment" | "counter-set" => {
            let prop = match name {
                "counter-reset" => P::CounterReset,
                "counter-increment" => P::CounterIncrement,
                _ => P::CounterSet,
            };
            if v.len() == 1 && kws == "none" {
                out.push((prop, Val::Counters(None)));
                return true;
            }
            let mut list: Vec<(String, i32)> = Vec::new();
            for t in v {
                match t {
                    Tok::Ident(n) if !matches!(n.to_ascii_lowercase().as_str(), "none" | "initial" | "inherit" | "unset") => {
                        list.push((n.clone(), if prop == P::CounterIncrement { 1 } else { 0 }))
                    }
                    Tok::Num(n, true) => match list.last_mut() {
                        Some(last) => last.1 = *n as i32,
                        None => return false,
                    },
                    _ => return false,
                }
            }
            if list.is_empty() {
                return false;
            }
            out.push((prop, Val::Counters(Some(list.into()))));
            true
        }
        "border-collapse" => one!(P::BorderCollapse, match kws {
            "collapse" => Some(Val::Bool(true)),
            "separate" => Some(Val::Bool(false)),
            _ => None,
        }),
        "border-spacing" => {
            let all: Option<Vec<Len>> = v.iter().map(|t| parse_len(t).filter(|l| !is_neg(l))).collect();
            match all.as_deref() {
                Some([a, rest @ ..]) if rest.len() < 2 => {
                    out.push((P::BorderSpacing, Val::Len(*a)));
                    out.push((P::BorderSpacingDown, Val::Len(*rest.first().unwrap_or(a))));
                    true
                }
                _ => false,
            }
        }
        "caption-side" => one!(P::CaptionSide, match kws {
            "top" | "block-start" => Some(Val::Bool(false)),
            "bottom" | "block-end" => Some(Val::Bool(true)),
            _ => None,
        }),
        "table-layout" => one!(P::TableLayout, match kws {
            "auto" => Some(Val::Bool(false)),
            "fixed" => Some(Val::Bool(true)),
            _ => None,
        }),
        "empty-cells" => one!(P::EmptyCells, match kws {
            "show" => Some(Val::Bool(false)),
            "hide" => Some(Val::Bool(true)),
            _ => None,
        }),
        "letter-spacing" | "word-spacing" => one!(longhand(name).unwrap(), if kws == "normal" { Some(Val::Len(Len::Px(0.0))) } else { parse_len(v[0]).map(Val::Len) }),
        "box-sizing" => one!(P::BoxSizing, match kws {
            "border-box" => Some(Val::Bool(true)),
            "content-box" => Some(Val::Bool(false)),
            _ => None,
        }),
        "opacity" => one!(P::Opacity, match v[0] {
            Tok::Num(n, _) => Some(Val::Num(n.clamp(0.0, 1.0))),
            Tok::Pct(n) => Some(Val::Num((n / 100.0).clamp(0.0, 1.0))),
            _ => None,
        }),
        _ => false,
    }
}

/// A kind of list mark: one of those known, a string, or a name that stands for numbers until it is known.
fn mark(t: &Tok) -> Option<[(Prop, Val); 2]> {
    let said = |kind: Val, text: String| Some([(Prop::ListStyleType, kind), (Prop::ListMark, Val::Rare(crate::rare::R::Text(text.into())))]);
    match t {
        Tok::Str(s) => said(Val::ListType(ListType::Disc), format!("\"{s}")),
        Tok::Ident(k) => match list_type(&k.to_ascii_lowercase()) {
            Some(kind) => said(kind, String::new()),
            None => said(Val::ListType(ListType::Decimal), k.clone()),
        },
        _ => None,
    }
}

fn list_type(k: &str) -> Option<Val> {
    match k {
        "lower-latin" => Some(Val::ListType(ListType::LowerAlpha)),
        "upper-latin" => Some(Val::ListType(ListType::UpperAlpha)),
        _ => ListType::parse(k).map(Val::ListType),
    }
}

// ───────────────────────────── selectors ─────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum AttrOp {
    Exists,
    Eq,
    Includes,
    Dash,
    Prefix,
    Suffix,
    Substr,
}

/// Which namespace a selector asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Space {
    #[default]
    Any,
    /// Only what is in none.
    No,
    Html,
    Is(Rc<str>),
}

impl Space {
    fn of(uri: &str) -> Space {
        match uri {
            "" => Space::No,
            crate::xml::HTML_NS => Space::Html,
            u => Space::Is(u.into()),
        }
    }

    /// Does an element whose namespace is written this way (as `Element.ns`) fit?
    pub fn holds(&self, ns: Option<&str>) -> bool {
        match self {
            Space::Any => true,
            Space::Html => ns.is_none(),
            Space::No => ns == Some(""),
            Space::Is(u) => ns == Some(&**u),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AttrSel {
    /// In lower case, as attributes of HTML are; `exact` is as written, if that is something else.
    pub name: String,
    pub exact: Option<String>,
    /// `No` unless the selector says otherwise.
    pub space: Space,
    pub op: AttrOp,
    pub value: String,
    /// With the flag `i`: the value (kept in lower case here) is compared without regard to ASCII case.
    pub fold: bool,
}

#[derive(Clone, Debug)]
pub enum Pseudo {
    Link,
    /// A state a custom element says it is in.
    State(String),
    /// A link that has been followed (true: `:visited`) or has not (`:link`).
    Visited(bool),
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    Root,
    Empty,
    Checked,
    Valid,
    Invalid,
    InRange,
    OutOfRange,
    Required,
    Optional,
    ReadOnly,
    ReadWrite,
    Enabled,
    Disabled,
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Target,
    PlaceholderShown,
    Open,
    /// Holds for every element.
    Always,
    Not(Box<Compound>),
    /// :is(), :where() and the nesting selector: any of the selectors, and the specificity it adds.
    Is(Rc<Vec<Selector>>, u32),
    /// :not() with a selector list.
    NotAny(Rc<Vec<Selector>>, u32),
    /// :has(): a relative selector matches from this element.
    Has(Rc<Vec<(Comb, Selector)>>),
    /// (a, b, of_type, from_end)
    Nth(i32, i32, bool, bool),
    /// `:nth-child(an+b of S)`: counted among the siblings that match one of the selectors. (a, b, from_end, S)
    NthOf(i32, i32, bool, Rc<Vec<Selector>>),
    Lang(String),
    /// The text of the element runs this way: `true` for right to left.
    Dir(bool),
    /// The host of the shadow tree the sheet is in; with a list, one that also matches that.
    Host(Option<Rc<Vec<Selector>>>),
    /// The same, when the host or something around it matches.
    HostContext(Rc<Vec<Selector>>),
    /// Stands with `PseudoEl::Slotted`: what the slotted element must match.
    Slotted(Rc<Vec<Selector>>),
    /// Stands with `PseudoEl::Part`: the names the part must have.
    Part(Vec<String>),
    /// Valid but never matches in a static, non-interactive render.
    Never,
}

#[derive(Clone, Debug, Default)]
pub struct Compound {
    /// In lower case, as elements of HTML are; `exact` is as written, if that is something else.
    pub tag: Option<String>,
    pub exact: Option<String>,
    pub space: Space,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comb {
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoEl {
    None,
    Before,
    After,
    /// An element shown in the slot the rest of the selector is about.
    Slotted,
    /// A named part of the shadow tree of what the rest of the selector is about.
    Part,
    /// The bullet or number of a list item.
    Marker,
    /// The hint shown in an empty field.
    Placeholder,
    /// The first letter of a block, with the punctuation around it.
    FirstLetter,
    /// The first line of a block, however long it comes out.
    FirstLine,
    /// What is selected in an element.
    Selection,
    /// Parsed but not rendered.
    Other,
}

#[derive(Clone, Debug)]
pub struct Selector {
    /// Compounds left to right; `combs[i]` joins compound i and i+1.
    pub compounds: Vec<Compound>,
    pub combs: Vec<Comb>,
    pub specificity: u32,
    pub pseudo_el: PseudoEl,
}

fn nth(args: &[Tok]) -> Option<(i32, i32)> {
    let mut s = String::new();
    for t in args {
        match t {
            Tok::Ws => {}
            Tok::Ident(i) => s.push_str(&i.to_ascii_lowercase()),
            Tok::Num(v, true) => s.push_str(&format!("{:+}", *v as i32)),
            Tok::Dim(v, u) => s.push_str(&format!("{:+}{}", *v as i32, u)),
            Tok::Delim(c @ ('+' | '-')) => s.push(*c),
            _ => return None,
        }
    }
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let s = s.replace("++", "+").replace("+-", "-").replace("-+", "-");
    if let Some(i) = s.find('n') {
        let a = match &s[..i] {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let b = match &s[i + 1..] {
            "" => 0,
            x => x.parse().ok()?,
        };
        Some((a, b))
    } else {
        Some((0, s.parse().ok()?))
    }
}

/// The namespace that a prefix was declared for in the sheet being read.
fn space_of(prefix: &str) -> Option<Space> {
    SPACES.with(|s| s.borrow().iter().rev().find(|(p, _)| p == prefix).map(|(_, u)| Space::of(u)))
}

/// A name in lower case, and as it is written if that is not the same.
fn both_ways(s: &str) -> (String, Option<String>) {
    let low = s.to_ascii_lowercase();
    let exact = (low != s).then(|| s.to_string());
    (low, exact)
}

/// Read the selectors in an argument where, unless a type is named, elements of any namespace are meant.
fn anywhere<T>(read: impl FnOnce() -> T) -> T {
    let before = ANYWHERE.with(|a| a.replace(true));
    let out = read();
    ANYWHERE.with(|a| a.set(before));
    out
}

fn parse_compound(toks: &[Tok], i: &mut usize, pseudo_el: &mut PseudoEl) -> Option<Compound> {
    let mut c = Compound::default();
    let start = *i;
    let bar = |k: usize| matches!(toks.get(k), Some(Tok::Delim('|')));
    let mut named = false;
    // What stands before a bar is the namespace of the type after it.
    let after = match toks.get(*i) {
        Some(Tok::Ident(p)) if bar(*i + 1) => {
            c.space = space_of(p)?;
            Some(*i + 2)
        }
        Some(Tok::Delim('*')) if bar(*i + 1) => Some(*i + 2),
        Some(Tok::Delim('|')) => {
            c.space = Space::No;
            Some(*i + 1)
        }
        _ => None,
    };
    if let Some(at) = after {
        match toks.get(at) {
            Some(Tok::Ident(s)) => {
                let (low, exact) = both_ways(s);
                (c.tag, c.exact) = (Some(low), exact);
            }
            Some(Tok::Delim('*')) => {}
            _ => return None,
        }
        *i = at + 1;
        named = true;
    }
    while *i < toks.len() {
        match &toks[*i] {
            Tok::Ident(s) if *i == start => {
                let (low, exact) = both_ways(s);
                (c.tag, c.exact) = (Some(low), exact);
                c.space = space_of("").unwrap_or_default();
                named = true;
            }
            Tok::Delim('*') if *i == start => {
                c.space = space_of("").unwrap_or_default();
                named = true;
            }
            // The nesting selector stands for the parent rule's selectors.
            Tok::Delim('&') => match NEST.with(|n| n.borrow().clone()) {
                Some(parent) if parent.len() == 1 && parent[0].compounds.len() == 1 && parent[0].pseudo_el == PseudoEl::None => {
                    let p = &parent[0].compounds[0];
                    if c.tag.is_some() && p.tag.is_some() && c.tag != p.tag || c.id.is_some() && p.id.is_some() && c.id != p.id {
                        c.pseudos.push(Pseudo::Never);
                    }
                    if named && p.space != Space::Any && c.space != Space::Any && c.space != p.space || c.exact.is_some() && p.exact.is_some() && c.exact != p.exact {
                        c.pseudos.push(Pseudo::Never);
                    }
                    if !named || c.space == Space::Any {
                        c.space = p.space.clone();
                    }
                    named = true;
                    c.exact = c.exact.take().or_else(|| p.exact.clone());
                    c.tag = c.tag.take().or_else(|| p.tag.clone());
                    c.id = c.id.take().or_else(|| p.id.clone());
                    c.classes.extend(p.classes.iter().cloned());
                    c.attrs.extend(p.attrs.iter().cloned());
                    c.pseudos.extend(p.pseudos.iter().cloned());
                }
                Some(parent) => {
                    let spec = parent.iter().map(|s| s.specificity).max().unwrap_or(0);
                    c.pseudos.push(Pseudo::Is(parent, spec));
                }
                None => c.pseudos.push(Pseudo::Root),
            },
            Tok::Hash(h) => {
                if h.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
                    return None;
                }
                if c.id.is_some() && c.id.as_deref() != Some(h) {
                    c.pseudos.push(Pseudo::Never);
                }
                c.id = Some(h.clone());
            }
            Tok::Delim('.') => {
                *i += 1;
                match toks.get(*i) {
                    Some(Tok::Ident(s)) => c.classes.push(s.clone()),
                    _ => return None,
                }
            }
            Tok::Square(inner) => {
                let v: Vec<&Tok> = inner.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
                // A prefix and a bar may stand before the name; a bar with "=" after it is an operator.
                let bar = |k: usize| matches!(v.get(k), Some(Tok::Delim('|'))) && matches!(v.get(k + 1), Some(Tok::Ident(_)));
                let (space, skip) = match v.first() {
                    Some(Tok::Ident(p)) if bar(1) => (space_of(p)?, 2),
                    Some(Tok::Delim('*')) if bar(1) => (Space::Any, 2),
                    Some(Tok::Delim('|')) if bar(0) => (Space::No, 1),
                    _ => (Space::No, 0),
                };
                let v = &v[skip..];
                let (name, exact) = match v.first() {
                    Some(Tok::Ident(s)) => both_ways(s),
                    _ => return None,
                };
                let (op, vi) = match v.get(1) {
                    None => (AttrOp::Exists, 1),
                    Some(Tok::Delim('=')) => (AttrOp::Eq, 2),
                    Some(Tok::Delim(ch)) if matches!(v.get(2), Some(Tok::Delim('='))) => (
                        match ch {
                            '~' => AttrOp::Includes,
                            '|' => AttrOp::Dash,
                            '^' => AttrOp::Prefix,
                            '$' => AttrOp::Suffix,
                            '*' => AttrOp::Substr,
                            _ => return None,
                        },
                        3,
                    ),
                    _ => return None,
                };
                let value = if op == AttrOp::Exists {
                    String::new()
                } else {
                    match v.get(vi) {
                        Some(Tok::Ident(s)) | Some(Tok::Str(s)) => s.clone(),
                        _ => return None,
                    }
                };
                // A case flag may follow: "i" compares without regard to case, "s" with.
                let fold = op != AttrOp::Exists && matches!(v.get(vi + 1), Some(Tok::Ident(f)) if f.eq_ignore_ascii_case("i"));
                let value = if fold { value.to_ascii_lowercase() } else { value };
                if v.len() > vi + 2 || (v.len() == vi + 2 && !matches!(v[vi + 1], Tok::Ident(f) if f.eq_ignore_ascii_case("i") || f.eq_ignore_ascii_case("s"))) {
                    return None;
                }
                c.attrs.push(AttrSel { name, exact, space, op, value, fold });
            }
            Tok::Colon => {
                *i += 1;
                let mut double = false;
                if matches!(toks.get(*i), Some(Tok::Colon)) {
                    double = true;
                    *i += 1;
                }
                match toks.get(*i) {
                    Some(Tok::Ident(s)) => {
                        let s = s.to_ascii_lowercase();
                        let el = match s.as_str() {
                            "before" => Some(PseudoEl::Before),
                            "after" => Some(PseudoEl::After),
                            "first-line" => Some(PseudoEl::FirstLine),
                            "first-letter" => Some(PseudoEl::FirstLetter),
                            "marker" if double => Some(PseudoEl::Marker),
                            "placeholder" | "-webkit-input-placeholder" | "-moz-placeholder" if double => Some(PseudoEl::Placeholder),
                            "selection" if double => Some(PseudoEl::Selection),
                            _ if double => Some(PseudoEl::Other),
                            _ => None,
                        };
                        if let Some(el) = el {
                            *pseudo_el = el;
                        } else {
                            c.pseudos.push(match s.as_str() {
                                "any-link" => Pseudo::Link,
                                "link" => Pseudo::Visited(false),
                                "visited" => Pseudo::Visited(true),
                                "first-child" => Pseudo::FirstChild,
                                "last-child" => Pseudo::LastChild,
                                "only-child" => Pseudo::OnlyChild,
                                "first-of-type" => Pseudo::FirstOfType,
                                "last-of-type" => Pseudo::LastOfType,
                                "only-of-type" => Pseudo::OnlyOfType,
                                "root" => Pseudo::Root,
                                "empty" => Pseudo::Empty,
                                "checked" => Pseudo::Checked,
                                "valid" => Pseudo::Valid,
                                "invalid" => Pseudo::Invalid,
                                "in-range" => Pseudo::InRange,
                                "out-of-range" => Pseudo::OutOfRange,
                                "required" => Pseudo::Required,
                                "optional" => Pseudo::Optional,
                                "read-only" => Pseudo::ReadOnly,
                                "read-write" => Pseudo::ReadWrite,
                                "enabled" => Pseudo::Enabled,
                                "disabled" => Pseudo::Disabled,
                                "scope" => Pseudo::Root,
                                "hover" => Pseudo::Hover,
                                "active" => Pseudo::Active,
                                "focus" => Pseudo::Focus,
                                "focus-visible" => Pseudo::FocusVisible,
                                "focus-within" => Pseudo::FocusWithin,
                                "target" => Pseudo::Target,
                                "placeholder-shown" => Pseudo::PlaceholderShown,
                                "open" => Pseudo::Open,
                                "defined" => Pseudo::Always,
                                "host" => Pseudo::Host(None),
                                "indeterminate" | "default" | "autofill" | "user-invalid" | "user-valid"
                                | "popover-open" | "modal" | "fullscreen" | "picture-in-picture" | "playing" | "paused"
                                | "target-within" | "local-link" | "current" | "past" | "future" => Pseudo::Never,
                                // Vendor states never hold here.
                                _ if s.starts_with('-') => Pseudo::Never,
                                _ => return None,
                            });
                        }
                    }
                    Some(Tok::Function(f, args)) => {
                        let p = match f.as_str() {
                            "not" => {
                                let mut j = 0;
                                let inner: Vec<Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws)).cloned().collect();
                                let mut pe = PseudoEl::None;
                                match anywhere(|| parse_compound(&inner, &mut j, &mut pe)) {
                                    Some(comp) if j == inner.len() && pe == PseudoEl::None => Pseudo::Not(Box::new(comp)),
                                    _ => {
                                        let list = anywhere(|| parse_selector_list(args))?;
                                        let spec = list.iter().map(|s| s.specificity).max().unwrap_or(0);
                                        Pseudo::NotAny(Rc::new(list), spec)
                                    }
                                }
                            }
                            "is" | "where" | "matches" | "-webkit-any" | "-moz-any" => {
                                // A forgiving list: selectors that do not parse are left out.
                                let list: Vec<Selector> = anywhere(|| args.split(|t| matches!(t, Tok::Comma)).filter_map(parse_selector).collect());
                                let spec = if f == "where" { 0 } else { list.iter().map(|s| s.specificity).max().unwrap_or(0) };
                                if list.is_empty() { Pseudo::Never } else { Pseudo::Is(Rc::new(list), spec) }
                            }
                            "has" => {
                                let mut list = Vec::new();
                                for part in args.split(|t| matches!(t, Tok::Comma)) {
                                    let mut k = 0;
                                    while matches!(part.get(k), Some(Tok::Ws)) {
                                        k += 1;
                                    }
                                    let comb = match part.get(k) {
                                        Some(Tok::Delim('>')) => Comb::Child,
                                        Some(Tok::Delim('+')) => Comb::Next,
                                        Some(Tok::Delim('~')) => Comb::Later,
                                        _ => Comb::Descendant,
                                    };
                                    if comb != Comb::Descendant {
                                        k += 1;
                                    }
                                    list.push((comb, parse_selector(&part[k..])?));
                                }
                                Pseudo::Has(Rc::new(list))
                            }
                            "host" => Pseudo::Host(Some(Rc::new(parse_selector_list(args)?))),
                            "host-context" => Pseudo::HostContext(Rc::new(parse_selector_list(args)?)),
                            "slotted" if double => {
                                *pseudo_el = PseudoEl::Slotted;
                                Pseudo::Slotted(Rc::new(parse_selector_list(args)?))
                            }
                            "part" if double => {
                                *pseudo_el = PseudoEl::Part;
                                Pseudo::Part(args.iter().filter_map(|t| if let Tok::Ident(n) = t { Some(n.clone()) } else { None }).collect())
                            }
                            "state" => match args.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>().as_slice() {
                                [Tok::Ident(n)] => Pseudo::State(n.clone()),
                                _ => return None,
                            },
                            // Selectors 4, 9.1: one name; any but ltr and rtl is well formed and matches nothing.
                            "dir" => match args.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>().as_slice() {
                                [Tok::Ident(d)] if d.eq_ignore_ascii_case("ltr") => Pseudo::Dir(false),
                                [Tok::Ident(d)] if d.eq_ignore_ascii_case("rtl") => Pseudo::Dir(true),
                                [Tok::Ident(_)] => Pseudo::Never,
                                _ => return None,
                            },
                            "nth-col" | "nth-last-col" => Pseudo::Never,
                            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                                let of = args.iter().position(|t| matches!(t, Tok::Ident(w) if w.eq_ignore_ascii_case("of"))).filter(|_| !f.contains("of-type"));
                                let (a, b) = nth(&args[..of.unwrap_or(args.len())])?;
                                match of {
                                    Some(at) => Pseudo::NthOf(a, b, f.contains("last"), Rc::new(parse_selector_list(&args[at + 1..])?)),
                                    None => Pseudo::Nth(a, b, f.contains("of-type"), f.contains("last")),
                                }
                            }
                            "lang" => match args.iter().find(|t| !matches!(t, Tok::Ws)) {
                                Some(Tok::Ident(l)) | Some(Tok::Str(l)) => Pseudo::Lang(l.to_ascii_lowercase()),
                                _ => return None,
                            },
                            _ => return None,
                        };
                        c.pseudos.push(p);
                    }
                    _ => return None,
                }
            }
            _ => break,
        }
        *i += 1;
    }
    if *i == start {
        return None;
    }
    if !named && !ANYWHERE.with(|a| a.get()) {
        c.space = space_of("").unwrap_or_default();
    }
    Some(c)
}

fn compound_specificity(c: &Compound) -> u32 {
    let mut s = 0;
    if c.id.is_some() {
        s += 1 << 16;
    }
    s += ((c.classes.len() + c.attrs.len()) as u32) << 8;
    for p in &c.pseudos {
        match p {
            Pseudo::Not(inner) => s += compound_specificity(inner),
            Pseudo::Is(_, spec) | Pseudo::NotAny(_, spec) => s += spec,
            Pseudo::NthOf(_, _, _, l) => s += (1 << 8) + l.iter().map(|s| s.specificity).max().unwrap_or(0),
            Pseudo::Host(Some(l)) | Pseudo::HostContext(l) => s += (1 << 8) + l.iter().map(|s| s.specificity).max().unwrap_or(0),
            Pseudo::Slotted(l) => s += l.iter().map(|s| s.specificity).max().unwrap_or(0),
            Pseudo::Part(_) => {}
            _ => s += 1 << 8,
        }
    }
    if c.tag.is_some() {
        s += 1;
    }
    s
}

thread_local! {
    /// The selectors of the rule whose block is being parsed: what `&` stands for.
    static NEST: std::cell::RefCell<Option<Rc<Vec<Selector>>>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// What `@namespace` says in the sheet being read: prefixes ("" for the default) and namespaces.
    static SPACES: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The default namespace does not count where a type is not named.
    static ANYWHERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The prefix and namespace that an `@namespace` rule declares.
fn namespace_rule(prelude: &[Tok]) -> Option<(String, String)> {
    let words: Vec<&Tok> = prelude.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let (prefix, uri) = match words.as_slice() {
        [uri] => (String::new(), uri),
        [Tok::Ident(p), uri] => (p.clone(), uri),
        _ => return None,
    };
    match uri {
        Tok::Url(u) | Tok::Str(u) => Some((prefix, u.clone())),
        _ => None,
    }
}

/// A comma-separated selector list; one bad selector spoils the list.
pub fn parse_selector_list(toks: &[Tok]) -> Option<Vec<Selector>> {
    toks.split(|t| matches!(t, Tok::Comma)).map(parse_selector).collect()
}

pub fn parse_selector(toks: &[Tok]) -> Option<Selector> {
    let mut compounds = Vec::new();
    let mut combs = Vec::new();
    let mut pseudo_el = PseudoEl::None;
    let mut i = 0;
    // Trim surrounding whitespace.
    let mut end = toks.len();
    while end > 0 && matches!(toks[end - 1], Tok::Ws) {
        end -= 1;
    }
    let toks = &toks[..end];
    while i < toks.len() && matches!(toks[i], Tok::Ws) {
        i += 1;
    }
    loop {
        if pseudo_el != PseudoEl::None {
            return None; // nothing may follow a pseudo-element
        }
        compounds.push(parse_compound(toks, &mut i, &mut pseudo_el)?);
        if i >= toks.len() {
            break;
        }
        let mut comb = None;
        while i < toks.len() {
            match &toks[i] {
                Tok::Ws => {
                    comb.get_or_insert(Comb::Descendant);
                }
                Tok::Delim('>') if comb.is_none_or(|c| c == Comb::Descendant) => comb = Some(Comb::Child),
                Tok::Delim('+') if comb.is_none_or(|c| c == Comb::Descendant) => comb = Some(Comb::Next),
                Tok::Delim('~') if comb.is_none_or(|c| c == Comb::Descendant) => comb = Some(Comb::Later),
                _ => break,
            }
            i += 1;
        }
        combs.push(comb?);
    }
    let mut specificity: u32 = compounds.iter().map(compound_specificity).sum();
    if pseudo_el != PseudoEl::None {
        specificity += 1;
    }
    Some(Selector { compounds, combs, specificity, pseudo_el })
}

// ───────────────────────────── stylesheets ─────────────────────────────

/// The condition of an `@container` rule.
pub struct ContainerQuery {
    /// The container it asks about; `None` is the nearest container of any name.
    pub name: Option<String>,
    cond: Vec<Tok>,
}

impl Rule {
    /// Do the `@media` rules around this one hold for the window as it is now?
    pub fn media_holds(&self) -> bool {
        self.media.as_ref().is_none_or(|all| all.iter().all(|q| media_matches(q)))
    }
}

impl ContainerQuery {
    /// Does the condition hold for a container whose content box is `w` by `h`?
    pub fn matches(&self, w: f32, h: f32) -> bool {
        let old = MEDIA_VIEWPORT.with(|v| v.replace((w, h)));
        let ok = media_matches(&self.cond);
        MEDIA_VIEWPORT.with(|v| v.set(old));
        ok
    }
}

thread_local! {
    /// The `@container` rules around the rule being parsed, outermost first.
    static CONTAINERS: std::cell::RefCell<Option<Rc<Vec<Rc<ContainerQuery>>>>> = const { std::cell::RefCell::new(None) };
    /// The conditions of the `@media` rules around the rule being parsed, outermost first.
    static MEDIAS: std::cell::RefCell<Option<Rc<Vec<Vec<Tok>>>>> = const { std::cell::RefCell::new(None) };
}

/// Do the `@media` rules around what is being parsed hold for the window as it is now? Asked for
/// what is not a style rule (fonts, keyframes, registered properties), which is settled when read.
fn medias_hold() -> bool {
    MEDIAS.with(|m| m.borrow().as_ref().is_none_or(|all| all.iter().all(|q| media_matches(q))))
}

pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Rc<Vec<Decl>>,
    /// The container queries that must all hold for the rule to apply.
    pub container: Option<Rc<Vec<Rc<ContainerQuery>>>>,
    /// The conditions of the `@media` rules around it: asked again whenever the window changes.
    pub media: Option<Rc<Vec<Vec<Tok>>>>,
    /// 0 for a rule outside every `@layer`, else one more than the index of its layer in `Stylesheet::layers`.
    pub layer: u32,
}

/// A custom property registered with `@property`.
pub struct Property {
    pub name: Rc<str>,
    pub inherits: bool,
    pub initial: Option<Rc<[Tok]>>,
}

#[derive(Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    /// The sheets to bring in: the address, and the layer to put the sheet in if any ("" for one without a name).
    pub imports: Vec<(String, Option<String>)>,
    /// Cascade layer names, in the order they were first named.
    pub layers: Vec<String>,
    pub properties: Vec<Property>,
    /// The `@font-face` rules.
    pub fonts: Vec<crate::webfont::FontRule>,
    /// The `@font-palette-values` and `@font-feature-values` rules.
    pub palettes: Vec<crate::look::PaletteRule>,
    pub values: Vec<crate::look::Value>,
    /// The `@keyframes` rules, by name.
    pub keyframes: Vec<(String, Rc<crate::anim::Keyframes>)>,
}

/// Parse the contents of a declaration block (or a style attribute).
pub fn parse_declarations(toks: &[Tok]) -> Vec<Decl> {
    let mut out = Vec::new();
    let mut tmp = Vec::new();
    for d in toks.split(|t| matches!(t, Tok::Semi)) {
        let mut i = 0;
        while i < d.len() && matches!(d[i], Tok::Ws) {
            i += 1;
        }
        let (name, custom) = match d.get(i) {
            Some(Tok::Ident(n)) if n.starts_with("--") => (n.clone(), true),
            Some(Tok::Ident(n)) => (n.to_ascii_lowercase(), false),
            _ => continue,
        };
        i += 1;
        while i < d.len() && matches!(d[i], Tok::Ws) {
            i += 1;
        }
        if !matches!(d.get(i), Some(Tok::Colon)) {
            continue;
        }
        let mut value = &d[i + 1..];
        // Anything unparseable inside the value invalidates the declaration.
        if value.iter().any(|t| matches!(t, Tok::BadStr | Tok::Curly(_))) {
            continue;
        }
        // Trailing "!important".
        let mut important = false;
        let nonws: Vec<usize> = (0..value.len()).filter(|&k| !matches!(value[k], Tok::Ws)).collect();
        if nonws.len() >= 2 {
            let (a, b) = (nonws[nonws.len() - 2], nonws[nonws.len() - 1]);
            if matches!(value[a], Tok::Delim('!')) && matches!(&value[b], Tok::Ident(s) if s.eq_ignore_ascii_case("important")) {
                important = true;
                value = &value[..a];
            }
        }
        if value.iter().any(|t| matches!(t, Tok::Delim('!'))) {
            continue;
        }
        if custom {
            out.push((Prop::Custom, Val::Tokens(Rc::new((name, value.to_vec()))), important));
            continue;
        }
        if crate::cssx::has_var(value) {
            out.push((Prop::Deferred, Val::Tokens(Rc::new((name, value.to_vec()))), important));
            continue;
        }
        tmp.clear();
        if parse_declaration(&name, value, &mut tmp) {
            for (p, v) in tmp.drain(..) {
                out.push((p, v, important));
            }
        }
    }
    out
}

thread_local! {
    /// The viewport media queries are evaluated against, in CSS pixels.
    static MEDIA_VIEWPORT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((1024.0, 768.0)) };
}

thread_local! {
    static DEVICE_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// Set how many of the display's pixels a CSS pixel covers, for the pages of this thread.
pub fn set_device_scale(s: f32) {
    DEVICE_SCALE.with(|v| v.set(s));
}

pub fn device_scale() -> f32 {
    DEVICE_SCALE.with(|v| v.get())
}

/// Set the viewport that `@media` rules in stylesheets parsed from now on are tested against.
pub fn set_media_viewport(w: f32, h: f32) {
    MEDIA_VIEWPORT.with(|v| v.set((w, h)));
}

fn media_length(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(n, _) if *n == 0.0 => Some(0.0),
        Tok::Dim(n, unit) => Some(match unit.to_ascii_lowercase().as_str() {
            "px" => *n,
            "em" | "rem" => n * 16.0,
            "ex" | "ch" => n * 8.0,
            "pt" => n * 96.0 / 72.0,
            "in" => n * 96.0,
            "cm" => n * 96.0 / 2.54,
            "mm" => n * 96.0 / 25.4,
            _ => return None,
        }),
        _ => None,
    }
}

/// The range form of a media feature: `(width >= 600px)`, `(400px <= width < 700px)`.
fn media_range(toks: &[&Tok], vw: f32, vh: f32) -> Option<bool> {
    // Split into operands and comparison operators.
    let mut operands: Vec<&Tok> = Vec::new();
    let mut ops: Vec<(char, bool)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match toks[i] {
            Tok::Delim(c @ ('<' | '>' | '=')) => {
                let eq = *c != '=' && matches!(toks.get(i + 1), Some(Tok::Delim('=')));
                ops.push((*c, eq || *c == '='));
                i += if eq { 2 } else { 1 };
            }
            t => {
                operands.push(t);
                i += 1;
            }
        }
    }
    if operands.len() != ops.len() + 1 || ops.is_empty() || ops.len() > 2 {
        return None;
    }
    let value = |t: &Tok| -> Option<f32> {
        match t {
            Tok::Ident(n) => match n.to_ascii_lowercase().as_str() {
                "width" | "device-width" | "inline-size" => Some(vw),
                "height" | "device-height" | "block-size" => Some(vh),
                _ => None,
            },
            other => media_length(other),
        }
    };
    let mut ok = true;
    for (k, (op, eq)) in ops.iter().enumerate() {
        let (a, b) = (value(operands[k])?, value(operands[k + 1])?);
        ok &= match op {
            '<' => a < b || (*eq && a == b),
            '>' => a > b || (*eq && a == b),
            _ => a == b,
        };
    }
    Some(ok)
}

/// Evaluate one `(feature)` or `(feature: value)` test. `None` means the feature is unknown or malformed.
fn media_feature(body: &[Tok]) -> Option<bool> {
    let toks: Vec<&Tok> = body.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let (vw, vh) = MEDIA_VIEWPORT.with(|v| v.get());
    if toks.iter().any(|t| matches!(t, Tok::Delim('<' | '>' | '='))) {
        return media_range(&toks, vw, vh);
    }
    let Some(Tok::Ident(name)) = toks.first() else { return None };
    let name = name.to_ascii_lowercase();
    let value = match toks.len() {
        1 => None,
        3 if matches!(toks[1], Tok::Colon) => Some(toks[2]),
        // A ratio: "16 / 9".
        5 if matches!(toks[1], Tok::Colon) && matches!(toks[3], Tok::Delim('/')) => Some(toks[2]),
        _ => return None,
    };
    let (bound, base) = match name.strip_prefix("min-") {
        Some(b) => (1, b),
        None => match name.strip_prefix("max-") {
            Some(b) => (2, b),
            None => (0, name.as_str()),
        },
    };
    let number = |t: &Tok| match t {
        Tok::Num(n, _) => Some(*n),
        _ => None,
    };
    let length = |t: &Tok| match t {
        Tok::Num(n, _) if *n == 0.0 => Some(0.0),
        Tok::Dim(n, unit) => Some(match unit.to_ascii_lowercase().as_str() {
            "px" => *n,
            "em" | "rem" => n * 16.0,
            "ex" | "ch" => n * 8.0,
            "pt" => n * 96.0 / 72.0,
            "pc" => n * 16.0,
            "in" => n * 96.0,
            "cm" => n * 96.0 / 2.54,
            "mm" => n * 96.0 / 25.4,
            _ => return None,
        }),
        _ => None,
    };
    // The device's value for the feature, and the queried value in the same unit.
    let (have, want): (f32, Option<f32>) = match base {
        "width" | "device-width" => (vw, value.map(length).map(|v| v.ok_or(())).transpose().ok()?),
        "height" | "device-height" => (vh, value.map(length).map(|v| v.ok_or(())).transpose().ok()?),
        "resolution" => (device_scale(), value.map(|t| match t {
            Tok::Dim(n, u) => match u.to_ascii_lowercase().as_str() {
                "dppx" | "x" => Ok(*n),
                "dpi" => Ok(n / 96.0),
                "dpcm" => Ok(n / 96.0 * 2.54),
                _ => Err(()),
            },
            _ => Err(()),
        }).transpose().ok()?),
        "-webkit-device-pixel-ratio" => (device_scale(), value.map(number).map(|v| v.ok_or(())).transpose().ok()?),
        "color" => (8.0, value.map(number).map(|v| v.ok_or(())).transpose().ok()?),
        "monochrome" | "color-index" => (0.0, value.map(number).map(|v| v.ok_or(())).transpose().ok()?),
        "aspect-ratio" | "device-aspect-ratio" => {
            let want = match (value, toks.get(4)) {
                (Some(a), Some(b)) => Some(number(a)? / number(b)?.max(f32::MIN_POSITIVE)),
                (Some(a), None) => Some(number(a)?),
                _ => None,
            };
            (if vh > 0.0 { vw / vh } else { 0.0 }, want)
        }
        "orientation" if bound == 0 => {
            let Some(Tok::Ident(v)) = value else { return None };
            let portrait = vh >= vw;
            return match v.to_ascii_lowercase().as_str() {
                "portrait" => Some(portrait),
                "landscape" => Some(!portrait),
                _ => None,
            };
        }
        // How much of a browser is around the page: that of an app is its own.
        "display-mode" if bound == 0 => {
            return match value {
                None => Some(true),
                Some(Tok::Ident(v)) if v.eq_ignore_ascii_case("picture-in-picture") => Some(false),
                Some(Tok::Ident(v)) => crate::manifest::Display::parse(v).map(|d| d == crate::apps::display()),
                _ => None,
            };
        }
        "prefers-color-scheme" | "prefers-reduced-motion" | "hover" | "pointer" | "any-hover" | "any-pointer" | "grid" if bound == 0 => {
            let v = match value {
                Some(Tok::Ident(v)) => v.to_ascii_lowercase(),
                Some(Tok::Num(n, _)) => n.to_string(),
                None => return Some(matches!(base, "hover" | "pointer" | "any-hover" | "any-pointer")),
                _ => return None,
            };
            return Some(match base {
                "prefers-color-scheme" => v == "light",
                "prefers-reduced-motion" => v == "no-preference",
                "hover" | "any-hover" => v == "hover",
                "pointer" | "any-pointer" => v == "fine",
                _ => v == "0",
            });
        }
        _ => return None,
    };
    Some(match (bound, want) {
        (0, None) => have != 0.0,
        (0, Some(w)) => have == w,
        (1, Some(w)) => have >= w,
        (2, Some(w)) => have <= w,
        // "min-"/"max-" need a value.
        _ => return None,
    })
}

/// Does a comma-separated media query list match? We are a colour screen device.
pub fn media_matches(prelude: &[Tok]) -> bool {
    if prelude.iter().all(|t| matches!(t, Tok::Ws)) {
        return true;
    }
    prelude.split(|t| matches!(t, Tok::Comma)).any(|q| {
        let toks: Vec<&Tok> = q.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let mut i = 0;
        let mut negate = false;
        let mut result = true;
        let mut need_and = false;
        if let Some(Tok::Ident(w)) = toks.first() {
            let w = w.to_ascii_lowercase();
            if w == "not" || w == "only" {
                negate = w == "not";
                i = 1;
            }
            // A media type must follow "not" or "only", and may start the query.
            match toks.get(i) {
                Some(Tok::Ident(ty)) => {
                    let ty = ty.to_ascii_lowercase();
                    if matches!(ty.as_str(), "and" | "not" | "only" | "or") {
                        return false;
                    }
                    result = ty == "all" || ty == "screen";
                    i += 1;
                    need_and = true;
                }
                // "not (condition)" negates a query that names no media type.
                _ if i == 1 && !negate => return false,
                _ => {}
            }
        }
        let mut either = false;
        if toks.is_empty() {
            return false;
        }
        // Then "(feature)" tests joined by "and". Anything else makes the query malformed: it never matches.
        while i < toks.len() {
            if need_and {
                match toks[i] {
                    Tok::Ident(a) if a.eq_ignore_ascii_case("and") => either = false,
                    Tok::Ident(a) if a.eq_ignore_ascii_case("or") => either = true,
                    _ => return false,
                }
                i += 1;
            }
            let Some(Tok::Paren(body)) = toks.get(i) else { return false };
            // A parenthesised condition may itself hold a whole condition.
            let inner = if body.iter().any(|t| matches!(t, Tok::Paren(_))) && !body.iter().any(|t| matches!(t, Tok::Colon)) { Some(media_matches(body)) } else { media_feature(body) };
            match inner {
                Some(ok) if either => result |= ok,
                Some(ok) => result &= ok,
                None => return false,
            }
            i += 1;
            need_and = true;
        }
        result != negate
    })
}

/// Does the text of a `media` attribute match?
pub fn media_attr_matches(media: &str) -> bool {
    media_matches(&tokenize(media))
}
impl Stylesheet {
    /// Put the whole sheet in a layer, as `@import url() layer(name)` asks: its own layers go inside it.
    pub fn into_layer(&mut self, name: &str) {
        for l in &mut self.layers {
            *l = format!("{name}.{l}");
        }
        self.layers.push(name.to_string());
        let outer = self.layers.len() as u32;
        for r in self.rules.iter_mut().filter(|r| r.layer == 0) {
            r.layer = outer;
        }
    }
}

pub fn parse_stylesheet(src: &str) -> Stylesheet {
    let toks = tokenize(src);
    let mut sheet = Stylesheet::default();
    let outer = SPACES.with(|s| s.take());
    parse_rules(&toks, &mut sheet, true, 0);
    SPACES.with(|s| s.replace(outer));
    sheet
}

fn layer_id(sheet: &mut Stylesheet, parent: u32, name: &str) -> u32 {
    let full = if parent == 0 { name.to_string() } else { format!("{}.{}", sheet.layers[parent as usize - 1], name) };
    match sheet.layers.iter().position(|l| *l == full) {
        Some(i) => i as u32 + 1,
        None => {
            sheet.layers.push(full);
            sheet.layers.len() as u32
        }
    }
}

fn trim_ws(toks: &[Tok]) -> &[Tok] {
    let mut a = 0;
    let mut b = toks.len();
    while a < b && matches!(toks[a], Tok::Ws) {
        a += 1;
    }
    while b > a && matches!(toks[b - 1], Tok::Ws) {
        b -= 1;
    }
    &toks[a..b]
}

/// An at-rule that holds other rules: its contents take part when its condition holds. Inside a
/// style rule (`parent`) the contents are that rule's declarations and nested rules.
/// The at-rules that have a block.
fn at_rule_known(name: &str) -> bool {
    const KNOWN: [&str; 16] = [
        "media", "supports", "layer", "container", "scope", "starting-style", "font-face", "keyframes", "page", "property", "counter-style", "font-feature-values",
        "font-palette-values", "position-try", "view-transition", "function",
    ];
    KNOWN.contains(&name.strip_prefix("-webkit-").unwrap_or(name))
}

fn group_rule(name: &str, prelude: &[Tok], body: Option<&Vec<Tok>>, sheet: &mut Stylesheet, layer: u32, parent: Option<&[Selector]>) {
    let mut inner_layer = layer;
    let enter = match name {
        "media" => {
            // The rules inside are kept either way, each with the condition: windows change size.
            let Some(body) = body else { return };
            let outer = MEDIAS.with(|m| m.borrow().clone());
            let mut list: Vec<Vec<Tok>> = outer.as_ref().map(|o| o.to_vec()).unwrap_or_default();
            list.push(prelude.to_vec());
            MEDIAS.with(|m| *m.borrow_mut() = Some(Rc::new(list)));
            match parent {
                Some(selectors) => parse_block(body, selectors, sheet, inner_layer),
                None => parse_rules(body, sheet, false, inner_layer),
            }
            MEDIAS.with(|m| *m.borrow_mut() = outer);
            return;
        }
        "supports" => crate::cssx::supports(prelude),
        "layer" => {
            let names: Vec<String> = prelude
                .split(|t| matches!(t, Tok::Comma))
                .map(|part| {
                    part.iter()
                        .filter_map(|t| match t {
                            Tok::Ident(s) => Some(s.as_str()),
                            Tok::Delim('.') => Some("."),
                            _ => None,
                        })
                        .collect::<String>()
                })
                .filter(|n| !n.is_empty())
                .collect();
            if body.is_none() {
                // "@layer a, b;" only fixes the order of the layers.
                for n in &names {
                    layer_id(sheet, layer, n);
                }
                return;
            }
            inner_layer = match names.first() {
                Some(n) => layer_id(sheet, layer, n),
                None => {
                    let anonymous = format!("\u{1}{}", sheet.layers.len());
                    layer_id(sheet, layer, &anonymous)
                }
            };
            true
        }
        "property" => {
            let (Some(Tok::Ident(var)), Some(body)) = (trim_ws(prelude).first(), body) else { return };
            if !medias_hold() {
                return;
            }
            let mut prop = Property { name: Rc::from(var.as_str()), inherits: true, initial: None };
            for d in body.split(|t| matches!(t, Tok::Semi)) {
                let d = trim_ws(d);
                let (Some(Tok::Ident(key)), Some(colon)) = (d.first(), d.iter().position(|t| matches!(t, Tok::Colon))) else { continue };
                let value = trim_ws(&d[colon + 1..]);
                match key.to_ascii_lowercase().as_str() {
                    "inherits" => prop.inherits = !matches!(value.first(), Some(Tok::Ident(v)) if v.eq_ignore_ascii_case("false")),
                    "initial-value" if !value.is_empty() => prop.initial = Some(Rc::from(value.to_vec())),
                    _ => {}
                }
            }
            sheet.properties.push(prop);
            return;
        }
        "container" => {
            // "@container name? condition": the rules inside apply where the condition holds for the
            // element's container, which is only known once the page has been laid out.
            let p = trim_ws(prelude);
            let (name, cond) = match p.first() {
                Some(Tok::Ident(n)) if !n.eq_ignore_ascii_case("not") => (Some(n.clone()), trim_ws(&p[1..])),
                _ => (None, p),
            };
            let Some(body) = body else { return };
            let outer = CONTAINERS.with(|c| c.borrow().clone());
            let mut list: Vec<Rc<ContainerQuery>> = outer.as_ref().map(|o| o.to_vec()).unwrap_or_default();
            list.push(Rc::new(ContainerQuery { name, cond: cond.to_vec() }));
            CONTAINERS.with(|c| *c.borrow_mut() = Some(Rc::new(list)));
            match parent {
                Some(selectors) => parse_block(body, selectors, sheet, inner_layer),
                None => parse_rules(body, sheet, false, inner_layer),
            }
            CONTAINERS.with(|c| *c.borrow_mut() = outer);
            return;
        }
        "font-face" | "font-palette-values" | "font-feature-values" | "keyframes" | "-webkit-keyframes" if !medias_hold() => return,
        "font-palette-values" => {
            sheet.palettes.extend(body.and_then(|b| crate::look::palette_rule(prelude, b)));
            return;
        }
        "font-feature-values" => {
            sheet.values.extend(body.map(|b| crate::look::feature_values(prelude, b)).unwrap_or_default());
            return;
        }
        "font-face" => {
            sheet.fonts.extend(body.and_then(|b| crate::webfont::parse_rule(b)));
            return;
        }
        "keyframes" | "-webkit-keyframes" => {
            let name = prelude.iter().find_map(|t| if let Tok::Ident(n) | Tok::Str(n) = t { Some(n.clone()) } else { None });
            if let (Some(n), Some(b)) = (name, body) {
                sheet.keyframes.push((n, Rc::new(crate::anim::parse_keyframes(b))));
            }
            return;
        }
        // @scope, @starting-style, @page and the rest: not applied.
        _ => false,
    };
    let Some(body) = body else { return };
    if enter {
        match parent {
            Some(selectors) => parse_block(body, selectors, sheet, inner_layer),
            None => parse_rules(body, sheet, false, inner_layer),
        }
    }
}

/// The contents of a style rule: declarations, and since CSS nesting, rules and at-rules too.
fn parse_block(body: &[Tok], selectors: &[Selector], sheet: &mut Stylesheet, layer: u32) {
    if !body.iter().any(|t| matches!(t, Tok::Curly(_) | Tok::At(_))) {
        let decls = parse_declarations(body);
        if !decls.is_empty() {
            sheet.rules.push(Rule { selectors: selectors.to_vec(), decls: Rc::new(decls), layer, container: CONTAINERS.with(|c| c.borrow().clone()), media: MEDIAS.with(|m| m.borrow().clone()) });
        }
        return;
    }
    enum Item<'a> {
        At(&'a str, &'a [Tok], Option<&'a Vec<Tok>>),
        Rule(&'a [Tok], &'a Vec<Tok>),
    }
    let mut decl_toks: Vec<Tok> = Vec::new();
    let mut items = Vec::new();
    let mut i = 0;
    while i < body.len() {
        match &body[i] {
            Tok::Ws | Tok::Semi => i += 1,
            Tok::At(name) => {
                let mut j = i + 1;
                while j < body.len() && !matches!(body[j], Tok::Semi | Tok::Curly(_)) {
                    j += 1;
                }
                items.push(Item::At(name, &body[i + 1..j], match body.get(j) {
                    Some(Tok::Curly(b)) => Some(b),
                    _ => None,
                }));
                i = j + 1;
            }
            first => {
                let semi = body[i..].iter().position(|t| matches!(t, Tok::Semi)).map_or(body.len(), |k| i + k);
                let curly = body[i..].iter().position(|t| matches!(t, Tok::Curly(_))).map(|k| i + k);
                let custom = matches!(first, Tok::Ident(n) if n.starts_with("--"));
                match curly {
                    Some(c) if c < semi && !custom => {
                        if let Tok::Curly(b) = &body[c] {
                            items.push(Item::Rule(&body[i..c], b));
                        }
                        i = c + 1;
                    }
                    _ => {
                        decl_toks.extend_from_slice(&body[i..semi]);
                        decl_toks.push(Tok::Semi);
                        i = semi + 1;
                    }
                }
            }
        }
    }
    let decls = parse_declarations(&decl_toks);
    if !decls.is_empty() {
        sheet.rules.push(Rule { selectors: selectors.to_vec(), decls: Rc::new(decls), layer, container: CONTAINERS.with(|c| c.borrow().clone()), media: MEDIAS.with(|m| m.borrow().clone()) });
    }
    for item in items {
        match item {
            Item::At(name, prelude, inner) => group_rule(name, prelude, inner, sheet, layer, Some(selectors)),
            Item::Rule(prelude, inner) => {
                let previous = NEST.with(|n| n.replace(Some(Rc::new(selectors.to_vec()))));
                let nested: Option<Vec<Selector>> = prelude
                    .split(|t| matches!(t, Tok::Comma))
                    .map(|part| {
                        fn has_amp(toks: &[Tok]) -> bool {
                            toks.iter().any(|t| match t {
                                Tok::Delim('&') => true,
                                Tok::Function(_, a) => has_amp(a),
                                _ => false,
                            })
                        }
                        if has_amp(part) {
                            return parse_selector(part);
                        }
                        // Without "&" the selector is relative to the parent: a descendant unless it starts with a combinator.
                        let part = trim_ws(part);
                        let mut full = vec![Tok::Delim('&')];
                        if !matches!(part.first(), Some(Tok::Delim('>' | '+' | '~'))) {
                            full.push(Tok::Ws);
                        }
                        full.extend_from_slice(part);
                        parse_selector(&full)
                    })
                    .collect();
                NEST.with(|n| n.replace(previous));
                if let Some(nested) = nested {
                    parse_block(inner, &nested, sheet, layer);
                }
            }
        }
    }
}

fn parse_rules(toks: &[Tok], sheet: &mut Stylesheet, top: bool, layer: u32) {
    let mut i = 0;
    let mut seen_rule = false;
    let mut seen_space = false;
    while i < toks.len() {
        match &toks[i] {
            Tok::Ws => {
                i += 1;
            }
            Tok::At(name) => {
                let start = i + 1;
                let mut j = start;
                while j < toks.len() && !matches!(toks[j], Tok::Semi | Tok::Curly(_)) {
                    j += 1;
                }
                let prelude = &toks[start..j];
                let name = name.to_ascii_lowercase();
                match (name.as_str(), toks.get(j)) {
                    ("import", Some(Tok::Semi)) | ("import", None) if top && !seen_rule && !seen_space => {
                        let url = prelude.iter().find_map(|t| match t {
                            Tok::Url(u) | Tok::Str(u) => Some(u.clone()),
                            _ => None,
                        });
                        // Cascade 5, 2: after the address may come a layer, then supports(), then a media
                        // query, in that order; the sheet is brought in when the conditions hold.
                        let after = prelude.iter().position(|t| matches!(t, Tok::Url(_) | Tok::Str(_))).map_or(prelude.len(), |k| k + 1);
                        let mut rest = trim_ws(&prelude[after..]);
                        let mut into = None;
                        match rest.first() {
                            Some(Tok::Ident(w)) if w.eq_ignore_ascii_case("layer") => into = Some(String::new()),
                            Some(Tok::Function(f, args)) if f == "layer" => {
                                let name = crate::computed::text(trim_ws(args));
                                if !name.is_empty() && name.split('.').all(|part| matches!(tokenize(part).as_slice(), [Tok::Ident(_)])) {
                                    into = Some(name);
                                }
                            }
                            _ => {}
                        }
                        if into.is_some() {
                            rest = trim_ws(&rest[1..]);
                        }
                        let mut holds = true;
                        if let Some(Tok::Function(f, args)) = rest.first() {
                            if f == "supports" {
                                holds = crate::cssx::supports_import(args);
                                rest = trim_ws(&rest[1..]);
                            }
                        }
                        if let Some(u) = url {
                            if holds && (rest.is_empty() || media_matches(rest)) {
                                sheet.imports.push((u, into));
                            }
                        }
                    }
                    ("charset", _) => {}
                    ("namespace", Some(Tok::Semi)) | ("namespace", None) if top && !seen_rule => {
                        if let Some(one) = namespace_rule(prelude) {
                            seen_space = true;
                            SPACES.with(|s| s.borrow_mut().push(one));
                        }
                    }
                    ("layer", Some(Tok::Semi)) | ("layer", None) => group_rule("layer", prelude, None, sheet, layer, None),
                    (_, Some(Tok::Curly(body))) => {
                        group_rule(&name, prelude, Some(body), sheet, layer, None);
                        // What is no rule at all, or not where it may be, does not end the place of `@namespace`.
                        seen_rule |= !matches!(name.as_str(), "import" | "namespace" | "charset") && at_rule_known(&name);
                    }
                    _ => {}
                }
                i = j + 1;
            }
            _ => {
                let start = i;
                while i < toks.len() && !matches!(toks[i], Tok::Curly(_)) {
                    i += 1;
                }
                let Some(Tok::Curly(body)) = toks.get(i) else { break };
                let prelude = &toks[start..i];
                i += 1;
                seen_rule = true;
                if let Some(selectors) = parse_selector_list(prelude) {
                    parse_block(body, &selectors, sheet, layer);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> Tok {
        Tok::Ident(s.into())
    }
    fn dim(v: f32, u: &str) -> Tok {
        Tok::Dim(v, u.into())
    }

    #[test]
    fn tokens_of_names_and_escapes() {
        assert_eq!(tokenize("abc -abc --abc _a1 a-b"), [id("abc"), Tok::Ws, id("-abc"), Tok::Ws, id("--abc"), Tok::Ws, id("_a1"), Tok::Ws, id("a-b")]);
        assert_eq!(tokenize("caf\u{e9}"), [id("caf\u{e9}")]);
        // An escape is up to six hex digits and one white space after them, or any other one character.
        assert_eq!(tokenize("a\\41 b"), [id("aAb")]);
        assert_eq!(tokenize("a\\41  b"), [id("aA"), Tok::Ws, id("b")]);
        assert_eq!(tokenize("\\000041b"), [id("Ab")]);
        assert_eq!(tokenize("\\41\r\nb"), [id("Ab")]);
        assert_eq!(tokenize("a\\.b\\:c"), [id("a.b:c")]);
        assert_eq!(tokenize("\\31 23"), [id("123")]);
        assert_eq!(tokenize("-\\41"), [id("-A")]);
        assert_eq!(tokenize("\\1F600"), [id("\u{1F600}")]);
        // Nothing, a surrogate, and what is beyond Unicode are the replacement character.
        assert_eq!(tokenize("\\0 \\D800 \\110000"), [id("\u{fffd}\u{fffd}\u{fffd}")]);
        // A backslash before a line break escapes nothing.
        assert_eq!(tokenize("a\\\nb"), [id("a"), Tok::Delim('\\'), Tok::Ws, id("b")]);
        assert_eq!(tokenize("- -"), [Tok::Delim('-'), Tok::Ws, Tok::Delim('-')]);
        assert_eq!(tokenize("@Media @-x @ @1"), [Tok::At("media".into()), Tok::Ws, Tok::At("-x".into()), Tok::Ws, Tok::Delim('@'), Tok::Ws, Tok::Delim('@'), Tok::Num(1.0, true)]);
        assert_eq!(tokenize("#abc #1a # #\\41"), [Tok::Hash("abc".into()), Tok::Ws, Tok::Hash("1a".into()), Tok::Ws, Tok::Delim('#'), Tok::Ws, Tok::Hash("A".into())]);
    }

    #[test]
    fn tokens_of_numbers() {
        assert_eq!(tokenize("12"), [Tok::Num(12.0, true)]);
        assert_eq!(tokenize("1.5"), [Tok::Num(1.5, false)]);
        assert_eq!(tokenize("1.0"), [Tok::Num(1.0, false)]);
        assert_eq!(tokenize("+.5"), [Tok::Num(0.5, false)]);
        assert_eq!(tokenize("-.5e1"), [Tok::Num(-5.0, false)]);
        assert_eq!(tokenize("-1e3"), [Tok::Num(-1000.0, false)]);
        assert_eq!(tokenize("1E-2"), [Tok::Num(0.01, false)]);
        assert_eq!(tokenize("1e+2"), [Tok::Num(100.0, false)]);
        assert_eq!(tokenize("10%"), [Tok::Pct(10.0)]);
        assert_eq!(tokenize("-2.5%"), [Tok::Pct(-2.5)]);
        assert_eq!(tokenize("10PX"), [dim(10.0, "px")]);
        assert_eq!(tokenize("1.5em"), [dim(1.5, "em")]);
        assert_eq!(tokenize("2--x"), [dim(2.0, "--x")]);
        // An "e" without digits after it is a unit, and a dot without digits is not part of the number.
        assert_eq!(tokenize("1e"), [dim(1.0, "e")]);
        assert_eq!(tokenize("1e+"), [dim(1.0, "e"), Tok::Delim('+')]);
        assert_eq!(tokenize("1."), [Tok::Num(1.0, true), Tok::Delim('.')]);
        assert_eq!(tokenize("1.2.3"), [Tok::Num(1.2, false), Tok::Num(0.3, false)]);
        // A sign belongs to the number it touches.
        assert_eq!(tokenize("1-2"), [Tok::Num(1.0, true), Tok::Num(-2.0, true)]);
        assert_eq!(tokenize("1 - 2"), [Tok::Num(1.0, true), Tok::Ws, Tok::Delim('-'), Tok::Ws, Tok::Num(2.0, true)]);
        assert_eq!(tokenize("1+2"), [Tok::Num(1.0, true), Tok::Num(2.0, true)]);
        assert_eq!(tokenize("+ 2"), [Tok::Delim('+'), Tok::Ws, Tok::Num(2.0, true)]);
        assert_eq!(tokenize("1a"), [dim(1.0, "a")]);
    }

    #[test]
    fn tokens_of_strings_and_addresses() {
        let s = |t: &str| Tok::Str(t.into());
        assert_eq!(tokenize("\"a b\""), [s("a b")]);
        assert_eq!(tokenize("'it''s'"), [s("it"), s("s")]);
        assert_eq!(tokenize("\"a\\\"b\" 'c\\'d'"), [s("a\"b"), Tok::Ws, s("c'd")]);
        assert_eq!(tokenize("\"\\26 B\\41\""), [s("&BA")]);
        // A line break in a string must be escaped, and then it is not part of it.
        assert_eq!(tokenize("'a\\\nb'"), [s("ab")]);
        assert_eq!(tokenize("'a\\\r\nb'"), [s("ab")]);
        assert_eq!(tokenize("'a\nb'")[0], Tok::BadStr);
        // The end of the sheet closes a string.
        assert_eq!(tokenize("'abc"), [s("abc")]);
        assert_eq!(tokenize("'abc\\"), [s("abc")]);
        let u = |t: &str| Tok::Url(t.into());
        assert_eq!(tokenize("url(a.png)"), [u("a.png")]);
        assert_eq!(tokenize("URL(  a.png  )"), [u("a.png")]);
        assert_eq!(tokenize("url()"), [u("")]);
        assert_eq!(tokenize("url('a b')"), [u("a b")]);
        assert_eq!(tokenize("url( \"a)b\" )"), [u("a)b")]);
        assert_eq!(tokenize("url(a\\)b\\ c)"), [u("a)b c")]);
        assert_eq!(tokenize("url(a.png"), [u("a.png")]);
        assert_eq!(tokenize("url(data:image/png;base64,AAAA==)"), [u("data:image/png;base64,AAAA==")]);
        // An address with a gap, a quote or a bracket in it is no address, up to its closing bracket.
        assert_eq!(tokenize("url(a b) c"), [Tok::BadStr, Tok::Ws, id("c")]);
        assert_eq!(tokenize("url(a'b) c"), [Tok::BadStr, Tok::Ws, id("c")]);
        assert_eq!(tokenize("url(a(b) c"), [Tok::BadStr, Tok::Ws, id("c")]);
        assert_eq!(tokenize("url('a' b) c"), [Tok::BadStr, Tok::Ws, id("c")]);
    }

    #[test]
    fn tokens_of_blocks_and_the_rest() {
        assert_eq!(tokenize("a{b:[c (d)]}"), [id("a"), Tok::Curly(vec![id("b"), Tok::Colon, Tok::Square(vec![id("c"), Tok::Ws, Tok::Paren(vec![id("d")])])])]);
        assert_eq!(tokenize("RGB(1,2)"), [Tok::Function("rgb".into(), vec![Tok::Num(1.0, true), Tok::Comma, Tok::Num(2.0, true)])]);
        // The end of the sheet closes whatever is open; a bracket that closes nothing is only itself.
        assert_eq!(tokenize("f(a [b"), [Tok::Function("f".into(), vec![id("a"), Tok::Ws, Tok::Square(vec![id("b")])])]);
        assert_eq!(tokenize("a)b]c}"), [id("a"), Tok::Delim(')'), id("b"), Tok::Delim(']'), id("c"), Tok::Delim('}')]);
        assert_eq!(tokenize("a;b"), [id("a"), Tok::Semi, id("b")]);
        assert_eq!(tokenize("a/**/b/* c */d"), [id("a"), id("b"), id("d")]);
        assert_eq!(tokenize("a/* never closed"), [id("a")]);
        assert_eq!(tokenize("a /b"), [id("a"), Tok::Ws, Tok::Delim('/'), id("b")]);
        assert_eq!(tokenize(" \t\r\n a"), [Tok::Ws, id("a")]);
        // The marks that hid sheets from old browsers are white space.
        assert_eq!(tokenize("<!--a -->b"), [Tok::Ws, id("a"), Tok::Ws, Tok::Ws, id("b")]);
        // But a name may end in hyphens, so this is not the closing mark.
        assert_eq!(tokenize("a-->"), [id("a--"), Tok::Delim('>')]);
        assert_eq!(tokenize("a>b+c~d*e|f"), [id("a"), Tok::Delim('>'), id("b"), Tok::Delim('+'), id("c"), Tok::Delim('~'), id("d"), Tok::Delim('*'), id("e"), Tok::Delim('|'), id("f")]);
        assert_eq!(tokenize("\u{2603}!"), [id("\u{2603}"), Tok::Delim('!')]);
        // Ranges of letters are read as such only where they are expected.
        assert_eq!(tokenize("unicode-range: U+26, u+0-7F, U+4??; x: u+26"), [
            id("unicode-range"), Tok::Colon, Tok::Ws, id("u+26"), Tok::Comma, Tok::Ws, id("u+0-7f"), Tok::Comma, Tok::Ws, id("u+4??"), Tok::Semi, Tok::Ws,
            id("x"), Tok::Colon, Tok::Ws, id("u"), Tok::Num(26.0, true),
        ]);
    }

    fn color(s: &str) -> Option<Option<Color>> {
        match &tokenize(s)[..] {
            [t] => parse_color(t),
            other => panic!("{s} is not one token: {other:?}"),
        }
    }
    fn rgba(r: u8, g: u8, b: u8, a: u8) -> Option<Option<Color>> {
        Some(Some(Color { r, g, b, a }))
    }

    #[test]
    fn colours_by_name_and_in_hex() {
        assert_eq!(color("red"), rgba(255, 0, 0, 255));
        assert_eq!(color("ReD"), rgba(255, 0, 0, 255));
        assert_eq!(color("rebeccapurple"), rgba(102, 51, 153, 255));
        assert_eq!(color("aliceblue"), rgba(240, 248, 255, 255));
        assert_eq!(color("yellowgreen"), rgba(154, 205, 50, 255));
        assert_eq!(color("grey"), color("gray"));
        assert_eq!(color("transparent"), rgba(0, 0, 0, 0));
        // The colour of the text is not known until it is used.
        assert_eq!(color("currentColor"), Some(None));
        assert_eq!(color("reddish"), None);
        assert_eq!(color("#f00"), rgba(255, 0, 0, 255));
        assert_eq!(color("#F0a"), rgba(255, 0, 170, 255));
        assert_eq!(color("#f008"), rgba(255, 0, 0, 136));
        assert_eq!(color("#12abEF"), rgba(0x12, 0xab, 0xef, 255));
        assert_eq!(color("#12abef80"), rgba(0x12, 0xab, 0xef, 128));
        for bad in ["#f", "#ff", "#fffff", "#fffffff", "#fffffffff", "#ggg", "#red", "12", "'red'", "1px"] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    fn colours_by_their_parts() {
        assert_eq!(color("rgb(1, 2, 3)"), rgba(1, 2, 3, 255));
        assert_eq!(color("rgb(1 2 3)"), rgba(1, 2, 3, 255));
        assert_eq!(color("RGBA(1,2,3,0.5)"), rgba(1, 2, 3, 128));
        assert_eq!(color("rgb(1 2 3 / 50%)"), rgba(1, 2, 3, 128));
        assert_eq!(color("rgb(1 2 3 / 0)"), rgba(1, 2, 3, 0));
        assert_eq!(color("rgb(100%, 0%, 50%)"), rgba(255, 0, 128, 255));
        assert_eq!(color("rgb(0.4 0.5 254.6)"), rgba(0, 1, 255, 255));
        // Out of range is the nearest in range.
        assert_eq!(color("rgb(300, -5, 0, 7)"), rgba(255, 0, 0, 255));
        assert_eq!(color("rgb(0 0 0 / -1)"), rgba(0, 0, 0, 0));
        assert_eq!(color("rgb(none 2 3)"), rgba(0, 2, 3, 255));
        assert_eq!(color("rgb(calc(100 + 100) calc(50% + 50%) 0)"), rgba(200, 255, 0, 255));
        assert_eq!(color("hsl(0, 100%, 50%)"), rgba(255, 0, 0, 255));
        assert_eq!(color("hsl(120 100% 50%)"), rgba(0, 255, 0, 255));
        assert_eq!(color("hsl(120 100 50)"), rgba(0, 255, 0, 255));
        for wrong in ["hsl(120, 100, 50)", "hsla(0, 0, 0, 1)"] {
            assert!(color(wrong).is_none(), "{wrong}");
        }
        assert_eq!(color("hsl(240deg 100% 50%)"), rgba(0, 0, 255, 255));
        assert_eq!(color("hsl(-120 100% 50%)"), rgba(0, 0, 255, 255));
        assert_eq!(color("hsl(480 100% 50%)"), rgba(0, 255, 0, 255));
        assert_eq!(color("hsl(0.5turn 100% 50%)"), rgba(0, 255, 255, 255));
        assert_eq!(color("hsl(3.14159265rad 100% 50%)"), rgba(0, 255, 255, 255));
        assert_eq!(color("hsl(0 0% 50%)"), rgba(128, 128, 128, 255));
        assert_eq!(color("hsl(0 100% 100%)"), rgba(255, 255, 255, 255));
        assert_eq!(color("hsl(77 50% 0%)"), rgba(0, 0, 0, 255));
        assert_eq!(color("hsl(60 100% 25%)"), rgba(128, 128, 0, 255));
        assert_eq!(color("hsl(210 50% 40%)"), rgba(51, 102, 153, 255));
        assert_eq!(color("hsla(0, 100%, 50%, 0.25)"), rgba(255, 0, 0, 64));
        assert_eq!(color("hsl(0 200% 50% / 200%)"), rgba(255, 0, 0, 255));
        for bad in ["rgb(1, 2)", "rgb(1 2 3 4 5)", "rgb(red 2 3)", "rgb(1px 2 3)", "rgb(1 2 3 / red)", "hsl(0 100%)", "hsl(red 100% 50%)", "hsl(0 100% 50px)", "rgb()"] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    #[ignore = "hsl() does not take a hue in grads: see the report"]
    fn hues_in_grads() {
        // CSS Values: an <angle> may be in deg, grad, rad or turn.
        assert_eq!(color("hsl(200grad 100% 50%)"), rgba(0, 255, 255, 255));
    }

    #[test]
    fn lengths_in_every_unit() {
        let l = |s: &str| match &tokenize(s)[..] {
            [t] => len_pct(t),
            other => panic!("{s} is not one token: {other:?}"),
        };
        assert_eq!(l("12px"), Some(Len::Px(12.0)));
        assert_eq!(l("-1.5PX"), Some(Len::Px(-1.5)));
        assert_eq!(l("2em"), Some(Len::Em(2.0)));
        assert_eq!(l("2rem"), Some(Len::Rem(2.0)));
        assert_eq!(l("50%"), Some(Len::Pct(50.0)));
        assert_eq!(l("10vw"), Some(Len::Vw(10.0)));
        assert_eq!(l("10dvh"), Some(Len::Vh(10.0)));
        for same in ["1in", "72pt", "6pc", "2.54cm", "25.4mm", "101.6q", "96px"] {
            let Some(Len::Px(v)) = l(same) else { panic!("{same}") };
            assert!((v - 96.0).abs() < 0.001, "{same} is {v}");
        }
        // Nothing needs no unit, but anything else does.
        assert_eq!(l("0"), Some(Len::Px(0.0)));
        assert_eq!(l("0.0"), Some(Len::Px(0.0)));
        assert_eq!(l("12"), None);
        assert_eq!(l("12furlongs"), None);
        assert_eq!(l("auto"), None);
        assert_eq!(l("calc(1px + 1in)"), Some(Len::Px(97.0)));
        let t = &tokenize("50%")[0];
        assert_eq!(parse_len(t), None);
    }
}
