//! Forms: filling them in, what their fields and the notes on a page look like, writing them
//! back into the file, and the viewer's page for all that.

use super::*;
use crate::pdf::form::{Kind, Press, Value};
use crate::pdf::object::Obj;
use crate::pdf::{looks, save};

const HELV: &str = "/Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";

/// A document of one page of 200 points each way with these fields, objects 6 and up, each an
/// annotation of the page.
fn form(acro: &str, fields: &[String]) -> Vec<Vec<u8>> {
    let refs: Vec<String> = (0..fields.len()).map(|i| format!("{} 0 R", i + 6)).collect();
    let refs = refs.join(" ");
    let mut all = vec![
        o("<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>"),
        o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        o(&format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Annots [{refs}] >>")),
        stream("", b""),
        o(&format!("<< /Fields [{refs}] /DA (/Helv 0 Tf 0 g) /DR << /Font << {HELV} >> >> {acro} >>")),
    ];
    all.extend(fields.iter().map(|f| o(&format!("<< /Type /Annot /Subtype /Widget /F 4 {f} >>"))));
    all
}

/// One of each kind of field.
fn each() -> Vec<String> {
    [
        "/FT /Tx /T (name) /TU (Your name) /V (Ann) /DV (Nobody) /Rect [10 170 110 190] /MaxLen 10",
        "/FT /Tx /T (story) /Ff 4096 /V (one\\rtwo) /Rect [10 120 110 165] /DA (/Helv 10 Tf 1 0 0 rg)",
        "/FT /Btn /T (agree) /Rect [120 170 140 190] /MK << /CA (4) /BC [0 0 1] >>",
        "/FT /Ch /T (town) /Ff 131072 /Opt [[(w) (Wellington)] [(a) (Auckland)]] /V (w) /Rect [10 90 110 110]",
        "/FT /Ch /T (many) /Ff 2097152 /Opt [(red) (green) (blue)] /V [(red) (blue)] /Rect [10 30 110 80]",
        "/FT /Btn /Ff 65536 /T (clear) /MK << /CA (Clear) /BG [0.8] >> /A << /S /ResetForm >> /Rect [120 30 190 50]",
        "/FT /Tx /T (fixed) /Ff 1 /V (still) /Rect [120 90 190 110]",
        "/FT /Tx /T (comb) /Ff 16777216 /MaxLen 5 /V (123) /MK << /BC [0 1 0] >> /Rect [120 60 170 80]",
    ]
    .map(String::from)
    .to_vec()
}

fn open(all: &[Vec<u8>]) -> Doc {
    Doc::open(build(all)).ok().expect("a document that opens")
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn with_fonts<T>(f: impl FnOnce(&mut Fonts) -> T) -> T {
    FONTS.with(|fonts| f(&mut fonts.borrow_mut()))
}

fn field(doc: &Doc, name: &str) -> usize {
    doc.form().fields.iter().position(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}"))
}

/// Two radio buttons and a field shown twice, each under a parent of its own.
fn kin(more: &str) -> Vec<Vec<u8>> {
    let look = |on: &str| format!("/AP << /N << /{on} 12 0 R /Off 13 0 R >> >>");
    vec![
        o("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 8 0 R] /DA (/Helv 12 Tf 0 g) >> >>"),
        o("<< /Type /Pages /Kids [3 0 R 11 0 R] /Count 2 /MediaBox [0 0 100 100] >>"),
        o("<< /Type /Page /Parent 2 0 R /Annots [6 0 R 7 0 R 9 0 R] >>"),
        stream("", b""),
        o(&format!("<< /FT /Btn /Ff {} /T (size) /V /S /Kids [6 0 R 7 0 R] {more} >>", 32768 | 16384)),
        o(&format!("<< /Subtype /Widget /Parent 5 0 R /AS /S /Rect [0 0 10 10] {} >>", look("S"))),
        o(&format!("<< /Subtype /Widget /Parent 5 0 R /AS /Off /Rect [20 0 30 10] {} >>", look("L"))),
        o("<< /FT /Tx /T (who) /Kids [9 0 R 10 0 R] >>"),
        o("<< /Subtype /Widget /Parent 8 0 R /Rect [0 50 90 70] >>"),
        o("<< /Subtype /Widget /Parent 8 0 R /Rect [0 50 90 70] >>"),
        o("<< /Type /Page /Parent 2 0 R /Annots [10 0 R] >>"),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 10 10]", b"1 0 0 rg 0 0 10 10 re f"),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 10 10]", b"0 0 1 rg 0 0 10 10 re f"),
    ]
}

#[test]
fn a_form_is_read_with_what_its_fields_hold() {
    let doc = open(&form("", &each()));
    let f = doc.form();
    let kinds: Vec<Kind> = f.fields.iter().map(|f| f.kind).collect();
    assert_eq!(kinds, [Kind::Text, Kind::Text, Kind::Check, Kind::Combo, Kind::List, Kind::Push, Kind::Text, Kind::Text]);
    assert_eq!((doc.value(0), doc.value(1), doc.value(2), doc.value(3), doc.value(4)), (text("Ann"), text("one\ntwo"), Value::On(vec![false]), text("w"), Value::Picked(vec![0, 2])));
    assert_eq!((f.fields[0].tip.as_str(), f.fields[0].max, f.fields[1].multiline(), f.fields[4].many(), f.fields[7].comb()), ("Your name", Some(10), true, true, Some(5)));
    assert_eq!(f.fields[3].shown("a"), "Auckland");
    // What a parent says holds for the places under it, and both are one field.
    let doc = open(&kin(""));
    let f = doc.form();
    assert_eq!(f.fields.iter().map(|f| (f.name.as_str(), f.widgets.len())).collect::<Vec<_>>(), [("size", 2), ("who", 2)]);
    assert_eq!(doc.value(0), Value::On(vec![true, false]));
    // No form, and one that goes round in circles.
    assert!(Doc::open(build(&objects("", "", &[]))).ok().unwrap().form().fields.is_empty());
    let mut all = kin("/Parent 8 0 R");
    all[7] = o("<< /FT /Tx /Parent 5 0 R /T (who) /Kids [9 0 R 10 0 R] >>");
    assert!(!open(&all).form().fields.is_empty());
}

#[test]
fn fields_take_only_what_they_may_hold() {
    let doc = open(&form("", &each()));
    let at = |n: &str| field(&doc, n);
    assert!(doc.write(at("name"), "A very long name\n"));
    assert_eq!(doc.value(0), text("A very lon"), "no longer than it may be, and on one line");
    assert!(doc.write(at("story"), "a\r\nb") && doc.value(1) == text("a\nb"));
    assert!(!doc.write(at("fixed"), "x") && !doc.write(at("agree"), "x") && !doc.write(999, "x"));
    // Only an option, unless the box takes others.
    assert!(!doc.write(at("town"), "Sydney") && doc.write(at("town"), "a"));
    assert!(doc.pick(at("many"), vec![1, 1, 99]) && doc.value(4) == Value::Picked(vec![1]));
    assert!(doc.tick(2) && doc.value(2) == Value::On(vec![true]) && !doc.tick(0) && !doc.tick(999));
    assert_eq!(doc.edits().len(), 5);
    // Put back as it was, a field is not changed at all.
    assert!(doc.write(at("name"), "Ann") && !doc.changed(0) && !doc.write(at("name"), "Ann"));
    // 12.7.5.3: reset gives the value the file names for that, or none.
    let Press::Reset(all) = doc.press(5) else { panic!("a button that clears") };
    doc.reset(&all);
    assert_eq!((doc.value(0), doc.value(1), doc.value(2), doc.value(4), doc.value(6)), (text("Nobody"), text(""), Value::On(vec![false]), Value::Picked(vec![]), text("")));
}

#[test]
fn radio_buttons_go_on_one_at_a_time() {
    let doc = open(&kin(""));
    assert!(doc.tick(1) && doc.value(0) == Value::On(vec![false, true]));
    // This group always has one on.
    assert!(!doc.tick(1));
    let free = open(&kin("").into_iter().map(|b| String::from_utf8(b).unwrap().replace("49152", "32768").into_bytes()).collect::<Vec<_>>());
    assert!(free.tick(0) && free.value(0) == Value::On(vec![false, false]));
}

#[test]
fn what_buttons_do_is_told_and_scripts_are_not_run() {
    let button = |a: &str| format!("/FT /Btn /Ff 65536 /T (b) /A << {a} >> /Rect [0 0 9 9]");
    let press = |a: &str| open(&form("", &[button(a), "/FT /Tx /T (a.b) /Rect [0 0 9 9]".into(), "/FT /Tx /T (c) /Rect [0 0 9 9]".into()])).press(0);
    assert_eq!(press("/S /JavaScript /JS (app.alert(1))"), Press::Nothing);
    assert_eq!(press("/S /SubmitForm /F (https://example.org/)"), Press::Send);
    assert_eq!(press("/S /Launch /F (calc.exe)"), Press::Nothing);
    assert_eq!(press("/S /URI /URI (javascript:alert(1))"), Press::Nothing);
    assert_eq!(press("/S /URI /URI (https://example.org/)"), Press::Go(Target::Uri("https://example.org/".into())));
    assert_eq!(press("/S /Named /N /Print"), Press::Viewer("Print".into()));
    assert_eq!(press("/S /Named /N /Quit"), Press::Nothing);
    // Named fields and those under them; or all but those.
    assert_eq!(press("/S /ResetForm /Fields [(a)]"), Press::Reset(vec![1]));
    assert_eq!(press("/S /ResetForm /Fields [(a)] /Flags 1"), Press::Reset(vec![0, 2]));
}

#[test]
fn the_tab_key_goes_as_the_page_says() {
    let fields: Vec<String> = [(50, 10), (10, 52), (10, 10), (50, 50)].iter().enumerate().map(|(i, (x, y))| format!("/FT /Tx /T (f{i}) /Rect [{x} {y} {} {}]", x + 20, y + 10)).collect();
    let order = |tabs: &str| {
        let mut all = form("", &fields);
        all[2] = String::from_utf8(all[2].clone()).unwrap().replace("/Type /Page ", &format!("/Type /Page {tabs} ")).into_bytes();
        let doc = open(&all);
        doc.form().order(&doc, 0)
    };
    assert_eq!(order(""), [0, 1, 2, 3]);
    assert_eq!(order("/Tabs /R"), [1, 3, 2, 0]);
    assert_eq!(order("/Tabs /C"), [1, 2, 3, 0]);
}

/// How many pixels of a page drawn four times as large, within a rectangle in points, are of a colour `is` takes.
fn count(doc: &Doc, r: [u32; 4], is: impl Fn([u8; 3]) -> bool) -> usize {
    let d = with_fonts(|f| Drawn(render::draw(doc, 0, 800, 800, f).unwrap()));
    (r[0] * 4..r[2] * 4).flat_map(|x| (r[1] * 4..r[3] * 4).map(move |y| (x, y))).filter(|p| is(d.at(p.0, p.1))).count()
}

#[test]
fn fields_that_bring_no_look_are_drawn() {
    let dark = |c: [u8; 3]| c[0] < 100 && c[1] < 100 && c[2] < 100;
    let doc = open(&form("", &each()));
    // The button's ground and the blue border of the box need no letters.
    assert!(count(&doc, [121, 31, 130, 49], |c| c[0].abs_diff(204) < 3) > 800);
    assert!(count(&doc, [120, 170, 140, 190], |c| c == BLUE) > 200);
    assert_eq!(count(&doc, [123, 173, 137, 187], dark), 0, "not ticked");
    doc.tick(2);
    assert!(count(&doc, [123, 173, 137, 187], dark) > 100, "ticked");
    // The cells of a comb are parted: four lines, each a point wide and eighteen high within the border.
    let lines = count(&doc, [122, 62, 168, 78], |c| c == GREEN);
    assert!((4 * 2 * 64..4 * 5 * 64).contains(&lines), "{lines}");
    // What is chosen in a list lies on a ground of its own.
    let chosen = |c: [u8; 3]| c[2] > 90 && c[0] < 40 && c[1] < 80;
    assert!(count(&doc, [12, 68, 108, 78], chosen) > 1000 && count(&doc, [12, 56, 108, 66], chosen) == 0);
    doc.pick(4, vec![1]);
    assert!(count(&doc, [12, 56, 108, 66], chosen) > 1000);
    // Letters are made of the system's fonts, if it has any.
    if with_fonts(|f| {
        let stack = f.resolve(&["sans-serif".into()], 400, false);
        f.measure(stack, 10.0, "A")
    }) > 0.0 {
        assert!(count(&doc, [10, 170, 110, 190], dark) > 50);
        // To the right, and none at all once it is empty.
        let all: Vec<String> = each().iter().map(|f| format!("{f} /Q 2")).collect();
        let doc = open(&form("", &all));
        assert!(count(&doc, [10, 170, 50, 190], dark) == 0 && count(&doc, [70, 170, 110, 190], dark) > 50);
        doc.write(0, "");
        assert_eq!(count(&doc, [10, 170, 110, 190], dark), 0);
    }
}

#[test]
fn a_password_is_not_written_out_and_strange_letters_bring_their_font() {
    let doc = open(&form("", &["/FT /Tx /Ff 8192 /T (word) /Rect [10 10 190 30]".into(), "/FT /Tx /T (other) /Rect [10 50 190 70]".into()]));
    doc.write(0, "secret");
    let look = with_fonts(|f| looks::widget(&doc, 0, Some(f))).unwrap();
    let said = String::from_utf8(doc.file.raw(&look)).unwrap();
    assert!(said.contains("<2A2A2A2A2A2A>") && !said.contains("736563"), "{said}");
    doc.write(1, "a\u{4E2D}\u{1F600}b");
    let look = with_fonts(|f| looks::widget(&doc, 1, Some(f))).unwrap();
    let said = String::from_utf8(doc.file.raw(&look)).unwrap();
    assert!(said.contains("<61>") && said.contains("<62>"), "{said}");
}

#[test]
fn needed_looks_are_made_anew() {
    // 12.7.2, NeedAppearances: the look in the file (all red) is not to be believed.
    let mut all = form("", &["/FT /Tx /T (a) /Rect [10 10 60 60] /AP << /N 7 0 R >>".into()]);
    all.push(stream("/Type /XObject /Subtype /Form /BBox [0 0 50 50]", b"1 0 0 rg 0 0 50 50 re f"));
    assert!(count(&open(&all), [10, 10, 60, 60], |c| c == RED) > 30_000);
    all[4] = String::from_utf8(all[4].clone()).unwrap().replace("/DA", "/NeedAppearances true /DA").into_bytes();
    assert_eq!(count(&open(&all), [10, 10, 60, 60], |c| c == RED), 0);
}

#[test]
fn notes_without_a_look_are_drawn() {
    let d = |a: &str| {
        let mut all = objects("0 g 0 40 100 10 re f", "", &[]);
        all[2] = String::from_utf8(all[2].clone()).unwrap().replace("/Contents", &format!("/Annots [<< /F 4 {a} >>] /Contents")).into_bytes();
        draw_file(build(&all))
    };
    // A highlighter's ink leaves what is black black.
    d("/Subtype /Highlight /C [1 1 0] /Rect [10 30 60 60] /QuadPoints [10 60 60 60 10 30 60 30]").near(3, &[(30, 55, [255, 255, 0]), (30, 45, BLACK), (70, 55, WHITE)]);
    d("/Subtype /Highlight /C [1 0 0] /CA 0.5 /Rect [10 60 60 90]").near(3, &[(30, 75, [255, 128, 128])]);
    d("/Subtype /Square /C [1 0 0] /IC [0 1 0] /BS << /W 6 >> /Rect [10 60 60 90]").near(0, &[(12, 75, RED), (30, 75, GREEN), (57, 75, RED), (65, 75, WHITE)]);
    d("/Subtype /Circle /IC [0 0 1] /Rect [10 60 50 100]").near(0, &[(30, 80, BLUE), (12, 62, WHITE)]);
    d("/Subtype /Line /L [10 80 90 80] /C [1 0 0] /BS << /W 4 >> /LE [/None /ClosedArrow] /Rect [0 60 100 100]").near(0, &[(50, 79, RED), (50, 90, WHITE)]);
    d("/Subtype /Ink /InkList [[10 60 10 90 50 90] [70]] /C [0 0 1] /BS << /W 4 >> /Rect [0 50 100 100]").near(0, &[(10, 75, BLUE), (30, 90, BLUE), (30, 75, WHITE)]);
    d("/Subtype /StrikeOut /C [1 0 0] /Rect [10 70 60 91] /QuadPoints [10 91 60 91 10 70 60 70]").near(130, &[(30, 80, RED)]);
    d("/Subtype /FreeText /DA (/Helv 12 Tf 0 g) /C [0 1 0] /Contents (Hi) /Rect [10 60 90 95]").near(0, &[(80, 65, GREEN)]);
    d("/Subtype /Polygon /Vertices [10 60 90 60 50 95] /IC [1 0 0] /Rect [0 50 100 100]").near(0, &[(50, 70, RED)]);
    // Nonsense in any of them is passed over.
    for bad in ["/Subtype /Line /L [1 2]", "/Subtype /Ink /InkList 7", "/Subtype /Polygon /Vertices [(a) (b) (c) (d)]", "/Subtype /Square /RD [90 90 90 90] /BS << /W 1e30 >>", "/Subtype /Highlight /QuadPoints [1 2 3]"] {
        d(&format!("{bad} /Rect [0 0 50 30]"));
    }
}

#[test]
fn notes_are_for_the_screen_or_for_paper() {
    // 12.5.3: 4 is Print, 32 NoView, 2 Hidden.
    for (flags, screen, paper) in [(0, true, false), (4, true, true), (36, false, true), (6, false, false)] {
        let mut all = objects("", "", &[]);
        all[2] = String::from_utf8(all[2].clone()).unwrap().replace("/Contents", &format!("/Annots [<< /F {flags} /Subtype /Square /IC [1 0 0] /Rect [0 0 100 100] >>] /Contents")).into_bytes();
        let doc = open(&all);
        for (want, there) in [(looks::For::Screen, screen), (looks::For::Paper, paper)] {
            let d = with_fonts(|f| Drawn(render::draw_for(&doc, 0, 100, 100, want, f).unwrap()));
            assert_eq!(d.at(50, 50) == RED, there, "{flags} {want:?}");
        }
    }
}

/// Fill in one of each, save, and open what was saved.
fn filled_again(doc: &Doc, password: &[u8]) -> (Vec<u8>, Doc) {
    let file = with_fonts(|f| save::filled(doc, f)).unwrap();
    assert!(file.starts_with(&doc.file.data), "the file as it came is all still there");
    let again = Doc::open_with(file.clone(), password).ok().expect("a file that opens");
    assert!(again.edits().is_empty());
    for (f, v) in doc.edits() {
        assert_eq!(again.value(f), v, "{}", doc.form().fields[f].name);
    }
    (file, again)
}

fn fill(doc: &Doc) {
    assert!(doc.write(field(doc, "name"), "Zo\u{EB} (\\)") && doc.write(field(doc, "story"), "x\n\u{4E2D}\u{1F600}") && doc.write(field(doc, "town"), "a"));
    assert!(doc.tick(field(doc, "agree")) && doc.pick(field(doc, "many"), vec![1, 2]) && doc.write(field(doc, "comb"), "98765"));
}

#[test]
fn what_was_filled_in_is_written_into_the_file() {
    let file = build_with(&form("/XFA [(datasets) 4 0 R]", &each()), "/ID [<0102> <0304>]");
    let doc = Doc::open(file.clone()).ok().unwrap();
    assert_eq!(with_fonts(|f| save::filled(&doc, f)).unwrap(), file, "nothing filled in, nothing changed");
    fill(&doc);
    let (_, again) = filled_again(&doc, b"");
    assert_eq!(again.pages.len(), 1);
    // Every field has a look in the file now, and the other shape of the form is gone.
    let acro = again.file.at(again.file.root().dict().unwrap(), "AcroForm");
    assert!(!acro.dict().unwrap().has("XFA"));
    let w = &again.form().widgets[2].dict;
    assert_eq!((again.file.at(w, "AS").name(), again.form().widgets[2].on.as_str()), (Some("Yes"), "Yes"));
    for k in [0, 1, 3, 4, 7] {
        let w = &again.form().widgets[k].dict;
        assert!(again.file.at(again.file.at(w, "AP").dict().unwrap(), "N").stream().is_some(), "{k}");
    }
    // It looks the same opened again as it did filled in, by what is in the file.
    let (a, b) = with_fonts(|f| (render::draw(&doc, 0, 400, 400, f).unwrap(), render::draw(&again, 0, 400, 400, f).unwrap()));
    let far = a.rgba.iter().zip(&b.rgba).filter(|(a, b)| a.abs_diff(**b) > 60).count();
    assert!(far < 200, "{far} are different");
    // And it can be filled in once more: cleared, and unticked.
    again.write(0, "");
    again.tick(2);
    let (_, third) = filled_again(&again, b"");
    assert_eq!((third.value(1), third.value(2)), (text("x\n\u{4E2D}\u{1F600}"), Value::On(vec![false])));
}

#[test]
fn fields_shown_twice_and_radio_buttons_are_kept_together() {
    let doc = open(&kin(""));
    assert!(doc.write(1, "both") && doc.tick(1));
    let (_, again) = filled_again(&doc, b"");
    let states: Vec<Option<String>> = (0..2).map(|k| again.file.at(&again.form().widgets[k].dict, "AS").name().map(String::from)).collect();
    assert_eq!(states, [Some("Off".into()), Some("L".into())]);
    assert_eq!(again.file.at(again.file.get(5).dict().unwrap(), "V").name(), Some("L"));
    for n in [9, 10] {
        assert!(again.file.at(again.file.get(n).dict().unwrap(), "AP").dict().is_some(), "{n}");
        assert!(again.file.at(again.file.get(n).dict().unwrap(), "V").is_null());
    }
}

#[test]
fn fields_written_into_the_page_itself_can_be_kept() {
    let mut all = form("", &[]);
    all[2] = o("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [<< /Subtype /Link /Rect [0 0 1 1] >> << /Subtype /Widget /FT /Tx /T (a) /Rect [10 10 90 30] >>] >>");
    let doc = open(&all);
    assert!(doc.write(0, "kept"));
    let (_, again) = filled_again(&doc, b"");
    assert_eq!(again.file.at(&again.pages[0].dict, "Annots").array().unwrap().len(), 2);
}

#[test]
fn a_file_with_its_table_in_a_stream_or_with_none_is_written_to() {
    // 7.5.8: the newest table is a stream; what is added has one too.
    let objects = form("", &each());
    let plain = build(&objects);
    let end = crate::pdf::file::find(&plain, b"xref\n").unwrap();
    let mut file = plain[..end].to_vec();
    let n = objects.len() + 1;
    let mut rows = vec![0u8, 0, 0, 0, 255];
    for i in 1..n {
        let at = crate::pdf::file::find(&plain, format!("\n{i} 0 obj").as_bytes()).unwrap() + 1;
        rows.extend([1, (at >> 16) as u8, (at >> 8) as u8, at as u8, 0]);
    }
    rows.extend([1, (end >> 16) as u8, (end >> 8) as u8, end as u8, 0]);
    file.extend(format!("{n} 0 obj\n").bytes());
    file.extend(stream(&format!("/Type /XRef /Size {} /W [1 3 1] /Root 1 0 R", n + 1), &rows));
    file.extend(format!("\nendobj\nstartxref\n{end}\n%%EOF").bytes());
    let doc = Doc::open(file).ok().unwrap();
    assert_eq!(doc.file.newest(), Some((end, true)));
    fill(&doc);
    let (_, again) = filled_again(&doc, b"");
    assert!(again.file.newest().is_some_and(|n| n.1));
    // No table that is right: what is written has a whole one.
    let broken = [&plain[..end], b"startxref\n7\n%%EOF"].concat();
    let doc = Doc::open([broken, b"\ntrailer << /Root 1 0 R >>".to_vec()].concat()).ok().unwrap();
    assert_eq!(doc.file.newest(), None);
    fill(&doc);
    let (_, again) = filled_again(&doc, b"");
    assert!(again.file.newest().is_some());
}

#[test]
fn locked_files_are_written_with_their_lock() {
    // Every kind of lock (7.6): a form put into each of the samples, itself by way of saving.
    for (name, file) in [
        ("rc4-40", &include_bytes!("../../tests/pdf/locked-rc4-40.pdf")[..]),
        ("rc4-128", include_bytes!("../../tests/pdf/locked-rc4-128.pdf")),
        ("aes-128", include_bytes!("../../tests/pdf/locked-aes-128.pdf")),
        ("aes-256", include_bytes!("../../tests/pdf/locked-aes-256.pdf")),
        ("password", include_bytes!("../../tests/pdf/locked-password.pdf")),
    ] {
        let word: &[u8] = if name == "password" { b"secret" } else { b"" };
        let Some(file) = with_form(file, word) else { panic!("{name}: no form could be put in") };
        let mut doc = Doc::open_with(file, word).ok().expect(name);
        assert_eq!(doc.form().fields.len(), 1, "{name}");
        // All of these may be printed, but only the last may be filled in by who has no owner's password.
        assert!(doc.allows(Doc::PRINT) && doc.open_to(0) == (name == "password") && (doc.open_to(0) || !doc.write(0, "no")), "{name}");
        doc.file.crypt.as_mut().unwrap().allowed = -1;
        assert!(doc.write(0, "Filled in under lock"));
        let (file, again) = filled_again(&doc, word);
        assert_eq!(again.value(0), text("Filled in under lock"), "{name}");
        assert!(crate::pdf::file::find(&file, b"Filled in").is_none(), "{name}: what was written can be read without opening it");
        // Its look is under lock too, and reads back as content.
        let look = with_fonts(|f| looks::widget(&again, 0, Some(f))).unwrap();
        assert!(String::from_utf8_lossy(&again.file.stream_bytes(&look)).contains("/Tx BMC"), "{name}");
        // As a file of its own, it is not locked.
        let free = with_fonts(|f| save::pages(&again, &[0], f)).unwrap();
        assert!(Doc::open(free).is_ok(), "{name}");
    }
}

/// Add a field to the first page of a file that may be locked, by an update that holds no strings.
fn with_form(file: &[u8], word: &[u8]) -> Option<Vec<u8>> {
    let doc = Doc::open_with(file.to_vec(), word).ok()?;
    let (root, page, n) = (doc.file.trailer.get("Root")?, doc.page_object(0)?, doc.file.next_number());
    let Obj::Ref(r, _) = root else { return None };
    let (prev, _) = doc.file.newest()?;
    let pages = doc.file.root().dict()?.get("Pages")?.clone();
    let Obj::Ref(p, _) = pages else { return None };
    let Some(Obj::Ref(parent, _)) = doc.pages[0].dict.get("Parent") else { return None };
    let mut out = file.to_vec();
    out.push(b'\n');
    let mut at = Vec::new();
    let mut put = |i: u32, s: String| {
        at.push((i, out.len()));
        out.extend(format!("{i} 0 obj\n{s}\nendobj\n").bytes());
    };
    put(*r, format!("<< /Type /Catalog /Pages {p} 0 R /AcroForm << /Fields [{n} 0 R] >> >>"));
    put(page, format!("<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 200 200] /Annots [{n} 0 R] >>"));
    put(n, "<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /Rect [10 10 190 40] >>".into());
    let table = out.len();
    out.extend(b"xref\n");
    at.iter().for_each(|a| out.extend(format!("{} 1\n{:010} 00000 n \n", a.0, a.1).bytes()));
    let id = doc.file.at(&doc.file.trailer, "ID").array().and_then(|a| a[0].bytes().map(|b| b.iter().map(|b| format!("{b:02X}")).collect::<String>())).unwrap_or_default();
    // The lock itself as the file has it.
    let find = |what: &[u8]| crate::pdf::file::find(file, what);
    let lock = String::from_utf8(file[find(b"/Encrypt<<")?..find(b">>\nstartxref")?].to_vec()).ok()?;
    out.extend(format!("trailer\n<< /Size {} /Root {r} 0 R {lock} /ID [<{id}> <{id}>] /Prev {prev} >>\nstartxref\n{table}\n%%EOF\n", n + 1).bytes());
    Some(out)
}

#[test]
fn chosen_pages_make_a_file_of_their_own() {
    // Three pages; the second has words that are not to go with the others.
    let page = |n: usize, more: &str| o(&format!("<< /Type /Page /Parent 2 0 R /Contents {n} 0 R {more} >>"));
    let fill = |c: &str| stream("", format!("{c} rg 0 0 50 50 re f q").as_bytes());
    let all = vec![
        o("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [9 0 R] /DA (/Helv 12 Tf 0 g) >> >>"),
        o("<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 100 80] /Rotate 90 >>"),
        page(6, ""),
        page(7, "/Annots [<< /Subtype /Link /Rect [0 0 9 9] /A << /S /URI /URI (https://example.org/hidden) >> >>]"),
        page(8, "/Annots [9 0 R] /Rotate 0"),
        fill("1 0 0"),
        fill("0 1 0"),
        fill("0 0 1"),
        o("<< /Subtype /Widget /F 4 /FT /Btn /T (box) /P 5 0 R /MK << /BG [1 0 0] >> /Rect [60 60 80 70] >>"),
        o("<< /Title (The whole) >>"),
    ];
    let doc = Doc::open(build_with(&all, "/Info 10 0 R")).ok().unwrap();
    let file = with_fonts(|f| save::pages(&doc, &[0, 2], f)).unwrap();
    assert!(crate::pdf::file::find(&file, b"0 1 0 rg").is_none() && crate::pdf::file::find(&file, b"hidden").is_none(), "what was not chosen is not in it");
    let again = Doc::open(file).ok().unwrap();
    assert_eq!((again.pages.len(), again.title.as_deref()), (2, Some("The whole")));
    assert_eq!((again.pages[0].size(), again.pages[1].size()), ((80.0, 100.0), (100.0, 80.0)));
    // The field is part of the page now, drawn although the page's content left a state open.
    assert!(again.form().fields.is_empty());
    for (p, q) in [(0, 0), (2, 1)] {
        let (w, h) = doc.pages[p].size();
        let (a, b) = with_fonts(|f| (render::draw_for(&doc, p, w as usize, h as usize, looks::For::Paper, f).unwrap(), render::draw(&again, q, w as usize, h as usize, f).unwrap()));
        assert!(a.rgba == b.rgba, "page {p}");
    }
    let d = with_fonts(|f| Drawn(render::draw(&again, 1, 100, 80, f).unwrap()));
    d.near(0, &[(70, 65, RED), (25, 25, BLUE)]);
    assert!(with_fonts(|f| save::pages(&doc, &[9], f)).is_err());
}

// ───────────────────────────── the viewer's page ─────────────────────────────

/// A folder of a test's own for what is kept.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("swish-pdf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    crate::downloads::keep_in(&dir);
    dir
}

const AT: &str = "const at = (n) => document.querySelector('[data-w=\"' + n + '\"]'); const put = (n, v) => { at(n).focus(); at(n).value = v; at(n).dispatchEvent(new Event('change', { bubbles: true })); }; 0";

#[test]
fn a_form_is_filled_in_on_the_page_and_kept() {
    let dir = folder("keep");
    viewer(build(&form("", &each())), "https://example.test/form.pdf", |ask| {
        ask(AT);
        assert_eq!(ask("[at(0).value, at(0).maxLength, at(0).title, at(1).value, at(2).checked, at(3).selectedOptions[0].textContent, Array.from(at(4).selectedOptions, (o) => o.textContent).join('+'), at(6).readOnly].join('|')"), "Ann|10|Your name|one\ntwo|false|Wellington|red+blue|true");
        assert_eq!(ask("(put(0, 'Bob'), at(2).click(), put(3, '1'), put(6, 'x'), [at(0).value, at(2).checked, at(3).value, at(6).value].join())"), "Bob,true,1,still");
        // Asked for by a script with nobody there, nothing is kept; and it is when the user wants it.
        const KEEP: &str = "(document.querySelector('a[download]').click(), document.querySelector('#pick button').click(), document.getElementById('note').textContent)";
        crate::apart::unacted();
        assert_eq!(ask(KEEP), "Press Save to keep the file");
        assert_eq!(std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "pdf")).count(), 0);
        crate::apart::acted();
        assert_eq!(ask(KEEP), "form.pdf is kept in Downloads (Ctrl+J)");
        let kept = Doc::open(std::fs::read(dir.join("form.pdf")).unwrap()).ok().unwrap();
        assert_eq!((kept.value(0), kept.value(2), kept.value(3)), (text("Bob"), Value::On(vec![true]), text("a")));
        // The button that clears the form.
        assert_eq!(ask("(at(5).click(), [at(0).value, at(2).checked, at(3).value].join())"), "Nobody,false,-1");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_field_shown_twice_is_filled_in_once() {
    viewer(build(&kin("")), "https://example.test/form.pdf", |ask| {
        ask(AT);
        assert_eq!(ask("(put(2, 'both'), [at(3).value, at(0).checked, at(1).checked].join())"), "both,true,false");
        assert_eq!(ask("(at(1).click(), [at(0).checked, at(1).checked].join())"), "false,true");
        // This one does not go off again.
        assert_eq!(ask("(at(1).click(), [at(0).checked, at(1).checked].join())"), "false,true");
    });
}

#[test]
fn what_is_in_a_form_never_becomes_markup() {
    let nasty = "\"><img src=x onerror=document.title='bad'></textarea></select><script>document.title='bad'</script>";
    let pdf = nasty.replace('(', "\\(").replace(')', "\\)");
    let fields: Vec<String> = ["/FT /Tx", "/FT /Tx /Ff 4096", "/FT /Ch /Ff 131072", "/FT /Ch /Ff 393216", "/FT /Ch", "/FT /Btn", "/FT /Btn /Ff 65536 /A << /S /ResetForm >>"]
        .iter()
        .enumerate()
        .map(|(i, f)| format!("{f} /T (f{i}{pdf}) /TU ({pdf}) /V ({pdf}) /Opt [({pdf}) [({pdf}) ({pdf}2)]] /MK << /CA ({pdf}) >> /Rect [0 {} 90 {}]", i * 20, i * 20 + 18))
        .collect();
    viewer(build(&form("", &fields)), "https://example.test/form.pdf", |ask| {
        assert_eq!(ask("[document.title, document.images.length, document.scripts.length, document.querySelectorAll('[data-w]').length].join()"), "form.pdf,0,1,7");
        assert_eq!(ask("document.querySelector('[data-w=\"0\"]').value"), nasty);
        assert_eq!(ask("document.querySelector('[data-w=\"1\"]').value"), nasty);
        assert_eq!(ask("(document.querySelector('[data-more]').click(), [document.querySelector('.opts').children.length, document.images.length, document.title].join())"), "2,0,form.pdf");
    });
}

#[test]
fn nobody_else_gets_at_a_document() {
    viewer(build(&form("", &each())), "https://example.test/form.pdf", |ask| {
        // Without its number, a canvas is told nothing; and there is no native to call by its name.
        assert_eq!(ask("(() => { const c = document.createElement('canvas'); c.setAttribute('data-swish-pdf', '1:0'); return [c.getContext('swish-pdf', '{\"do\":\"text\"}'), c.getContext('swish-pdf', '{\"do\":\"print\"}'), typeof __pdfAsk, typeof __pdfText].join(); })()"), ",,undefined,undefined");
    });
}

#[test]
fn a_file_that_forbids_it_is_not_printed_or_filled_in() {
    // /P with neither printing nor filling in allowed (7.6.3.2).
    let mut doc = Doc::open(include_bytes!("../../tests/pdf/locked-rc4-128.pdf").to_vec()).ok().unwrap();
    doc.file.crypt.as_mut().unwrap().allowed = -4 & !(Doc::PRINT | Doc::FILL);
    assert!(!doc.allows(Doc::PRINT) && !doc.allows(Doc::FILL));
    doc.file.crypt.as_mut().unwrap().allowed = -4;
    assert!(doc.allows(Doc::PRINT) && doc.allows(Doc::FILL));
}

/// Run what waits in the page until something is so.
fn until(ask: &mut dyn FnMut(&str) -> String, what: &str, want: &str) {
    for _ in 0..1500 {
        ask("");
        if ask(what) == want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{what} is {}, not {want}", ask(what));
}

#[test]
fn the_panel_prints_what_was_filled_in() {
    let dir = folder("print");
    viewer(build(&form("", &each())), "https://example.test/printed form.pdf", |ask| {
        ask(AT);
        ask("(put(0, 'On paper'), at(2).click(), document.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, bubbles: true })))");
        until(ask, "document.getElementById('print-printer').value", "Good one");
        until(ask, "document.querySelector('.go').disabled", "false");
        assert_eq!(ask("[document.querySelector('.turn span').textContent, document.getElementById('print-sides').row.style.display].join()"), "1 of 1,");
        // Pages that are not there cannot be printed.
        ask("(document.getElementById('print-which').value = 'some', document.getElementById('print-which').onchange(), document.getElementById('print-range').value = '2', document.getElementById('print-range').oninput())");
        assert_eq!(ask("[document.querySelector('.go').disabled, document.querySelector('.why').textContent].join()"), "true,There is no page 2: the last is 1");
        ask("(document.getElementById('print-range').value = '1', document.getElementById('print-range').oninput())");
        // Nobody there: nothing is printed.
        crate::apart::unacted();
        ask("document.querySelector('.go').click()");
        assert_eq!(ask("document.querySelector('.why').textContent"), "Press Print to print");
        crate::apart::acted();
        ask("document.querySelector('.go').click()");
        until(ask, "document.getElementById('note') ? document.getElementById('note').textContent : ''", "Sent to the printer");
        assert_eq!(ask("document.getElementById('print-panel')"), "null");
        let all = crate::print::PRINTED.lock().unwrap();
        let (job, drawn) = all.iter().find(|j| j.0.title == "printed form.pdf").unwrap();
        assert_eq!((&job.pages[..], job.printer.as_str(), &drawn[..]), (&[0][..], "Good one", &[(200, 200)][..]));
        drop(all);
        // And as a file, with what was filled in drawn on its page.
        ask("document.getElementById('print').click()");
        until(ask, "document.getElementById('print-printer').value", "Good one");
        ask("(document.getElementById('print-printer').value = 'pdf:', document.getElementById('print-printer').onchange())");
        until(ask, "document.querySelector('.go').disabled + document.querySelector('.go').textContent", "falseSave");
        crate::apart::acted();
        ask("document.querySelector('.go').click()");
        until(ask, "document.getElementById('note') ? document.getElementById('note').textContent : ''", "printed form.pdf is kept in Downloads (Ctrl+J)");
        let kept = Doc::open(std::fs::read(dir.join("printed form.pdf")).unwrap()).ok().unwrap();
        assert!(kept.form().fields.is_empty());
        assert!(view::lines(&render::text(&kept, 0)).iter().any(|l| l.text.contains("On paper")));
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// To be run by hand: fill in and save every file of the folder `SWISH_PDF_TRY`, for other readers to
/// open what comes of it in its folder `out`, beside pictures of how it looks here.
#[test]
#[ignore = "needs a folder of files to try"]
fn by_hand_a_folder_of_files_is_filled_in() {
    let dir = std::path::PathBuf::from(std::env::var("SWISH_PDF_TRY").expect("SWISH_PDF_TRY says which folder"));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for f in std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "pdf")) {
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let Ok(doc) = Doc::open(std::fs::read(&f).unwrap()) else {
            println!("{name}: does not open");
            continue;
        };
        let form = doc.form();
        for (i, field) in form.fields.iter().enumerate() {
            match field.kind {
                Kind::Text => drop(doc.write(i, if field.multiline() { "Zo\u{EB} (42)\nsecond \u{4E2D}" } else { "Zo\u{EB} (42)" })),
                Kind::Combo => drop(field.options.last().map(|o| doc.write(i, &o.0))),
                Kind::List => drop(doc.pick(i, vec![1])),
                Kind::Check | Kind::Radio => drop(doc.tick(*field.widgets.last().unwrap())),
                _ => {}
            }
        }
        let (edits, all) = (doc.edits(), (0..doc.pages.len()).collect::<Vec<_>>());
        let saved = with_fonts(|f| save::filled(&doc, f)).unwrap();
        let again = Doc::open(saved.clone()).ok().unwrap();
        let wrong: Vec<&str> = edits.iter().filter(|(f, v)| again.value(*f) != *v).map(|(f, _)| form.fields[*f].name.as_str()).collect();
        println!("{name}: {} fields, {} filled in, kept wrongly: {wrong:?}", form.fields.len(), edits.len());
        std::fs::write(out.join(format!("{name}-filled.pdf")), saved).unwrap();
        std::fs::write(out.join(format!("{name}-pages.pdf")), with_fonts(|f| save::pages(&doc, &all, f)).unwrap()).unwrap();
        let (w, h) = doc.pages[0].size();
        let img = with_fonts(|f| render::draw(&doc, 0, w as usize, h as usize, f)).unwrap();
        let mut c = crate::paint::Canvas::new(img.w as usize, img.h as usize);
        c.px = img.rgba.chunks_exact(4).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
        crate::write_png(out.join(format!("{name}.png")).to_str().unwrap(), &c).unwrap();
    }
}

/// To be run by hand: print a file into another with the printer Windows has for that.
/// Where Windows looks after which printer is the default, it makes this one that: put yours back after.
#[cfg(windows)]
#[test]
#[ignore = "needs the printer Windows has for PDF files"]
fn by_hand_a_file_is_printed_into_another() {
    let (from, to) = (std::env::var("SWISH_PRINT").expect("SWISH_PRINT says what"), std::env::var("SWISH_PRINT_TO").expect("SWISH_PRINT_TO says where to"));
    let doc = Doc::open(std::fs::read(from).unwrap()).ok().unwrap();
    for f in 0..doc.form().fields.len() {
        doc.write(f, "On paper");
    }
    let job = crate::print::Job { pages: (0..doc.pages.len()).collect(), ..crate::print::tests::job() };
    crate::print::windows::tests::into_file(&job, &mut view::Paper { doc, fonts: Fonts::new() }, &to).unwrap();
}

#[test]
fn a_box_whose_look_says_no_size_gets_both_made() {
    let mut all = form("", &["/FT /Btn /T (a) /Rect [10 10 60 60] /MK << /BG [1 0 0] >> /AS /Off /AP << /N << /on 7 0 R /Off /Off >> >>".into()]);
    all.push(stream("", b"0 0 50 50 re f"));
    let doc = open(&all);
    assert!(count(&doc, [10, 10, 60, 60], |c| c == RED) > 30_000);
    assert!(doc.tick(0));
    let (_, again) = filled_again(&doc, b"");
    let looks = again.file.at(&again.form().widgets[0].dict, "AP");
    let looks = again.file.at(looks.dict().unwrap(), "N");
    for state in ["on", "Off"] {
        let look = again.file.at(looks.dict().unwrap(), state);
        assert_eq!(again.file.at(&look.stream().unwrap().dict, "BBox").nums(), [0.0, 0.0, 50.0, 50.0], "{state}");
    }
}

#[test]
fn a_form_that_only_another_program_can_show_says_so() {
    // XFA forms whose pages are made by the program: marked so in the catalogue (7.7.2) or in the form's
    // own settings, or with pages that hold nothing.
    let settings = |says: &str| stream("", format!("<config><acrobat><acrobat7><dynamicRender>{says}</dynamicRender></acrobat7></acrobat></config>").as_bytes());
    let file = |catalogue: &str, content: &str, xfa: &str, says: &str| {
        let mut all = form(xfa, &[]);
        all[0] = o(&format!("<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R {catalogue} >>"));
        all[3] = stream("", content.as_bytes());
        all.push(settings(says));
        all
    };
    const WAIT: &str = "BT /Helv 12 Tf 10 100 Td (Please wait...) Tj ET";
    const BOTH: &str = "/XFA [(config) 6 0 R]";
    for all in [file("/NeedsRendering true", WAIT, BOTH, "forbidden"), file("", WAIT, BOTH, " required "), file("", WAIT, "/XFA 6 0 R", "required"), file("", " ", BOTH, "forbidden")] {
        assert!(open(&all).foreign());
        let r = crate::net::Resource { bytes: build(&all), content_type: "application/pdf".into(), url: url::Url::parse("https://example.test/form.pdf").unwrap(), status: 200, headers: Vec::new() };
        let html = with_fonts(|f| view::page(&r, f));
        assert!(html.contains("This form needs another program") && html.contains("download=\"form.pdf\"") && !html.contains("<canvas"), "{html}");
    }
    // Pages that are there are shown, and so is a form that has fields of the other kind too, or only those.
    for all in [file("", WAIT, BOTH, "forbidden"), file("", WAIT, "", "required"), file("/NeedsRendering true", " ", "", "required"), file("", WAIT, "/XFA [(config) 99 0 R]", "required"), file("", WAIT, "/XFA [(config)]", "required")] {
        assert!(!open(&all).foreign());
    }
    let mut all = form("/XFA 14 0 R", &each());
    all.push(settings("required"));
    assert_eq!(all.len(), 14);
    assert!(!open(&all).foreign());
}
