//! Whole documents, drawn and read: a small file made by hand for each thing a page can do,
//! and files that are damaged or mean harm.

use super::doc::tests::{build, build_with, stream};
use super::doc::{Doc, Problem, Target};
use super::render;
use super::view;
use crate::font::Fonts;
use crate::layout::Image;

#[path = "formtests.rs"]
mod forms;

thread_local! {
    static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::new());
}

/// The objects of a document of one page, 100 points each way, with this content and these
/// resources; `more` are objects 5 and up.
fn objects(content: &str, resources: &str, more: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
        stream("", content.as_bytes()),
    ];
    all.extend(more.iter().cloned());
    all
}

fn o(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

/// A page as it is drawn, a pixel to a point.
struct Drawn(Image);

impl Drawn {
    /// The colour at a place given as the PDF gives it: from the left and from the bottom.
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (((self.0.h - 1 - y) * self.0.w + x) * 4) as usize;
        [self.0.rgba[i], self.0.rgba[i + 1], self.0.rgba[i + 2]]
    }
    #[track_caller]
    fn near(&self, slack: u8, want: &[(u32, u32, [u8; 3])]) {
        for (x, y, c) in want {
            let got = self.at(*x, *y);
            assert!((0..3).all(|i| got[i].abs_diff(c[i]) <= slack), "at ({x}, {y}): {got:?}, not {c:?}");
        }
    }
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

fn draw_file(file: Vec<u8>) -> Drawn {
    let doc = Doc::open(file).ok().expect("a document that opens");
    let (w, h) = doc.pages[0].size();
    FONTS.with(|f| Drawn(render::draw(&doc, 0, w as usize, h as usize, &mut f.borrow_mut()).expect("a page that draws")))
}

fn draw(content: &str, resources: &str, more: &[Vec<u8>]) -> Drawn {
    draw_file(build(&objects(content, resources, more)))
}

fn lines(content: &str, resources: &str, more: &[Vec<u8>]) -> Vec<String> {
    let doc = Doc::open(build(&objects(content, resources, more))).ok().unwrap();
    view::lines(&render::text(&doc, 0)).into_iter().map(|l| l.text).collect()
}

#[test]
fn paths_are_filled_and_stroked() {
    // 8.5.3: fill by either rule, stroke, and paths closed by their painting.
    let d = draw("1 0 0 rg 10 10 30 30 re f  0 0 1 RG 4 w 60 10 m 60 90 l S  0 1 0 rg 20 60 m 40 60 l 40 80 l 20 80 l h 25 65 m 35 65 l 35 75 l 25 75 l h f*  0 g 70 20 m 90 20 l 90 40 l f", "", &[]);
    d.near(0, &[(25, 25, RED), (60, 50, BLUE), (22, 62, GREEN), (30, 70, WHITE), (80, 80, WHITE), (88, 25, BLACK), (72, 35, WHITE)]);
    // The same square filled by the other rule has no hole when both contours wind the same way.
    let d = draw("0 1 0 rg 20 60 m 40 60 l 40 80 l 20 80 l h 25 65 m 35 65 l 35 75 l 25 75 l h f", "", &[]);
    d.near(0, &[(30, 70, GREEN)]);
    // Curves (8.5.2.2): a quarter of a disc drawn with `c`, and the same with `v` and `y`.
    let d = draw("0 g 0 0 m 50 0 l 50 27.6 27.6 50 0 50 c f  1 0 0 rg 100 100 m 50 100 l 72.4 50 100 50 v f", "", &[]);
    d.near(0, &[(30, 30, BLACK), (45, 45, WHITE), (95, 95, RED), (60, 60, WHITE)]);
    // 8.4.3.6: dashes.
    let d = draw("10 w [10 10] 0 d 0 50 m 100 50 l S", "", &[]);
    d.near(0, &[(5, 50, BLACK), (15, 50, WHITE), (25, 50, BLACK), (35, 50, WHITE)]);
}

#[test]
fn the_state_is_saved_restored_and_transformed() {
    // 8.4.2 and 8.3.4.
    let d = draw("q 2 0 0 2 10 10 cm 1 0 0 rg 0 0 10 10 re f Q 0 0 1 rg 0 0 5 5 re f", "", &[]);
    d.near(0, &[(20, 20, RED), (2, 2, BLUE), (8, 8, WHITE), (35, 35, WHITE)]);
    // 8.5.4: clipping to a rectangle, and to a shape that is none.
    let d = draw("q 50 50 20 20 re W n 0 g 0 0 100 100 re f Q  q 0 60 m 40 60 l 0 100 l h W n 0 1 0 rg 0 0 100 100 re f Q  0 0 1 rg 90 0 10 10 re f", "", &[]);
    d.near(0, &[(60, 60, BLACK), (40, 40, WHITE), (5, 70, GREEN), (35, 90, WHITE), (95, 5, BLUE)]);
    // More restores than saves, and a matrix that flattens everything, do no harm.
    let d = draw("Q Q Q 0 0 0 0 0 0 cm 1 0 0 rg 0 0 100 100 re f Q q 1 0 0 1 0 0 cm 0 1 0 rg 0 0 10 10 re B", "", &[]);
    d.near(0, &[(50, 50, WHITE)]);
}

#[test]
fn colours_are_told_in_every_kind_of_space() {
    // 8.6.4 device spaces, 8.6.6.4 Separation through a function, 8.6.6.3 Indexed, 8.6.5.5 ICCBased by its count.
    let spaces = "/ColorSpace << /Sep [/Separation /Spot /DeviceRGB << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [0 0 1] /N 1 >>] /Pal [/Indexed /DeviceRGB 1 <FF0000 00FF00>] /Icc [/ICCBased 5 0 R] >>";
    let d = draw("0.5 g 0 0 10 10 re f  0 1 1 0 k 10 0 10 10 re f  /Sep cs 1 scn 20 0 10 10 re f  /Pal cs 1 sc 30 0 10 10 re f  /Icc cs 0 0 1 sc 40 0 10 10 re f  /Sep cs 50 0 10 10 re f", spaces, &[stream("/N 3", b"no profile is read")]);
    d.near(1, &[(5, 5, [128, 128, 128]), (25, 5, BLUE), (35, 5, GREEN), (45, 5, BLUE)]);
    let red = d.at(15, 5);
    assert!(red[0] > 200 && red[1] < 70 && red[2] < 70, "magenta and yellow make red: {red:?}");
    // A space starts with all of its ink.
    d.near(1, &[(55, 5, BLUE)]);
}

#[test]
fn what_is_see_through_lets_what_is_under_it_show() {
    // 11.3.5 blend modes and 11.6.4.4 constant alpha, from an ExtGState (8.4.5).
    let states = "/ExtGState << /Half << /ca 0.5 /CA 0.5 >> /Mul << /BM /Multiply /ca 1 >> >>";
    let d = draw("1 0 0 rg 0 0 50 50 re f /Half gs 0 0 1 rg 0 0 20 20 re f 0 0 1 RG 10 w 0 40 m 50 40 l S  /Mul gs 1 1 0 rg 50 50 50 50 re f 0 1 1 rg 60 60 20 20 re f", states, &[]);
    d.near(2, &[(10, 10, [128, 0, 128]), (30, 30, RED), (25, 40, [128, 0, 128]), (70, 70, GREEN), (55, 55, [255, 255, 0])]);
}

#[test]
fn forms_are_drawn_in_their_own_space_and_box() {
    // 8.10: the matrix, the box that clips, resources of its own.
    let form = stream("/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Matrix [2 0 0 2 40 40] /Resources << >>", b"1 0 0 rg 0 0 50 50 re f");
    // A form that draws itself is followed only so deep.
    let again = stream("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /Loop 6 0 R >> >>", b"0 0 1 rg 0 0 5 5 re f /Loop Do");
    let d = draw("/Fm Do /Loop Do 0 1 0 rg 90 90 10 10 re f", "/XObject << /Fm 5 0 R /Loop 6 0 R >>", &[form, again]);
    d.near(0, &[(50, 50, RED), (70, 70, WHITE), (30, 30, WHITE), (2, 2, BLUE), (95, 95, GREEN)]);
}

#[test]
fn pictures_are_put_on_the_unit_square() {
    // 8.9.5: a picture of two pixels, the first on the left; rows from the top.
    let two = stream("/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8", &[255, 0, 0, 0, 0, 255]);
    // 8.9.7: pictures in the content itself, with short names; 8.9.6.2: a stencil takes the colour of the moment.
    let content = "q 40 0 0 20 10 10 cm /Im Do Q \
        q 20 0 0 20 60 60 cm BI /W 2 /H 2 /CS /G /BPC 8 /F /AHx ID 00FFFF00> EI Q \
        0 0 1 rg q 10 0 0 10 80 80 cm BI /W 2 /H 1 /IM true /F /AHx ID 40> EI Q \
        0 1 0 rg 0 90 10 10 re f";
    let d = draw(content, "/XObject << /Im 5 0 R >>", &[two]);
    d.near(0, &[(20, 20, RED), (40, 20, BLUE), (5, 20, WHITE), (65, 75, BLACK), (75, 75, WHITE), (65, 65, WHITE), (75, 65, BLACK), (82, 85, BLUE), (88, 85, WHITE), (5, 95, GREEN)]);
    // A stencil lets a shading through as well.
    let ramp = "/Pattern << /Q << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >>";
    let d = draw("/Pattern cs /Q scn q 100 0 0 100 0 0 cm BI /W 1 /H 2 /IM true /F /AHx ID 0080> EI Q", ramp, &[]);
    d.near(8, &[(1, 75, RED), (98, 75, BLUE), (50, 25, WHITE)]);
    // A picture that cannot be read leaves a grey box where it would be, and the page goes on.
    let bad = stream("/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /JPXDecode", b"not a picture");
    let d = draw("q 40 0 0 40 10 10 cm /Im Do Q 0 1 0 rg 60 60 10 10 re f", "/XObject << /Im 5 0 R >>", &[bad]);
    d.near(0, &[(20, 30, [226, 226, 226]), (65, 65, GREEN)]);
}

#[test]
fn shadings_and_patterns_fill_shapes() {
    // 8.7.4.5.3: along a line.
    let ramp = "/ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>";
    let d = draw("q 0 50 100 50 re W n /Sh sh Q", &format!("/Shading << /Sh << {ramp} >> >>"), &[]);
    d.near(8, &[(1, 75, RED), (98, 75, BLUE), (50, 75, [128, 0, 128]), (50, 25, WHITE)]);
    // 8.7.4.5.4: between circles; without `Extend`, nothing beyond them.
    let disc = "/ShadingType 3 /ColorSpace /DeviceGray /Coords [50 50 0 50 50 40] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
    let d = draw("0 0 1 rg 0 0 100 100 re f /Sh sh", &format!("/Shading << /Sh << {disc} >> >>"), &[]);
    d.near(8, &[(50, 50, BLACK), (70, 50, [128, 128, 128]), (50, 88, [242, 242, 242]), (5, 5, BLUE)]);
    // 8.7.3: a pattern of cells, each with a green quarter; and a shading as a pattern (8.7.3.4... 8.7.4.3).
    let cell = stream("/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << >>", b"0 1 0 rg 0 0 5 5 re f");
    let resources = format!("/Pattern << /P 5 0 R /Q << /PatternType 2 /Shading << {ramp} >> >> >>");
    let d = draw("/Pattern cs /P scn 0 0 100 40 re f /Q scn 0 60 100 40 re f", &resources, &[cell.clone()]);
    d.near(8, &[(2, 2, GREEN), (7, 2, WHITE), (2, 7, WHITE), (12, 12, GREEN), (93, 33, GREEN), (50, 50, WHITE), (1, 80, RED), (98, 80, BLUE)]);
    // An uncoloured pattern (8.7.3.3) takes the colour it is used with; one that fills with itself ends.
    let stencil = stream("/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << >>", b"0 0 5 5 re f");
    let own = stream("/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << /Pattern << /R 6 0 R >> >>", b"/Pattern cs /R scn 0 0 10 10 re f");
    let d = draw("/Under cs 0 0 1 /S scn 0 0 100 40 re f /Pattern cs /R scn 0 60 100 40 re f", "/ColorSpace << /Under [/Pattern /DeviceRGB] >> /Pattern << /S 5 0 R /R 6 0 R >>", &[stencil, own]);
    d.near(0, &[(2, 2, BLUE), (7, 7, WHITE)]);
}

#[test]
fn meshes_of_triangles_and_patches_are_shaded() {
    // Coordinates of 0 to 255 in a byte each, colours in three bytes, flags in one.
    let mesh = |kind: u8, more: &str, data: &[u8]| {
        let sh = stream(&format!("/ShadingType {kind} /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 {more}"), data);
        draw("/Sh sh", "/Shading << /Sh 5 0 R >>", &[sh])
    };
    const PLAIN: &str = "/BitsPerFlag 8 /Decode [0 255 0 255 0 1 0 1 0 1]";
    // 8.7.4.5.5: a triangle, and one that goes on from two of its corners.
    let d = mesh(4, PLAIN, &[0, 0, 0, 255, 0, 0, 0, 100, 0, 0, 255, 0, 0, 0, 100, 0, 0, 255, 1, 100, 100, 0, 255, 0]);
    d.near(12, &[(1, 1, RED), (97, 1, GREEN), (1, 97, BLUE), (97, 97, GREEN), (50, 50, [0, 128, 128]), (25, 25, [128, 64, 64])]);
    // 8.7.4.5.6: rows of corners, here with a number to each that a function makes a colour of.
    let d = mesh(5, "/VerticesPerRow 2 /Decode [0 255 0 255 0 1] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [1 0 0] /N 1 >>", &[0, 0, 0, 50, 0, 0, 0, 50, 255, 50, 50, 255]);
    d.near(8, &[(25, 1, WHITE), (25, 48, RED), (25, 25, [255, 128, 128]), (75, 25, WHITE)]);
    // 8.7.4.5.7: a square patch, and one on its right hand side that takes over an edge.
    let square = [0u8, 0, 0, 0, 20, 0, 40, 0, 60, 20, 60, 40, 60, 60, 60, 60, 40, 60, 20, 60, 0, 40, 0, 20, 0, 255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255];
    let on = [2u8, 70, 0, 80, 0, 90, 0, 90, 20, 90, 40, 90, 60, 80, 60, 70, 60, 0, 255, 0, 0, 255, 0];
    let d = mesh(6, PLAIN, &[&square[..], &on].concat());
    d.near(16, &[(2, 5, RED), (2, 55, RED), (57, 30, BLUE), (30, 30, [128, 0, 128]), (89, 30, GREEN), (95, 30, WHITE), (30, 70, WHITE)]);
    // 8.7.4.5.8: with the four points inside written out.
    let inside = [&square[..25], &[20, 20, 20, 40, 40, 40, 40, 20], &square[25..]].concat();
    mesh(7, PLAIN, &inside).near(16, &[(2, 5, RED), (57, 30, BLUE), (30, 30, [128, 0, 128])]);
    // Cut short, there is as much of it as there is.
    mesh(7, PLAIN, &inside[..20]).near(0, &[(30, 30, WHITE)]);
}

#[test]
fn soft_masks_let_part_of_what_is_drawn_through() {
    // 11.6.5.2: the lightness of a group decides how much shows.
    let group = stream("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Group << /S /Transparency /CS /DeviceGray >>", b"1 g 0 0 50 100 re f 0.5 g 50 0 25 100 re f");
    let d = draw("/M gs 1 0 0 rg 0 0 100 100 re f /None gs 0 0 1 rg 0 0 100 10 re f", "/ExtGState << /M << /SMask << /Type /Mask /S /Luminosity /G 5 0 R >> >> /None << /SMask /None >> >>", &[group]);
    d.near(2, &[(25, 50, RED), (60, 50, [255, 127, 127]), (90, 50, WHITE), (90, 5, BLUE)]);
}

#[test]
fn groups_are_isolated_or_not_and_knock_out_or_not() {
    // 11.4.5 and 11.4.6. Every number here is what MuPDF makes of it, and PDFium too where the group does not
    // knock out (it takes no notice of `K`). A yellow lower half; a group of two that overlap in the middle.
    const STATES: &str = "/ExtGState << /H << /ca 0.5 /CA 0.5 >> /M << /BM /Multiply >> /MH << /BM /Multiply /ca 0.5 >> >>";
    const OVER: &str = "/H gs 1 0 0 rg 10 10 50 80 re f 0 0 1 rg 40 20 50 60 re f";
    const MIXED: &str = "1 0 0 rg 10 10 50 80 re f /MH gs 0 1 1 rg 40 20 50 60 re f";
    let form = |group: &str, content: &str| stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] {group} /Resources << {STATES} /XObject << /B 6 0 R >> >>"), content.as_bytes());
    let all = |before: &str, more: &[Vec<u8>], want: [u32; 6]| {
        let d = draw(&format!("1 1 0 rg 0 0 100 50 re f {before} /A Do"), &format!("{STATES} /XObject << /A 5 0 R >>"), more);
        let at = [(20, 30), (50, 30), (75, 30), (20, 70), (50, 70), (75, 70)];
        d.near(3, &std::array::from_fn::<_, 6, _>(|i| (at[i].0, at[i].1, [(want[i] >> 16) as u8, (want[i] >> 8) as u8, want[i] as u8])));
    };
    for (isolated, knockout, before, content, want) in [
        (false, false, "", MIXED, [0xff0000, 0x810000, 0x81ff00, 0xff0000, 0x810000, 0x81ffff]),
        (false, false, "/H gs", MIXED, [0xff8000, 0xc08000, 0xc0ff00, 0xff8080, 0xc08080, 0xc0ffff]),
        (true, false, "", MIXED, [0xff0000, 0x810000, 0x81ff7e, 0xff0000, 0x810000, 0x81ffff]),
        (true, false, "/H gs", MIXED, [0xff8100, 0xc08100, 0xc1ff3e, 0xff8181, 0xc08181, 0xc1ffff]),
        (false, true, "", OVER, [0xff8100, 0x81817e, 0x81817e, 0xff8181, 0x8181ff, 0x8181ff]),
        (false, true, "/H gs", OVER, [0xffc000, 0xc0c03f, 0xc0c03f, 0xffc0c0, 0xc0c0ff, 0xc0c0ff]),
        (false, true, "/M gs", OVER, [0xff8100, 0x818100, 0x818100, 0xff8181, 0x8181ff, 0x8181ff]),
        (false, true, "", MIXED, [0xff0000, 0x81ff00, 0x81ff00, 0xff0000, 0x81ffff, 0x81ffff]),
        (false, true, "/H gs", MIXED, [0xff8000, 0xc0ff00, 0xc0ff00, 0xff8080, 0xc0ffff, 0xc0ffff]),
        (true, true, "", MIXED, [0xff0000, 0x81ff7e, 0x81ff7e, 0xff0000, 0x81ffff, 0x81ffff]),
        (true, true, "/H gs", MIXED, [0xff8100, 0xc1ff3e, 0xc1ff3e, 0xff8181, 0xc1ffff, 0xc1ffff]),
    ] {
        all(before, &[form(&format!("/Group << /S /Transparency /I {isolated} /K {knockout} >>"), content)], want);
    }
    // Within a knockout group another group is one thing, and a form that is none is as many as it holds.
    const KNOCKS: &str = "/Group << /S /Transparency /K true >>";
    const BESIDE: &str = "0 1 0 rg 10 10 80 30 re f /B Do";
    all("", &[form(KNOCKS, BESIDE), form("/Group << /S /Transparency >>", OVER)], [0xff8100, 0x80427d, 0x81817e, 0xff8181, 0x7f41be, 0x8181ff]);
    all("", &[form(KNOCKS, BESIDE), form("/Group << /S /Transparency /I false >>", MIXED)], [0xff0000, 0x810000, 0x81ff00, 0xff0000, 0x810000, 0x81ffff]);
    all("", &[form(KNOCKS, BESIDE), form("", OVER)], [0xff8100, 0x81817e, 0x81817e, 0xff8181, 0x8181ff, 0x8181ff]);
    all("", &[form("/Group << /S /Transparency /I false >>", "0 1 0 rg 10 10 80 30 re f /M gs /B Do"), form(KNOCKS, OVER)], [0x008000, 0x008000, 0x008000, 0xff8181, 0x8181ff, 0x8181ff]);
    // 11.6.5.3: a picture that is half see-through takes the place of what was there; what it leaves out does not.
    let picture = stream("/Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB /SMask 7 0 R", &[0, 0, 255, 0, 255, 0]);
    let mask = stream("/Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray", &[128, 255]);
    all("", &[form(KNOCKS, "1 0 0 rg 10 10 80 80 re f q 60 0 0 60 20 20 cm /B Do Q"), picture, mask], [0x80807f, 0x00ff00, 0x00ff00, 0x8080ff, 0x00ff00, 0x00ff00]);
    // 11.7.4.4: a faint line round a shape does not show the shape under it.
    let d = draw("1 1 0 rg 0 0 100 50 re f /H gs 1 0 0 rg 0 0 1 RG 20 w 30 30 40 40 re B", STATES, &[]);
    d.near(3, &[(25, 30, [0x81, 0x81, 0x7e]), (35, 30, [0x81, 0x81, 0x7e]), (35, 70, [0x81, 0x81, 255]), (50, 55, [255, 0x81, 0x81])]);
}

#[test]
fn colours_follow_the_profile_of_the_file() {
    // 8.6.5.5, for what is filled and for pictures, which are of enough pixels here to have a table made.
    let profile = stream("/N 4 /Alternate /DeviceCMYK", include_bytes!("../../tests/pdf/cmyk.icc"));
    let picture = stream("/Type /XObject /Subtype /Image /Width 300 /Height 300 /BitsPerComponent 8 /ColorSpace [/ICCBased 5 0 R]", &[255, 0, 0, 0].repeat(300 * 300));
    let turned = stream("/Type /XObject /Subtype /Image /Width 300 /Height 300 /BitsPerComponent 8 /ColorSpace [/ICCBased 5 0 R] /Decode [1 0 1 0 1 0 1 0]", &[0, 255, 255, 255].repeat(300 * 300));
    let spaces = "/ColorSpace << /C [/ICCBased 5 0 R] >> /XObject << /P 6 0 R /Q 7 0 R >>";
    let content = "/C cs 1 0 0 0 sc 0 0 20 20 re f 0 0 0 1 sc 20 0 20 20 re f /C cs 40 0 20 20 re f q 20 0 0 20 0 50 cm /P Do Q q 20 0 0 20 50 50 cm /Q Do Q";
    let d = draw(content, spaces, &[profile, picture.clone(), turned.clone()]);
    d.near(2, &[(10, 10, [0, 186, 233]), (30, 10, [24, 24, 27]), (50, 10, WHITE), (10, 60, [0, 186, 233]), (60, 60, [0, 186, 233])]);
    // A profile that is broken, or is for something else: the space named as its stand-in, or the device's.
    for (dict, data) in [("/N 4 /Alternate /DeviceCMYK", &b"broken"[..]), ("/N 4", include_bytes!("../../tests/pdf/rgb.icc")), ("/N 4", include_bytes!("../../tests/pdf/cmyk.icc").split_at(500).0)] {
        let d = draw(content, spaces, &[stream(dict, data), picture.clone(), turned.clone()]);
        let plain = super::color::cmyk(1.0, 0.0, 0.0, 0.0).map(|v| (v * 255.0 + 0.5) as u8);
        d.near(1, &[(10, 10, plain), (10, 60, plain), (60, 60, plain)]);
    }
    // 8.6.5.2 to 8.6.5.4: spaces that say themselves what their colours are.
    let cal = "/ColorSpace << /Grey [/CalGray << /WhitePoint [0.9505 1 1.089] /Gamma 1 >>] /R [/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [1 1 1] /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] >>] /L [/Lab << /WhitePoint [0.9505 1 1.089] >>] /X [/CalRGB << >>] >>";
    let d = draw("/Grey cs 0.5 sc 0 0 20 20 re f /R cs 0.5 0 1 sc 20 0 20 20 re f /L cs 53.4 0 0 sc 40 0 20 20 re f /X cs 0.5 0 1 sc 60 0 20 20 re f", cal, &[]);
    d.near(3, &[(10, 10, [188, 188, 188]), (30, 10, [188, 0, 255]), (50, 10, [128, 128, 128]), (70, 10, [128, 0, 255])]);
}

/// A font of the kind named whose letter A is a box from (100, 0) to (600, 700) of a thousand.
fn boxed(kind: &str) -> (String, Vec<Vec<u8>>) {
    let font = |subtype: &str, file: &str| format!("<< /Type /Font /Subtype /{subtype} /BaseFont /Tiny /FirstChar 65 /LastChar 65 /Widths [700] /FontDescriptor << /Type /FontDescriptor /FontName /Tiny /Flags 32 /{file} 6 0 R >> >>");
    match kind {
        "type1" => {
            use super::type1::tests::{font as program, op};
            let a = [op(&[0, 700], &[13]), op(&[100, 0], &[21]), op(&[500], &[6]), op(&[700], &[7]), op(&[-500], &[6]), op(&[], &[9, 14])].concat();
            (font("Type1", "FontFile"), vec![stream("", &program(&[("A", a)], &[], false))])
        }
        "cff" => {
            use super::cff::tests::{font as program, op};
            let a = [op(&[100, 100, 0], &[21]), op(&[500], &[6]), op(&[700], &[7]), op(&[-500], &[6]), op(&[], &[14])].concat();
            (font("Type1", "FontFile3"), vec![stream("/Subtype /Type1C", &program(&[(34, a)], vec![11], &[]))])
        }
        _ => (font("TrueType", "FontFile2").replace("/FirstChar", "/Encoding /WinAnsiEncoding /FirstChar"), vec![stream("", &super::sfnt::tests::tiny())]),
    }
}

#[test]
fn fonts_brought_by_the_file_draw_their_own_outlines() {
    // 9.6.2 Type 1, 9.6.3 TrueType, and CFF (9.9, Table 126), each at 100 points from the corner.
    for kind in ["type1", "cff"] {
        let (font, file) = boxed(kind);
        let d = draw("BT /F 100 Tf (A) Tj ET", "/Font << /F 5 0 R >>", &[o(&font), file[0].clone()]);
        d.near(0, &[(30, 40, BLACK), (12, 2, BLACK), (58, 68, BLACK), (5, 40, WHITE), (65, 40, WHITE), (30, 75, WHITE)]);
        assert_eq!(lines("BT /F 100 Tf (AA) Tj ET", "/Font << /F 5 0 R >>", &[o(&font), file[0].clone()]), ["AA"], "{kind}");
    }
    // The TrueType one has a curved side, from (600, 0) round to (100, 700).
    let (font, file) = boxed("truetype");
    let d = draw("BT /F 100 Tf (A) Tj ET", "/Font << /F 5 0 R >>", &[o(&font), file[0].clone()]);
    d.near(0, &[(20, 10, BLACK), (30, 30, BLACK), (55, 60, WHITE), (5, 30, WHITE)]);
    // 9.3: the text state. Stretched to half, raised, spaced out, and written on a matrix.
    let d = draw("BT /F 100 Tf 50 Tz 10 Ts (A) Tj ET  BT /F 20 Tf 100 Tz 0 Ts 0 1 -1 0 90 10 Tm 10 Tc (AA) Tj ET", "/Font << /F 5 0 R >>", &[o(&font), file[0].clone()]);
    d.near(0, &[(10, 20, BLACK), (28, 15, BLACK), (40, 20, WHITE), (85, 15, BLACK), (85, 28, WHITE), (85, 39, BLACK)]);
}

#[test]
fn text_is_shown_in_every_mode() {
    let (font, file) = boxed("cff");
    let more = [o(&font), file[0].clone()];
    // 9.3.6: stroked only; not shown at all; a clip for what is drawn after.
    let d = draw("BT /F 100 Tf 1 Tr 0 0 1 RG 4 w (A) Tj ET", "/Font << /F 5 0 R >>", &more);
    d.near(0, &[(10, 30, BLUE), (60, 30, BLUE), (35, 30, WHITE)]);
    let d = draw("BT /F 100 Tf 3 Tr (A) Tj ET", "/Font << /F 5 0 R >>", &more);
    d.near(0, &[(30, 30, WHITE)]);
    assert_eq!(lines("BT /F 100 Tf 3 Tr (A) Tj ET", "/Font << /F 5 0 R >>", &more), ["A"], "text that is not shown is still text");
    let d = draw("BT /F 100 Tf 7 Tr (A) Tj ET 1 0 0 rg 0 0 100 100 re f", "/Font << /F 5 0 R >>", &more);
    d.near(0, &[(30, 30, RED), (80, 30, WHITE), (5, 30, WHITE)]);
}

#[test]
fn type_3_fonts_draw_their_glyphs_as_content() {
    // 9.6.5.
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /sq 6 0 R /me 8 0 R >> /Encoding << /Type /Encoding /Differences [65 /sq /me] >> /FirstChar 65 /LastChar 66 /Widths [1000 1000] /Resources << /Font << /T3 5 0 R >> >> /ToUnicode 7 0 R >>";
    let square = stream("", b"1000 0 0 0 1000 1000 d1 0 1 0 rg 0 0 1000 1000 re f");
    let map = stream("", b"1 beginbfchar <41> <0058> endbfchar");
    // A glyph that shows itself is followed only so deep.
    let itself = stream("", b"1000 0 d0 BT /T3 1000 Tf (B) Tj ET");
    let more = [o(font), square, map, itself];
    let d = draw("BT /T3 10 Tf 1 0 0 rg 20 50 Td (AAB) Tj ET", "/Font << /T3 5 0 R >>", &more);
    // The shape takes the colour of the text, whatever it says itself (`d1`).
    d.near(0, &[(25, 55, RED), (35, 55, RED), (45, 55, WHITE), (25, 65, WHITE)]);
    let doc = Doc::open(build(&objects("BT /T3 10 Tf 20 50 Td (AA) Tj ET", "/Font << /T3 5 0 R >>", &more))).ok().unwrap();
    let glyphs = render::text(&doc, 0);
    assert_eq!(glyphs.iter().map(|g| (&g.text[..], g.at, g.along, g.size)).collect::<Vec<_>>(), [("X", (20.0, 50.0), (10.0, 0.0), 10.0), ("X", (30.0, 50.0), (10.0, 0.0), 10.0)]);
}

#[test]
fn the_text_of_a_page_is_read_as_lines() {
    // 9.6.2.2: a standard font the file does not bring is placed by the widths known for it,
    // and its codes are characters by its encoding (9.10.2). Gaps between pieces are spaces.
    let fonts = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> /F2 << /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding << /Differences [1 /fi /Euro] >> >> >>";
    let content = "BT /F1 10 Tf 10 80 Td (Hello) Tj ( wor) Tj [(l) -50 (d)] TJ 0 -20 Td (one) Tj 30 0 Td (two) Tj 0 -20 TD (caf\\351) Tj T* /F2 10 Tf (\\001x \\002) Tj ET";
    assert_eq!(lines(content, fonts, &[]), ["Hello world", "one two", "café", "\u{FB01}x €"]);
    let doc = Doc::open(build(&objects(content, fonts, &[]))).ok().unwrap();
    let first = &view::lines(&render::text(&doc, 0))[0];
    // H e l l o, a space, w o r, l, half a unit back, d: by the widths of Helvetica.
    let wide = (722.0 + 556.0 + 222.0 + 222.0 + 556.0 + 278.0 + 722.0 + 556.0 + 333.0 + 222.0 + 50.0 + 556.0) / 100.0;
    assert!((first.long - wide).abs() < 0.01 && first.at == (10.0, 20.0) && first.size == 10.0, "{first:?}");
    // 9.10.3: a ToUnicode map says what the codes of a composite font are; they are two bytes each (9.7.5.2).
    let composite = "<< /Type /Font /Subtype /Type0 /BaseFont /Any /Encoding /Identity-H /ToUnicode 6 0 R /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Any /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 500 /W [3 [250] 4 5 800] >>] >>";
    let map = stream("", b"1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0001> <0002> <0048> endbfrange 2 beginbfchar <0003> <0020> <0004> <D83DDE00> endbfchar");
    let doc = Doc::open(build(&objects("BT /F 10 Tf 0 50 Td <00010002000300040005> Tj ET", "/Font << /F 5 0 R >>", &[o(composite), map]))).ok().unwrap();
    let glyphs = render::text(&doc, 0);
    assert_eq!(glyphs.iter().map(|g| (&g.text[..], g.at.0)).collect::<Vec<_>>(), [("H", 0.0), ("I", 5.0), (" ", 10.0), ("😀", 12.5)], "widths from DW and W; a code with no text is passed over");
    // A page with fonts that are missing altogether still gives no trouble.
    assert!(lines("BT /Nope 10 Tf (x) Tj ET (x) Tj", "", &[]).is_empty());
    draw(content, fonts, &[]);
}

#[test]
fn pages_are_turned_and_cropped() {
    // 7.7.3.3: Rotate turns the page clockwise; CropBox cuts it.
    let page = |more: &str| {
        build(&[
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] {more} /Contents 4 0 R >>").into_bytes(),
            stream("", b"1 0 0 rg 0 0 10 10 re f 0 0 1 rg 90 40 10 10 re f"),
        ])
    };
    let d = draw_file(page("/Rotate 90"));
    assert_eq!((d.0.w, d.0.h), (50, 100));
    // What was at the bottom left is at the top left; what was at the top right, at the bottom right.
    d.near(0, &[(5, 95, RED), (45, 5, BLUE), (45, 95, WHITE)]);
    let d = draw_file(page("/CropBox [50 20 100 50] /UserUnit 2"));
    assert_eq!((d.0.w, d.0.h), (100, 60));
    d.near(0, &[(90, 50, BLUE), (10, 10, WHITE)]);
}

#[test]
fn annotations_are_drawn_and_hidden_layers_are_not() {
    // 12.5.5: an annotation's appearance, fitted to its rectangle; 12.5.3: flags that hide it.
    let look = |colour: &str| stream("/Type /XObject /Subtype /Form /BBox [0 0 10 10]", format!("{colour} rg 0 0 10 10 re f").as_bytes());
    let file = build(&[
        o("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [8 0 R] /D << /OFF [8 0 R] >> >> >>"),
        o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        o("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Properties << /L 8 0 R >> >> /Annots [5 0 R 6 0 R] >>"),
        // 8.11.3.2: content of a layer that is switched off.
        stream("", b"/OC /L BDC 1 0 0 rg 0 0 50 50 re f /Span BMC 0 0 10 10 re f EMC EMC 0 1 0 rg 50 50 10 10 re f"),
        o("<< /Type /Annot /Subtype /Square /Rect [60 60 80 80] /AP << /N 7 0 R >> >>"),
        o("<< /Type /Annot /Subtype /Square /Rect [0 80 20 100] /F 2 /AP << /N 7 0 R >> >>"),
        look("0 0 1"),
        o("<< /Type /OCG /Name (Off) >>"),
    ]);
    let d = draw_file(file);
    d.near(0, &[(25, 25, WHITE), (5, 5, WHITE), (55, 55, GREEN), (70, 70, BLUE), (62, 78, BLUE), (10, 90, WHITE)]);
}

#[test]
fn locked_files_open_with_the_empty_password() {
    // 7.6: files locked by another program (PyMuPDF), with RC4 and AES keys of every length.
    let files: [(&str, &[u8]); 5] = [
        ("plain", include_bytes!("../../tests/pdf/plain.pdf")),
        ("rc4-40", include_bytes!("../../tests/pdf/locked-rc4-40.pdf")),
        ("rc4-128", include_bytes!("../../tests/pdf/locked-rc4-128.pdf")),
        ("aes-128", include_bytes!("../../tests/pdf/locked-aes-128.pdf")),
        ("aes-256", include_bytes!("../../tests/pdf/locked-aes-256.pdf")),
    ];
    for (name, bytes) in files {
        let doc = Doc::open(bytes.to_vec()).ok().unwrap_or_else(|| panic!("{name} does not open"));
        assert_eq!(doc.title.as_deref(), Some("A locked file"), "{name}: strings are deciphered");
        let text: Vec<String> = view::lines(&render::text(&doc, 0)).into_iter().map(|l| l.text).collect();
        assert_eq!(text, ["Locked text 123"], "{name}: streams are deciphered");
        let d = FONTS.with(|f| Drawn(render::draw(&doc, 0, 200, 100, &mut f.borrow_mut()).unwrap()));
        d.near(0, &[(30, 75, RED), (100, 75, WHITE)]);
    }
    // One that needs a real password says so, and is not taken for a broken file.
    assert!(matches!(Doc::open(include_bytes!("../../tests/pdf/locked-password.pdf").to_vec()), Err(Problem::Locked)));
}

#[test]
fn damaged_files_are_read_as_far_as_they_can_be() {
    let whole = build(&objects("1 0 0 rg 0 0 50 50 re f", "", &[]));
    // 7.5.4 and on: with the table of objects gone, or pointing nowhere, the objects are found by looking.
    let at = super::file::find(&whole, b"startxref").unwrap();
    for broken in [whole[..at].to_vec(), [&whole[..at], &b"startxref\n999999\n%%EOF"[..]].concat(), String::from_utf8_lossy(&whole).replace("0000000015 00000 n", "0000000003 00000 n").into_bytes()] {
        draw_file(broken).near(0, &[(25, 25, RED), (75, 75, WHITE)]);
    }
    // A length that is wrong (7.3.8.2): the stream ends where `endstream` says.
    for length in ["/Length 3", "/Length 99999999999", "/Length -5", "/Length 9 0 R"] {
        let mut all = objects("", "", &[]);
        all[3] = format!("<< {length} >>\nstream\n1 0 0 rg 0 0 50 50 re f\nendstream").into_bytes();
        draw_file(build(&all)).near(0, &[(25, 25, RED)]);
    }
    // Cut short anywhere, or with any byte spoiled, a file is shown or refused, and nothing else.
    for cut in (0..whole.len()).step_by(5) {
        if let Ok(doc) = Doc::open(whole[..cut].to_vec()) {
            FONTS.with(|f| render::draw(&doc, 0, 50, 50, &mut f.borrow_mut()));
        }
    }
    for i in (0..whole.len()).step_by(3) {
        let mut bad = whole.clone();
        bad[i] ^= 0xA5;
        if let Ok(doc) = Doc::open(bad) {
            FONTS.with(|f| render::draw(&doc, 0, 50, 50, &mut f.borrow_mut()));
            render::text(&doc, 0);
            doc.links(0);
            doc.outline();
        }
    }
}

#[test]
fn files_that_mean_harm_are_bounded() {
    let started = std::time::Instant::now();
    // A table of objects that names itself as the one before it (7.5.6).
    let plain = build(&objects("0 g 0 0 10 10 re f", "", &[]));
    let table = super::file::find(&plain, b"xref\n").unwrap();
    draw_file(build_with(&objects("0 g 0 0 10 10 re f", "", &[]), &format!("/Prev {table}"))).near(0, &[(5, 5, BLACK)]);
    // References that go round, where a number or a dictionary is wanted.
    let mut all = objects("0 g 0 0 10 10 re f", "/Font 5 0 R /XObject << /A 6 0 R >>", &[o("6 0 R"), o("5 0 R"), o("[7 0 R]")]);
    all[2] = o("<< /Type /Page /Parent 2 0 R /MediaBox 7 0 R /Rotate 5 0 R /Contents [4 0 R 5 0 R 7 0 R] /Resources << /XObject << /A 6 0 R >> >> >>");
    draw_file(build(&all));
    // Arrays within arrays without end, in the file and in the content; states saved without end.
    let deep = "[".repeat(100_000);
    let mut all = objects(&format!("{deep} 0 g 0 0 10 10 re f {} 1 0 0 rg 0 0 5 5 re f", "q ".repeat(200_000)), "", &[deep.clone().into_bytes()]);
    all[2] = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Annots {deep} >>").into_bytes();
    draw_file(build(&all));
    // A stream that unpacks to a great deal of nothing (7.4.4): 64 megabytes of spaces from a few thousand bytes.
    let bomb = super::filter::tests::zlib(&vec![b' '; 64 << 20]);
    assert!(bomb.len() < 200_000);
    let mut all = objects("", "", &[]);
    all[3] = stream("/Filter /FlateDecode", &bomb);
    draw_file(build(&all));
    // A picture that says it is enormous, with nothing in it.
    let vast = stream("/Type /XObject /Subtype /Image /Width 65535 /Height 65535 /ColorSpace /DeviceCMYK /BitsPerComponent 16", b"x");
    draw("q 100 0 0 100 0 0 cm /Im Do Q", "/XObject << /Im 5 0 R >>", &[vast]);
    // Forms that draw each other a hundred times over, ten deep: the work, not only the depth, is bounded.
    let many = "/F Do ".repeat(100);
    let forms: Vec<Vec<u8>> = (0..10).map(|i| stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /F {} 0 R >> >>", if i == 9 { 5 } else { 6 + i }), format!("0 0 m 1 1 l S {many}").as_bytes())).collect();
    draw(&many, "/XObject << /F 5 0 R >>", &forms);
    // Numbers that are no numbers, and sizes that are none.
    draw("1e38 1e38 1e38 1e38 1e38 1e38 cm 0 0 1e30 1e30 re f 0 0 m 1e38 -1e38 l 5 w S [0 0] 0 d 0 0 m 10 10 l S -1 w 1e9 M 0 0 m 5 5 l S BT /F 1e30 Tf (x) Tj ET", "/Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>", &[]);
    assert!(started.elapsed() < std::time::Duration::from_secs(120), "bounded work: {:?}", started.elapsed());
}

#[test]
fn the_viewer_page_holds_the_pages_their_text_and_their_links() {
    use crate::net::{Net, Resource};
    let mut all = objects("1 0 0 rg 0 0 100 100 re f BT /F1 10 Tf 10 80 Td (Find <me> & copy me) Tj ET", "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>", &[o("<< /Title (Made by hand) >>")]);
    all[1] = o("<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>");
    all[2] = String::from_utf8(all[2].clone()).unwrap().replace("/Contents", "/Annots [<< /Subtype /Link /Rect [10 10 60 30] /A << /S /URI /URI (https://example.org/x?a=1&b=2) >> >> << /Subtype /Link /Rect [0 0 5 5] /Dest [6 0 R /XYZ 0 150 0] >>] /Contents").into_bytes();
    all.push(o("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] >>"));
    let file = build_with(&all, "/Info 5 0 R");
    let res = Resource { bytes: file.clone(), content_type: "application/pdf".into(), url: url::Url::parse("https://example.test/docs/report%20one.pdf").unwrap(), status: 200, headers: Vec::new() };
    let html = FONTS.with(|f| view::page(&res, &mut f.borrow_mut()));
    assert!(html.contains("<title>Made by hand</title>") && html.contains("/ 2 pages"), "{html}");
    assert!(html.contains("<a href=\"https://example.test/docs/report%20one.pdf\" download=\"report one.pdf\">Save</a>"));
    // Each page is a box of its size (four thirds of a CSS pixel to a point, sixteen to a rem) with a canvas for the viewer to draw on.
    assert!(html.contains("<div class=page id=p1 style=\"width:8.3125rem;height:8.3125rem\"><canvas data-swish-pdf=") && html.contains("<div class=page id=p2 style=\"width:25rem;height:16.6875rem\">"));
    assert!(html.contains(">Find &lt;me&gt; &amp; copy me</div>"));
    assert!(html.contains("<a href=\"https://example.org/x?a=1&amp;b=2\" style=\"left:0.8333rem;top:5.8333rem;width:4.1667rem;height:1.6667rem\"></a>"));
    // A link into the document goes to a mark put where it leads: 50 points down the second page.
    assert!(html.contains("<a href=\"#d0\"") && html.contains("<span class=d id=d0 style=\"top:calc(4.1667rem - 44px)\">"), "{html}");
    // Shown as a page, the document is drawn where its canvas is, and its text is in the page to be found.
    let mut net = Net::default();
    let url = url::Url::parse("https://example.test/docs/report%20one.pdf").unwrap();
    FONTS.with(|f| {
        let fonts = &mut *f.borrow_mut();
        let mut page = crate::page::Page::from_html(&url, &html, &mut net, fonts, 400.0, 300.0);
        page.layout(&mut net, fonts, 400.0, 300.0);
        let mut c = crate::paint::Canvas::new(400, 300);
        page.paint(&mut c, fonts, 0.0, 0.0);
        let px = |x: usize, y: usize| {
            let p = c.px[y * c.w + x];
            [(p >> 16) as u8, (p >> 8) as u8, p as u8]
        };
        // The first page is 133 wide, in the middle of a window of 400, under the bar.
        assert_eq!((px(200, 120), px(100, 120)), (RED, [0x52, 0x56, 0x59]));
        assert_eq!(page.title, "Made by hand");
        let body = page.dom.find_tag("body").unwrap();
        assert!(page.dom.text_content(body).contains("Find <me> & copy me"));
    });
    // A file that is no PDF, and one that is locked, are told of on a page, with the way to keep them.
    let sorry = |bytes: &[u8]| FONTS.with(|f| view::page(&Resource { bytes: bytes.to_vec(), ..Resource { bytes: Vec::new(), content_type: "application/pdf".into(), url: url.clone(), status: 200, headers: Vec::new() } }, &mut f.borrow_mut()));
    assert!(sorry(b"%PDF-1.4 but nothing more").contains("This PDF cannot be shown") && sorry(b"").contains(">Save</a>"));
    assert!(sorry(include_bytes!("../../tests/pdf/locked-password.pdf")).contains("This PDF is locked"));
    view::new_page();
}

#[test]
fn a_pdf_in_a_frame_is_shown_in_the_page() {
    use crate::net::Net;
    // HTML 4.8.6 and 4.8.7: <embed> and <object> hand what they hold to whatever shows its type;
    // 8.9.1.6: the page is told that PDFs are shown here.
    let mut all = objects("0 0 1 rg 0 200 100 200 re f 1 0 0 rg 0 0 100 200 re f", "", &[]);
    all[2] = String::from_utf8(all[2].clone()).unwrap().replace("[0 0 100 100]", "[0 0 100 400]").into_bytes();
    let file = build(&all);
    let address = format!("data:application/pdf,{}", file.iter().map(|b| format!("%{b:02X}")).collect::<String>());
    let html = format!(
        "<!DOCTYPE html><body style='margin:0'><embed id=e type='application/pdf' src='{address}' style='display:block;width:300px;height:250px'>\
         <object id=o type='application/pdf' data='{address}' style='display:block;width:300px;height:250px'>not shown</object>\
         <iframe id=i src='{address}' style='display:block;border:0;width:300px;height:250px'></iframe>\
         <script>const n = navigator, t = n.mimeTypes['application/pdf'];\
         document.body.setAttribute('says', [n.pdfViewerEnabled, n.plugins.length, n.plugins[0].name, n.plugins.namedItem('PDF Viewer') === n.plugins[0], t.suffixes, t.enabledPlugin === n.plugins[0], n.mimeTypes.length, n.plugins[0][0].type, n.mimeTypes.item(1).type].join());</script>"
    );
    let url = url::Url::parse("https://example.test/page").unwrap();
    let mut net = Net::default();
    FONTS.with(|f| {
        let fonts = &mut *f.borrow_mut();
        let mut page = crate::page::Page::live_from_html(&url, &html, &mut net, fonts, 400.0, 800.0);
        page.layout(&mut net, fonts, 400.0, 800.0);
        let body = page.dom.find_tag("body").unwrap();
        assert_eq!(page.dom.element(body).unwrap().attr("says"), Some("true,5,PDF Viewer,true,pdf,true,2,application/pdf,text/pdf"));
        const GREY: [u8; 3] = [0x52, 0x56, 0x59];
        // What is at a place of each frame; each is a page of its own, which takes its time.
        let mut until = |page: &mut crate::page::Page, at: (usize, usize), want: [[u8; 3]; 3], what: &str| {
            let mut got = [WHITE; 3];
            for _ in 0..3000 {
                page.pump(&mut net, fonts, 0.0, 400.0, 800.0);
                page.layout(&mut net, fonts, 400.0, 800.0);
                let mut c = crate::paint::Canvas::new(400, 800);
                page.paint(&mut c, fonts, 0.0, 0.0);
                got = [0, 250, 500].map(|top| {
                    let p = c.px[(top + at.1) * c.w + at.0];
                    [(p >> 16) as u8, (p >> 8) as u8, p as u8]
                });
                if got == want {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("{what}: {got:?}, not {want:?}");
        };
        // In each, an <embed>, an <object> and an <iframe>, the page of the document is in the middle under the bar.
        until(&mut page, (150, 150), [BLUE; 3], "the pages");
        until(&mut page, (20, 150), [GREY; 3], "beside the pages");
        // It moves under the wheel.
        let mut other = Net::default();
        assert!(page.wheel(&mut other, &mut Fonts::new(), 150.0, 650.0, 200.0));
        until(&mut page, (150, 150), [BLUE, BLUE, RED], "moved by the wheel");
        // The page around it does not get at the viewer, and so neither at what is filled in there.
        assert_eq!(page.ask("Array.from(document.querySelectorAll('iframe, embed, object'), (f) => { try { return String(f.contentDocument) + (f.contentWindow ? typeof f.contentWindow.document : ''); } catch (e) { return e.name; } }).join()", &mut other, &mut Fonts::new()), "undefined,SecurityError,SecurityError");
    });
    view::new_page();
}

/// The viewer's page for a document, its scripts running, in a window 400 pixels by 300.
fn viewer(file: Vec<u8>, address: &str, then: impl FnOnce(&mut dyn FnMut(&str) -> String)) {
    use crate::net::{Net, Resource};
    let url = url::Url::parse(address).unwrap();
    FONTS.with(|f| {
        let (fonts, mut net) = (&mut *f.borrow_mut(), Net::default());
        let html = view::page(&Resource { bytes: file, content_type: "application/pdf".into(), url: url.clone(), status: 200, headers: Vec::new() }, fonts);
        let mut page = crate::page::Page::live_from_html(&url, &html, &mut net, fonts, 400.0, 300.0);
        page.layout(&mut net, fonts, 400.0, 300.0);
        // Nothing to ask: what waits in the page is done.
        then(&mut |code| {
            if code.is_empty() {
                page.pump(&mut net, fonts, 0.0, 400.0, 300.0);
            }
            page.ask(code, &mut net, fonts)
        });
    });
    view::new_page();
}

/// Three pages of 150 points by 300, which is 200 CSS pixels by 400.
fn three() -> Vec<u8> {
    build(&[o("<< /Type /Catalog /Pages 2 0 R >>"), o("<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /MediaBox [0 0 150 300] >>"), o("<< /Type /Page >>"), o("<< /Type /Page >>"), o("<< /Type /Page >>")])
}

#[test]
fn the_tools_zoom_fit_and_go_to_a_page() {
    const SEEN: &str = "[document.getElementById('size').textContent, document.getElementById('p1').offsetWidth, document.getElementById('number').value]";
    viewer(three(), "https://example.test/a.pdf", |ask| {
        ask("const press = (id) => document.getElementById(id).click(), type = (n) => { const box = document.getElementById('number'); box.focus(); box.value = n; box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }; 0");
        assert_eq!(ask(SEEN), "100%,200,1");
        // To a page by its number: its top is under the bar.
        assert_eq!(ask("(type('3'), Math.round(document.getElementById('p3').getBoundingClientRect().top))"), "44");
        assert_eq!(ask(SEEN), "100%,200,3");
        // Larger and smaller, staying on the page.
        ask("press('more')");
        assert_eq!(ask(SEEN), "110%,220,3");
        ask("(press('less'), press('less'))");
        assert_eq!(ask(SEEN), "90%,180,3");
        // To the width of the window, less a little at the sides; and the whole page in the window.
        ask("press('wide')");
        assert_eq!(ask("[document.getElementById('p1').offsetWidth, document.getElementById('wide').className]"), "376,on");
        ask("press('whole')");
        assert_eq!(ask("Math.round(document.getElementById('p1').offsetHeight)"), "248");
        ask("press('size')");
        assert_eq!(ask(SEEN), "100%,200,3");
        // What is no page is passed over; past the end is the last.
        ask("type('x')");
        assert_eq!(ask(SEEN), "100%,200,3");
        ask("(type('1'), type('99'))");
        assert_eq!(ask(SEEN), "100%,200,3");
    });
    // The address may say where to open it (RFC 8118); a page too wide for the window is made to fit.
    viewer(three(), "https://example.test/a.pdf#page=2&zoom=50", |ask| assert_eq!(ask(SEEN), "50%,100,2"));
    let wide = String::from_utf8_lossy(&three()).replace("[0 0 150 300]", "[0 0 600 300]").into_bytes();
    viewer(wide, "https://example.test/a.pdf", |ask| assert_eq!(ask("document.getElementById('p1').offsetWidth"), "376"));
}

#[test]
fn the_text_of_a_long_document_comes_after_its_pages() {
    // Three lines are read before it is shown (in tests); the last page is out of view, and comes later.
    let page = |n: usize| o(&format!("<< /Type /Page /Contents {n} 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Annots [<< /Subtype /Link /Rect [0 0 9 9] /Dest [3 0 R /Fit] >>] >>"));
    let words = |w: &str| stream("", format!("BT /F1 10 Tf 10 280 Td ({w} one) Tj 0 -20 Td ({w} two) Tj ET").as_bytes());
    let mut all = vec![o("<< /Type /Catalog /Pages 2 0 R >>"), o("<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /MediaBox [0 0 150 900] >>")];
    all.extend([page(6), page(7), page(8), words("First"), words("Second"), words("Third")]);
    viewer(build(&all), "https://example.test/a.pdf", |ask| {
        const TEXT: &str = "Array.from(document.getElementById('p3').querySelectorAll('.t, a'), (e) => e.textContent || e.getAttribute('href')).join()";
        assert_eq!(ask("(document.getElementById('p2').textContent.slice(0, 10), document.getElementById('p3').hasAttribute('data-late'))"), "true");
        ask("(document.getElementById('number').focus(), document.getElementById('number').value = '3', document.getElementById('number').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })))");
        assert_eq!(ask(TEXT), "Third one,Third two,#p1");
        // Only the viewer knows the number of the document.
        assert_eq!(ask("(() => { const c = document.createElement('canvas'); c.setAttribute('data-swish-pdf', '1:0'); return c.getContext('swish-pdf'); })()"), "null");
    });
}

#[test]
fn a_locked_document_asks_for_its_password() {
    let locked = include_bytes!("../../tests/pdf/locked-password.pdf").to_vec();
    viewer(locked, "https://example.test/a.pdf", |ask| {
        let mut open = |word: &str| {
            ask(&format!("(document.querySelector('input').value = '{word}', document.querySelector('button').click())"));
            ask("document.body.textContent")
        };
        let said = open("wrong");
        assert!(said.contains("That password does not open it."), "{said}");
        let said = open("secret");
        assert!(said.contains("Locked text 123"), "{said}");
        assert_eq!(ask("[document.title, document.getElementById('number').value]"), "A locked file,1");
    });
}

#[test]
fn text_is_found_selected_and_copied() {
    use crate::net::{Net, Resource};
    let fonts_of = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    let file = build(&objects("BT /F1 10 Tf 10 80 Td (First words) Tj 0 -20 Td (Second line) Tj ET", fonts_of, &[]));
    let url = url::Url::parse("https://example.test/a.pdf").unwrap();
    FONTS.with(|f| {
        let (fonts, mut net) = (&mut *f.borrow_mut(), Net::default());
        let html = view::page(&Resource { bytes: file, content_type: "application/pdf".into(), url: url.clone(), status: 200, headers: Vec::new() }, fonts);
        let mut page = crate::page::Page::live_from_html(&url, &html, &mut net, fonts, 400.0, 300.0);
        page.layout(&mut net, fonts, 400.0, 300.0);
        assert_eq!(page.seek(&mut net, fonts, "second line", 0).1, 1);
        // The page is 133 pixels wide in the middle of 400; the first line is 20 points down it, the second 40.
        let (x, y) = (200.0 - 66.5, 48.0);
        page.pointer_down(&mut net, fonts, x + 14.0, y + 23.0, 1);
        page.pointer_move(&mut net, fonts, x + 100.0, y + 49.0);
        page.pointer_up(&mut net, fonts, x + 100.0, y + 49.0, 1);
        assert_eq!(page.picked_text(&mut net, fonts), "First words\nSecond line");
    });
    view::new_page();
}
