//! What scripts and the pointer ask of a drawing: which shape is under a point, how large a
//! shape is, where it stands, how long a path is and where its text has gone (SVG 2, 4 and 11.5).
//! Here too is the content of a `<foreignObject>`, which the page's own layout draws.

use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::layout::Image;
use crate::map::HashMap;
use crate::style::{Style, StyleTree};
use crate::svg::{bounds_of, is_svg, outline, own_matrix, pen, root, standing, style, walk, Cx, Mode, Probed, Rect};
use crate::vector::{cover, length, point_at, stroke, Mat, Pt, Source, Tile};
use std::rc::Rc;

/// The drawing an element belongs to: the outermost `<svg>` above it, or itself.
pub fn outermost(dom: &Dom, node: NodeId) -> Option<NodeId> {
    let mut found = None;
    let mut cur = Some(node);
    while let Some(n) = cur {
        let Some(e) = dom.element(n).filter(|e| is_svg(e)) else { break };
        if e.tag == "svg" {
            found = Some(n);
        }
        cur = dom.up(n);
    }
    found
}

/// The element of a drawing under a point of its box, or none where nothing is drawn.
pub fn hit(dom: &Dom, styles: &StyleTree, pictures: &HashMap<NodeId, Rc<Image>>, top: NodeId, size: (f32, f32), at: (f32, f32)) -> Option<NodeId> {
    thread_local!(static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::new()));
    FONTS.with(|f| {
        let mut fonts = f.try_borrow_mut().ok()?;
        let mut cx = Cx::new(dom, styles, &mut fonts, (1, 1), Mode::Hit);
        cx.pictures = Some(pictures);
        let (st, m) = root(&mut cx, top, size.0, size.1, 1.0)?;
        // The one pixel there is lies around the point.
        let m = Mat::shift(0.5 - at.0, 0.5 - at.1).then(&m);
        for &c in &dom.nodes[top].children {
            walk(&mut cx, c, m, &st, false, 0);
        }
        cx.hit
    })
}

/// Is a point inside some outlines?
fn inside(polys: &[Vec<Pt>], evenodd: bool, x: f32, y: f32) -> bool {
    // Looked at closely: a pixel is a sixteenth of a unit.
    let m = Mat::shift(0.5, 0.5).then(&Mat::stretch(16.0, 16.0)).then(&Mat::shift(-x, -y));
    let there: Vec<Vec<Pt>> = polys.iter().map(|c| c.iter().map(|p| m.apply(*p)).collect()).collect();
    cover(&there, 1, 1, evenodd).is_some_and(|k| k.cov.first().is_some_and(|c| *c >= 128))
}

/// Answer a script's question about an element of the drawing `top`, whose box on the page is
/// `place` (left, top, right, bottom). The answers are numbers:
/// `bbox` x, y, width, height in the element's own units; `ctm` and `screen` a matrix, to its
/// viewport and to the page; `view` the width and height of its viewport and its font size; `rect` left, top, right, bottom on the page; `length`; `point` x, y
/// at `a` along; `fill` and `stroke` whether (a, b) is inside; `text` the length of its text;
/// `chars` how many characters; `sub` the length of `b` characters from `a`; `char` the start,
/// end, cell and turn of character `a`; `charAt` the character at (a, b); `hit` the element of
/// the drawing at the point (a, b) of the page.
#[allow(clippy::too_many_arguments)]
pub fn ask(dom: &Dom, styles: &StyleTree, fonts: &mut Fonts, top: NodeId, node: NodeId, place: (f32, f32, f32, f32), what: &str, a: f64, b: f64) -> Option<Vec<f64>> {
    let (a, b) = (a as f32, b as f32);
    if what == "hit" {
        // The element of the drawing at a point of the page.
        let found = hit(dom, styles, &HashMap::default(), top, (place.2 - place.0, place.3 - place.1), (a - place.0, b - place.1))?;
        return Some(vec![found as f64]);
    }
    let texty = matches!(what, "text" | "chars" | "sub" | "char" | "charAt");
    // Text is laid out as a whole, whichever part of it is asked about.
    let subject = if texty {
        let mut cur = Some(node);
        loop {
            let n = cur?;
            let e = dom.element(n).filter(|e| is_svg(e))?;
            if e.tag == "text" {
                break n;
            }
            cur = dom.up(n);
        }
    } else {
        // So is a part of it: it stands where the text does.
        std::iter::successors(Some(node), |&n| dom.up(n)).take_while(|&n| dom.element(n).is_some_and(is_svg)).find(|&n| dom.tag(n) == "text").unwrap_or(node)
    };
    let e = dom.element(subject).filter(|e| is_svg(e))?;
    let (w, h) = (place.2 - place.0, place.3 - place.1);
    let mut cx = Cx::new(dom, styles, fonts, (1, 1), Mode::Bounds);
    let (top_st, m0) = root(&mut cx, top, w, h, 1.0)?;
    // As it is at this moment.
    cx.now = Some(crate::smil::now());
    let whole = cx.view;
    let found = if subject == top {
        Some(Probed { m: m0, port: Mat::ID, parent: top_st.clone(), view: whole })
    } else {
        cx.probe = Some(subject);
        for &c in &dom.nodes[top].children {
            walk(&mut cx, c, m0, &top_st, false, 0);
        }
        cx.probe = None;
        cx.probed.take()
    };
    let (at, st, copied) = match found {
        Some(p) => {
            let st = if subject == top { top_st.clone() } else { style(&cx, subject, &p.parent, false)? };
            (p, st, false)
        }
        // Not drawn where it stands (kept in defs, say): measured by itself.
        None => {
            let st = standing(&cx, subject).0;
            let parent = dom.up(subject).filter(|&p| dom.element(p).is_some_and(is_svg)).map_or_else(|| st.clone(), |p| standing(&cx, p).0);
            let mut m = m0;
            let above: Vec<NodeId> = std::iter::successors(Some(subject), |&n| dom.up(n)).take_while(|&n| n != top).collect();
            for &n in above.iter().rev() {
                let Some(e) = dom.element(n) else { continue };
                let (st, up) = (standing(&cx, n).0, dom.up(n).map_or_else(|| parent.clone(), |p| standing(&cx, p).0));
                m = m.then(&own_matrix(&mut cx, n, e, &st, &up, true));
            }
            (Probed { m, port: cx.port, parent, view: whole }, st, true)
        }
    };
    cx.view = at.view;
    cx.zoom = at.m.scale();
    let bbox = |cx: &mut Cx| -> Option<Rect> {
        if subject != node {
            let laid = crate::svgtext::layout(cx, subject, &st, copied, at.m.scale());
            let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in laid.runs.iter().filter(|r| dom.holds(node, Some(r.node))).flat_map(|r| &r.cells).flat_map(|c| &c.0) {
                r = [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)];
            }
            return (r[0] <= r[2]).then(|| (r[0], r[1], r[2] - r[0], r[3] - r[1]));
        }
        if e.tag != "svg" {
            return bounds_of(cx, subject, &at.parent, copied);
        }
        // The drawing itself: all that is in it, in its own units.
        cx.bounds = None;
        for &c in &dom.nodes[subject].children {
            walk(cx, c, Mat::ID, &st, false, 0);
        }
        cx.bounds.take().map(|b| (b[0], b[1], b[2] - b[0], b[3] - b[1]))
    };
    let matrix = |m: Mat| vec![m.a as f64, m.b as f64, m.c as f64, m.d as f64, m.e as f64, m.f as f64];
    let onto_page = Mat::shift(place.0, place.1).then(&at.m);
    Some(match what {
        "bbox" => {
            let r = bbox(&mut cx).unwrap_or((0.0, 0.0, 0.0, 0.0));
            vec![r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64]
        }
        // What percentages of lengths are of, and the size of the letters.
        "view" if node == top => vec![w as f64, h as f64, st.font_size as f64],
        "view" => vec![at.view.0 as f64, at.view.1 as f64, st.font_size as f64],
        "ctm" => matrix(at.port.inverse()?.then(&at.m)),
        "screen" => matrix(onto_page),
        // What is not drawn where it stands has no place on the page.
        "rect" if copied => return None,
        "rect" => {
            // The stroke does not count, as it does not in other browsers.
            let r = bbox(&mut cx)?;
            let pts = [(r.0, r.1), (r.0 + r.2, r.1), (r.0 + r.2, r.1 + r.3), (r.0, r.1 + r.3)].map(|p| onto_page.apply(p));
            let (x0, x1) = (pts.iter().map(|p| p.0).fold(f32::MAX, f32::min), pts.iter().map(|p| p.0).fold(f32::MIN, f32::max));
            let (y0, y1) = (pts.iter().map(|p| p.1).fold(f32::MAX, f32::min), pts.iter().map(|p| p.1).fold(f32::MIN, f32::max));
            vec![x0 as f64, y0 as f64, x1 as f64, y1 as f64]
        }
        "length" | "point" | "fill" | "stroke" => {
            let contours = outline(&mut cx, subject, e, &st, 8.0).0;
            match what {
                "length" => vec![length(&contours) as f64],
                "point" => {
                    let (p, _) = point_at(&contours, a)?;
                    vec![p.0 as f64, p.1 as f64]
                }
                "fill" => {
                    let polys: Vec<Vec<Pt>> = contours.iter().map(|c| c.0.clone()).collect();
                    vec![inside(&polys, st.fill_evenodd, a, b) as u8 as f64]
                }
                _ => vec![inside(&stroke(&contours, &pen(&cx, &st), 8.0), false, a, b) as u8 as f64],
            }
        }
        _ if texty => {
            let laid = crate::svgtext::layout(&mut cx, subject, &st, copied, at.m.scale());
            // The characters of the part asked about.
            let mine: Vec<usize> = laid.runs.iter().filter(|r| dom.holds(node, Some(r.node))).flat_map(|r| r.range.0..r.range.1).collect();
            let sum = |of: &[usize]| of.iter().map(|&i| laid.chars[i].own as f64).sum::<f64>();
            match what {
                "text" => vec![sum(&mine)],
                "chars" => vec![mine.len() as f64],
                "sub" => {
                    let from = (a.max(0.0) as usize).min(mine.len());
                    let to = (from + b.max(0.0) as usize).min(mine.len());
                    vec![sum(&mine[from..to])]
                }
                "char" => {
                    let c = laid.chars[*mine.get(if a >= 0.0 { a as usize } else { usize::MAX })?];
                    let (sin, cos) = c.angle.sin_cos();
                    let put = |q: Pt| (c.at.0 + q.0 * cos - q.1 * sin, c.at.1 + q.0 * sin + q.1 * cos);
                    let end = put((c.own, 0.0));
                    let cell = [put((0.0, -c.up)), put((c.own, -c.up)), put((c.own, c.down)), put((0.0, c.down))];
                    let (x0, x1) = (cell.iter().map(|p| p.0).fold(f32::MAX, f32::min), cell.iter().map(|p| p.0).fold(f32::MIN, f32::max));
                    let (y0, y1) = (cell.iter().map(|p| p.1).fold(f32::MAX, f32::min), cell.iter().map(|p| p.1).fold(f32::MIN, f32::max));
                    [c.at.0, c.at.1, end.0, end.1, x0, y0, x1 - x0, y1 - y0, c.angle.to_degrees()].map(|v| v as f64).to_vec()
                }
                _ => {
                    let found = mine.iter().position(|&i| {
                        let c = &laid.chars[i];
                        let (sin, cos) = c.angle.sin_cos();
                        // The point in the character's own frame.
                        let (dx, dy) = (a - c.at.0, b - c.at.1);
                        let (x, y) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                        !c.hidden && x >= 0.0 && x < c.advance && y >= -c.up && y < c.down
                    });
                    vec![found.map_or(-1.0, |i| i as f64)]
                }
            }
        }
        _ => return None,
    })
}

/// Draw the content of a `<foreignObject>`: the page's own boxes, laid out in its rectangle.
pub(crate) fn foreign(cx: &mut Cx, node: NodeId, r: Rect, m: Mat, alpha: f32, st: &Rc<Style>) {
    let k = m.scale().clamp(0.05, 8.0);
    let (pw, ph) = ((r.2 * k).ceil() as usize, (r.3 * k).ceil() as usize);
    if pw == 0 || ph == 0 || pw * ph > 16_000_000 {
        return;
    }
    let none = HashMap::default();
    let no_pictures = HashMap::default();
    let fonts = std::cell::RefCell::new(&mut *cx.fonts);
    let builder = crate::layout::Builder { dom: cx.dom, styles: cx.styles, images: cx.pictures.unwrap_or(&none), pictures: &no_pictures, fonts, counters: Default::default() };
    let mut boxes = builder.build_inside(node, st);
    drop(builder);
    crate::layout::Lay::new(cx.fonts, r.2, r.3).layout_root(&mut boxes);
    let mut canvas = crate::paint::Canvas::transparent(pw, ph);
    canvas.scale = k;
    let frames = HashMap::default();
    let mut painter = crate::paint::Painter { canvas: &mut canvas, fonts: cx.fonts, images: &|_| None, is_body: &|_| false, frames: &frames, ox: 0.0, oy: 0.0, scroll: 0.0, now: 0.0, in_fixed: false, clipping: false, shadowed: None, canvas_from: None, fading: false, grouping: false, stencil: false, marks: &Default::default() };
    painter.paint(&boxes);
    // The canvas holds colours multiplied by their alpha; a picture holds them plain.
    let mut rgba = Vec::with_capacity(pw * ph * 4);
    for p in &canvas.px {
        let a = p >> 24;
        let ch = |v: u32| if a == 0 { 0 } else { ((v & 255) * 255 / a).min(255) as u8 };
        rgba.extend_from_slice(&[ch(p >> 16), ch(p >> 8), ch(*p), a as u8]);
    }
    let img = Rc::new(Image::new(pw as u32, ph as u32, rgba));
    let at = m.then(&Mat::shift(r.0, r.1)).then(&Mat::stretch(1.0 / k, 1.0 / k));
    if let Some(t) = Tile::new(img, at, (false, false), true) {
        let whole = [(0.0, 0.0), (pw as f32, 0.0), (pw as f32, ph as f32), (0.0, ph as f32)].map(|p| at.apply(p)).to_vec();
        cx.paint(&[whole], false, &Source::Tile(t), alpha);
    }
}

#[cfg(test)]
mod tests {
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;
    use crate::paint::shots::*;

    /// A page whose scripts may be asked things, and which can be looked at.
    struct Asked(Net, Fonts, Page);

    fn page(body: &str) -> Asked {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let url = url::Url::parse("https://site.example/dir/page.html").unwrap();
        let page = Page::build(&url, &format!("<!DOCTYPE html><title></title><body style='margin:0'>{body}<script></script>"), &mut net, &mut fonts, 400.0, 300.0, true);
        Asked(net, fonts, page)
    }

    impl Asked {
        /// What an expression comes to, as JSON.
        #[track_caller]
        fn ask(&mut self, expr: &str) -> String {
            let Asked(net, fonts, page) = self;
            page.evaluate(net, fonts, &format!("try {{ document.title = JSON.stringify({expr}) }} catch (e) {{ document.title = 'threw ' + e }}")).unwrap();
            let title = page.dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.tag == "title")).unwrap();
            page.dom.text_content(title)
        }

        fn shot(&mut self) -> Shot {
            let Asked(net, fonts, page) = self;
            page.layout(net, fonts, 400.0, 300.0);
            let mut c = crate::paint::Canvas::new(400, 300);
            page.paint(&mut c, fonts, 0.0, 0.0);
            Shot(c)
        }

        /// The id of what is under a point.
        fn under(&mut self, x: f32, y: f32) -> String {
            let page = &self.2;
            page.find(x, y).and_then(|(n, _)| page.dom.element(n)).and_then(|e| e.attr("id")).unwrap_or("").to_string()
        }
    }

    const DRAWING: &str = "<svg id=s width=200 height=100 viewBox='0 0 100 50' style='display:block'><g id=g transform='translate(10 5)'><rect id=r class=box x=5 y=5 width=20 height=10 stroke='#000' stroke-width=4 /><circle id=c cx=50 cy=20 r=10 /></g><path id=p d='M0,0 H30 V40' fill=none /><text id=t x=10 y=40 font-size=10>HHHH<tspan id=ts>HH</tspan></text></svg>";

    #[test]
    fn shapes_say_how_large_they_are_and_where() {
        let mut p = page(DRAWING);
        p.ask("(globalThis.$ = id => document.getElementById(id), globalThis.box = r => [r.x, r.y, r.width, r.height].map(Math.round), globalThis.six = m => [m.a, m.b, m.c, m.d, m.e, m.f], 0)");
        // SVG 2, 4.6.2: getBBox is the box of the shape in its own units, with no stroke; a group's holds its children.
        assert_eq!(p.ask("[box($('r').getBBox()), box($('c').getBBox()), box($('g').getBBox())]"), "[[5,5,20,10],[40,10,20,20],[5,5,55,25]]");
        // getCTM leads to the viewport and getScreenCTM to the window: here the view box doubles everything.
        assert_eq!(p.ask("[six($('r').getCTM()), six($('r').getScreenCTM()), six($('s').getScreenCTM())]"), "[[2,0,0,2,20,10],[2,0,0,2,20,10],[2,0,0,2,0,0]]");
        // CSSOM View, 7: the rectangle of a shape on the page is that of its fill, as in Chrome.
        assert_eq!(p.ask("[box($('r').getBoundingClientRect()), box($('s').getBoundingClientRect()), $('r').getClientRects().length]"), "[[30,20,40,20],[0,0,200,100],1]");
        // A point of the window, taken into the units of a shape, as pointer code does.
        assert_eq!(p.ask("(pt => (pt.x = 40, pt.y = 30, pt = pt.matrixTransform($('r').getScreenCTM().inverse()), [pt.x, pt.y]))($('s').createSVGPoint())"), "[10,10]");
        // What stands in defs is measured too, though it is not drawn.
        let mut p = page("<svg id=s width=100 height=100><defs><rect id=d x=1 y=2 width=30 height=40 /></defs></svg>");
        assert_eq!(p.ask("(r => [r.x, r.y, r.width, r.height])(document.getElementById('d').getBBox())"), "[1,2,30,40]");
    }

    #[test]
    fn paths_say_how_long_they_are() {
        // SVG 2, 4.6.6 (SVGGeometryElement): the length of a path, the point so far along it, and what is inside it.
        let mut p = page(DRAWING);
        p.ask("(globalThis.$ = id => document.getElementById(id), globalThis.at = (x, y) => new DOMPoint(x, y), 0)");
        assert_eq!(p.ask("[$('p').getTotalLength(), (q => [q.x, q.y])($('p').getPointAtLength(40)), Math.round($('c').getTotalLength()), $('r').getTotalLength()]"), "[70,[30,10],63,60]");
        assert_eq!(p.ask("[$('r').isPointInFill(at(10, 10)), $('r').isPointInFill(at(1, 1)), $('r').isPointInStroke(at(5, 10)), $('r').isPointInStroke(at(15, 10)), $('c').isPointInFill(at(42, 12))]"), "[true,false,true,false,false]");
    }

    #[test]
    fn text_says_how_long_it_is() {
        // SVG 2, 11.5.2 (SVGTextContentElement).
        let mut p = page(DRAWING);
        p.ask("(globalThis.$ = id => document.getElementById(id), globalThis.one = $('ts').getComputedTextLength() / 2, 0)");
        assert_eq!(p.ask("[one > 5 && one < 9, $('t').getNumberOfChars(), $('ts').getNumberOfChars(), Math.abs($('t').getComputedTextLength() - 6 * one) < .01, Math.abs($('t').getSubStringLength(1, 3) - 3 * one) < .01]"), "[true,6,2,true,true]");
        assert_eq!(p.ask("(a => [a.x, a.y])($('t').getStartPositionOfChar(0))"), "[10,40]");
        assert_eq!(p.ask("(e => [Math.abs(e.x - 10 - one) < .01, e.y < 34, e.y + e.height > 40, Math.abs(e.width - one) < .01])($('t').getExtentOfChar(1))"), "[true,true,true,true]");
        assert_eq!(p.ask("[$('t').getCharNumAtPosition(new DOMPoint(10 + one * 2.5, 36)), $('t').getCharNumAtPosition(new DOMPoint(0, 0))]"), "[2,-1]");
        // Its box is that of its letters' cells.
        assert_eq!(p.ask("(b => [b.x, Math.abs(b.width - 6 * one) < .01, b.height > 10 && b.height < 16, b.y < 34])($('t').getBBox())"), "[10,true,true,true]");
    }

    #[test]
    fn the_parts_of_a_drawing_are_objects_of_their_kinds() {
        let mut p = page(DRAWING);
        p.ask("(globalThis.$ = id => document.getElementById(id), 0)");
        // SVG 2, 4.5 and 4.6: lengths and other values that may be animated have a base value.
        assert_eq!(p.ask("[$('s').viewBox.baseVal.width, $('r').x.baseVal.value, $('r').width.baseVal.valueAsString, $('r').className.baseVal, $('r').ownerSVGElement.id, $('r').viewportElement.id, $('s').ownerSVGElement]"), r#"[100,5,"20","box","s","s",null]"#);
        assert_eq!(p.ask("[$('r') instanceof SVGRectElement, $('r') instanceof SVGGeometryElement, $('r') instanceof SVGElement, $('g') instanceof SVGGElement, $('s') instanceof SVGSVGElement, $('ts').constructor.name, $('r') instanceof HTMLElement]"), r#"[true,true,true,true,true,"SVGTSpanElement",false]"#);
        // 8.5: the list of transforms.
        assert_eq!(p.ask("(l => [l.numberOfItems, l.getItem(0).type, l.getItem(0).matrix.e, l.consolidate().matrix.f])($('g').transform.baseVal)"), "[1,2,10,5]");
        assert_eq!(p.ask("($('g').transform.baseVal.getItem(0).setTranslate(20, 0), [$('g').getAttribute('transform'), $('r').getCTM().e])"), r#"["translate(20 0)",40]"#);
        assert_eq!(p.ask("(t => (t.setRotate(90, 0, 0), $('g').transform.baseVal.appendItem(t), [$('g').transform.baseVal.length, $('g').getAttribute('transform')]))($('s').createSVGTransform())"), r#"[2,"translate(20 0) rotate(90 0 0)"]"#);
        // DOM, 4.5: elements made in the SVG namespace keep the case of their names and attributes.
        assert_eq!(p.ask("(e => (e.setAttribute('gradientUnits', 'userSpaceOnUse'), e.setAttributeNS(null, 'x1', '10'), [e.tagName, e.localName, e.namespaceURI, e.getAttribute('gradientUnits'), e.hasAttribute('gradientunits'), e instanceof SVGLinearGradientElement, e.x1.baseVal.value]))(document.createElementNS('http://www.w3.org/2000/svg', 'linearGradient'))"), r#"["linearGradient","linearGradient","http://www.w3.org/2000/svg","userSpaceOnUse",false,true,10]"#);
        // CSSOM, 6.6: the style of a shape, as computed and as set.
        assert_eq!(p.ask("(c => [c.strokeWidth, c.fill, c.stroke, c.strokeLinecap, c.fillOpacity, c.getPropertyValue('stroke-dasharray')])(getComputedStyle($('r')))"), r#"["4px","rgb(0, 0, 0)","rgb(0, 0, 0)","butt","1","none"]"#);
        assert_eq!(p.ask("($('r').style.fill = 'red', $('r').style.strokeDasharray = '4 2', $('r').classList.add('more'), $('r').dataset.k = 'v', [getComputedStyle($('r')).fill, getComputedStyle($('r')).strokeDasharray, $('r').getAttribute('class'), $('r').getAttribute('data-k')])"), r#"["rgb(255, 0, 0)","4px, 2px","box more","v"]"#);
    }

    #[test]
    fn values_of_attributes_are_objects() {
        // The answers are Chrome's.
        let mut p = page("<svg id=s width=200 height=100 viewBox='0 0 100 50'><defs><linearGradient id=lg gradientTransform='rotate(45)'><stop id=stp offset='.5' /></linearGradient><marker id=m /><mask id=mk /><clipPath id=cp /><filter id=f><feGaussianBlur id=gb stdDeviation='2 3' in=SourceGraphic /></filter></defs><polygon id=pg points='0,0 10,0 10,10' /><polyline id=pl points='1 2 3 4' /><line id=l x1=1 y1=2 x2='50%' y2=9 /><text id=t x='10 20 30' y=20 rotate='0 90' font-size=10>abcd</text><rect id=r width=20 height=10 /></svg>");
        p.ask("(globalThis.$ = id => document.getElementById(id), globalThis.q = (x, y) => { const p = $('s').createSVGPoint(); p.x = x; p.y = y; return p }, 0)");
        assert_eq!(p.ask("[$('pg').points.numberOfItems, $('pg').points[1].x, $('pg').points.getItem(2).y, $('pg').animatedPoints.length, Object.prototype.toString.call($('pg').points)]"), r#"[3,10,10,3,"[object SVGPointList]"]"#);
        // What is done to a list, and to something in it, is written into the attribute.
        assert_eq!(p.ask("(L => { const s = () => $('pl').getAttribute('points'), out = []; L.appendItem(q(7, 8)); out.push(s()); L.getItem(0).x = 99; out.push(s()); L.removeItem(0); out.push(s(), L.length); L.replaceItem(q(7, 0), 0); L.insertItemBefore(q(0, 0), 0); out.push(s()); L.clear(); out.push(s(), L.length); return out })($('pl').points)"), r#"["1 2 3 4 7 8","99 2 3 4 7 8","3 4 7 8",2,"0 0 7 0 7 8","",0]"#);
        assert_eq!(p.ask("$('pl').points.getItem(5)"), "threw IndexSizeError: IndexSizeError");
        // Percentages are of the viewport.
        assert_eq!(p.ask("(w => [w.value, w.unitType, w.valueAsString])($('l').x2.baseVal)"), r#"[50,2,"50%"]"#);
        assert_eq!(p.ask("(w => (w.valueAsString = '2cm', w.convertToSpecifiedUnits(5), w.newValueSpecifiedUnits(7, 10), [w.valueAsString, Math.round(w.value * 10)]))($('s').createSVGLength())"), r#"["10mm",378]"#);
        assert_eq!(p.ask("[$('t').x.baseVal.numberOfItems, $('t').x.baseVal[1].value, $('t').rotate.baseVal[1].value, ($('t').x.baseVal[1].value = 25, $('t').getAttribute('x'))]"), r#"[3,20,90,"10 25 30"]"#);
        assert_eq!(p.ask("[$('gb').stdDeviationX.baseVal, $('gb').stdDeviationY.baseVal, $('gb').in1.baseVal, $('lg').gradientUnits.baseVal, $('lg').gradientTransform.baseVal.length, $('lg').spreadMethod.baseVal, $('stp').offset.baseVal, $('lg').x2.baseVal.valueAsString]"), r#"[2,3,"SourceGraphic",2,1,1,0.5,"100%"]"#);
        assert_eq!(p.ask("[$('mk').maskUnits.baseVal, $('mk').maskContentUnits.baseVal, $('cp').clipPathUnits.baseVal, $('m').markerUnits.baseVal, $('m').orientType.baseVal, $('f').filterUnits.baseVal]"), "[2,1,1,2,2,2]");
        assert_eq!(p.ask("(a => [a.align, a.meetOrSlice, (a.align = SVGPreserveAspectRatio.SVG_PRESERVEASPECTRATIO_XMINYMAX, $('s').getAttribute('preserveAspectRatio'))])($('s').preserveAspectRatio.baseVal)"), r#"[6,1,"xMinYMax meet"]"#);
        assert_eq!(p.ask("($('s').viewBox.baseVal.width = 50, $('s').getAttribute('viewBox'))"), r#""0 0 50 50""#);
        assert_eq!(p.ask("[$('gb') instanceof SVGFEGaussianBlurElement, Object.getPrototypeOf(SVGLinearGradientElement).name, typeof $('r').focus, $('r').tabIndex, 'onclick' in $('r')]"), r#"[true,"SVGGradientElement","function",-1,true]"#);
    }

    #[test]
    fn parts_and_inner_drawings_say_where_they_are() {
        // The answers are Chrome's.
        let mut p = page("<svg id=s width=200 height=100 viewBox='0 0 100 50' style='display:block'><defs><clipPath id=cp><rect id=cr width=5 height=5 /></clipPath></defs><svg id=in x=10 y=10 width=50 height=20 viewBox='0 0 10 10'><rect id=ir width=10 height=10 /></svg><text id=t x=10 y=40 font-size=10>ab<tspan id=ts>cd</tspan></text><g id=g transform='translate(10 5) rotate(90)'></g></svg><div style='width:300px'><svg id=v viewBox='0 0 20 10' style='display:block'></svg></div>");
        p.ask("(globalThis.$ = id => document.getElementById(id), globalThis.six = m => [m.a, m.b, m.c, m.d, m.e, m.f].map(Math.round), globalThis.box = r => [r.x, r.y, r.width, r.height], 0)");
        assert_eq!(p.ask("[box($('in').getBBox()), six($('in').getCTM()), six($('ir').getCTM()), six($('ir').getScreenCTM()), six($('cr').getCTM())]"), "[[0,0,10,10],[4,0,0,4,50,20],[2,0,0,2,25,10],[4,0,0,4,50,20],[2,0,0,2,0,0]]");
        assert_eq!(p.ask("((a, b) => [Math.abs(a.x + a.width - b.x - b.width) < .01, b.x > a.x + 5, a.height === b.height, six($('ts').getCTM())])($('t').getBBox(), $('ts').getBBox())"), "[true,true,true,[2,0,0,2,0,0]]");
        assert_eq!(p.ask("getComputedStyle($('g')).transform"), r#""matrix(0, 1, -1, 0, 10, 5)""#);
        // With proportions but no size, it is as wide as there is room.
        assert_eq!(p.ask("(r => [r.width, r.height, $('v').width.baseVal.value])($('v').getBoundingClientRect())"), "[300,150,300]");
        let mut p = page("<style>div{width:300px}</style><div><svg viewBox='0 0 20 10'></svg></div><div><a><svg viewBox='0 0 20 10'></svg></a></div><div style='display:flex'><svg viewBox='0 0 20 10'></svg></div><div style='display:grid'><svg viewBox='0 0 20 10'></svg></div><div><svg style='padding:5px' viewBox='0 0 20 10'></svg></div><div><svg viewBox='0 0 20 10' width=40></svg></div>");
        assert_eq!(p.ask("[...document.querySelectorAll('svg')].map(e => e.getBoundingClientRect()).map(r => [r.width, r.height])"), "[[300,150],[300,150],[300,150],[300,150],[300,155],[40,20]]");
        assert_eq!(p.ask("['fill:red', 'cx:5px', 'paint-order:stroke', '(fill:red) and (r:1px)', 'fill:12px'].map(s => CSS.supports(s))"), "[true,true,true,true,false]");
    }

    #[test]
    fn animations_begin_when_told() {
        // SVG Animations 2, 2.8.1: on an event, or by a script.
        let mut p = page("<svg width=200 height=200 style='display:block'><rect id=r width=40 height=40 fill='#f00'><set attributeName=fill to='#0f0' begin=click /><set id=x attributeName=y to=100 begin=indefinite /></rect></svg>");
        let frame = |p: &mut Asked| {
            let Asked(net, fonts, page) = p;
            page.ahead += std::time::Duration::from_secs(1);
            page.animate(net, fonts);
            p.shot()
        };
        frame(&mut p).is(&[(20, 20, RED)]);
        let Asked(net, fonts, page) = &mut p;
        page.pointer_down(net, fonts, 20.0, 20.0, 1);
        page.pointer_up(net, fonts, 20.0, 20.0, 1);
        frame(&mut p).is(&[(20, 20, LIME)]);
        p.ask("(document.getElementById('x').beginElement(), 0)");
        frame(&mut p).is(&[(20, 20, WHITE), (20, 120, LIME)]);
        p.ask("(document.getElementById('x').endElement(), 0)");
        frame(&mut p).is(&[(20, 20, LIME), (20, 120, WHITE)]);
    }

    #[test]
    fn what_scripts_make_and_change_is_drawn() {
        let mut p = page("<style>.blue { fill: #00f }</style><svg id=s width=200 height=200 style='display:block'></svg>");
        p.ask("(globalThis.r = document.createElementNS('http://www.w3.org/2000/svg', 'rect'), r.setAttribute('width', 50), r.setAttribute('height', 50), r.setAttribute('fill', '#f00'), document.getElementById('s').appendChild(r), 0)");
        p.shot().is(&[(25, 25, RED), (75, 25, WHITE)]);
        p.ask("(r.setAttribute('x', 100), 0)");
        p.shot().is(&[(125, 25, RED), (25, 25, WHITE)]);
        p.ask("(r.style.fill = '#0f0', 0)");
        p.shot().is(&[(125, 25, LIME)]);
        p.ask("(r.style.fill = '', r.setAttribute('class', 'blue'), 0)");
        p.shot().is(&[(125, 25, BLUE)]);
        p.ask("(r.remove(), document.getElementById('s').innerHTML = '<circle cx=50 cy=50 r=40 fill=\"#f00\"/>', 0)");
        p.shot().is(&[(50, 50, RED), (125, 25, WHITE), (12, 12, WHITE)]);
    }

    #[test]
    fn the_pointer_touches_shapes_not_their_boxes() {
        // SVG 2, 15.6 and 16.4: what the pointer is on is the shape painted there, and pointer-events may say otherwise.
        let mut p = page("<style>circle:hover { fill: #00f }</style><svg id=s width=200 height=200 style='display:block'><circle id=c cx=100 cy=100 r=50 fill='#f00'/><rect id=n width=40 height=40 pointer-events=none /><rect id=e x=0 y=150 width=40 height=40 fill=none /><rect id=all x=50 y=150 width=40 height=40 fill=none pointer-events=all /><a id=a href='/there'><rect id=in x=150 y=0 width=50 height=50 fill='#0f0'/></a><a id=old xlink:href='/old'><text id=word x=150 y=190 font-size=20>HH</text></a></svg>");
        p.shot();
        assert_eq!([p.under(100.0, 100.0), p.under(56.0, 56.0), p.under(20.0, 20.0), p.under(20.0, 170.0), p.under(70.0, 170.0), p.under(175.0, 25.0), p.under(300.0, 100.0)], ["c", "s", "s", "s", "all", "in", ""].map(String::from));
        // A link in the drawing is a link.
        let Asked(net, fonts, page) = &mut p;
        assert_eq!(page.link_at(175.0, 25.0).map(|u| u.path().to_string()).as_deref(), Some("/there"));
        assert_eq!(page.link_at(160.0, 185.0).map(|u| u.path().to_string()).as_deref(), Some("/old"));
        assert_eq!(page.link_at(100.0, 100.0), None);
        // Hovering and clicking land on the shape.
        page.pointer_move(net, fonts, 56.0, 56.0);
        p.shot().is(&[(100, 100, RED)]);
        let Asked(net, fonts, page) = &mut p;
        page.pointer_move(net, fonts, 100.0, 100.0);
        p.shot().is(&[(100, 100, BLUE)]);
        p.ask("(globalThis.hits = [], document.getElementById('s').addEventListener('click', e => hits.push(e.target.id)), 0)");
        let Asked(net, fonts, page) = &mut p;
        for at in [(100.0, 100.0), (56.0, 56.0)] {
            page.pointer_down(net, fonts, at.0, at.1, 1);
            page.pointer_up(net, fonts, at.0, at.1, 1);
        }
        assert_eq!(p.ask("hits"), r#"["c","s"]"#);
        // CSSOM View, 5: scripts asking what is at a point are told the same.
        assert_eq!(p.ask("[[100, 100], [56, 56], [20, 20], [70, 170], [175, 25], [300, 100]].map(([x, y]) => document.elementFromPoint(x, y).id || document.elementFromPoint(x, y).localName)"), r#"["c","s","s","all","in","body"]"#);
        assert_eq!(p.ask("document.elementsFromPoint(175, 25).map(e => e.id || e.localName)"), r#"["in","a","s","body","html"]"#);
    }

    #[test]
    fn style_animations_move_shapes() {
        // CSS Animations 1 and CSS Transitions 1 hold for the properties of shapes as for any others.
        let mut p = page("<style>@keyframes go { from { fill: #f00; transform: translate(0px, 0px) } to { fill: #00f; transform: translate(100px, 0px) } } @keyframes dash { to { stroke-dashoffset: 30px } } #r { animation: go 10s linear forwards } #l { animation: dash 10s linear forwards } #t { fill: #f00; r: 20px; transition: fill 10s linear, r 10s linear } #t:hover { fill: #00f; r: 40px }</style><svg width=200 height=200 style='display:block'><rect id=r width=40 height=40 /><line id=l x1=0 y1=100 x2=200 y2=100 stroke='#0f0' stroke-width=10 stroke-dasharray='30 30' /><circle id=t cx=100 cy=160 /></svg>");
        let after = |p: &mut Asked, secs: u64| {
            let Asked(net, fonts, page) = p;
            page.ahead += std::time::Duration::from_secs(secs);
            page.animate(net, fonts);
            p.shot()
        };
        let s = after(&mut p, 0);
        // The clock also runs by itself, so a slow machine is a little further on.
        s.near(8, &[(20, 20, RED), (120, 20, WHITE), (15, 100, LIME), (45, 100, WHITE)]);
        let s = after(&mut p, 5);
        s.near(8, &[(70, 20, (128, 0, 128)), (20, 20, WHITE), (7, 100, LIME), (22, 100, WHITE), (52, 100, LIME)]);
        let s = after(&mut p, 20);
        s.is(&[(120, 20, BLUE), (70, 20, WHITE), (15, 100, WHITE), (45, 100, LIME)]);
        // A transition begun by the pointer coming onto the shape.
        s.is(&[(100, 160, RED), (100, 130, WHITE)]);
        let Asked(net, fonts, page) = &mut p;
        page.pointer_move(net, fonts, 100.0, 160.0);
        after(&mut p, 0);
        let s = after(&mut p, 5);
        s.near(8, &[(100, 160, (128, 0, 128)), (100, 133, (128, 0, 128)), (100, 125, WHITE)]);
        let s = after(&mut p, 20);
        s.is(&[(100, 160, BLUE), (100, 123, BLUE)]);
    }

    #[test]
    fn a_foreign_object_holds_a_piece_of_the_page() {
        // SVG 2, 12.4: the content of a foreignObject is laid out by CSS in its rectangle, and goes where the drawing puts it.
        let mut p = page("<svg width=200 height=200 style='display:block'><g transform='translate(20 10)'><foreignObject x=10 y=10 width=100 height=60><div xmlns='http://www.w3.org/1999/xhtml' style='background:#f00;height:30px;margin:0'></div><div style='background:#00f;width:50%;height:60px'></div></foreignObject></g></svg>");
        let s = p.shot();
        s.is(&[(32, 22, RED), (128, 48, RED), (32, 52, BLUE), (78, 78, BLUE), (82, 52, WHITE), (60, 84, WHITE), (25, 30, WHITE)]);
    }
}
