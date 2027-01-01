use super::*;
use crate::interact::tests::Hands;

/// Scripts write down all they hear of the pointer and of the menu.
const TELL: &str = "<script>const heard = []; const at = n => n.id || n.nodeName;\
    for (const k of ['pointerdown','mousedown','pointerup','mouseup','click','auxclick','contextmenu']) addEventListener(k, e => heard.push([k, at(e.target), e.button, e.buttons].join(' ')), true);</script>";

fn page(body: &str) -> Hands {
    Hands::of(&format!("<!DOCTYPE html><body style='margin:0'>{TELL}{body}"), true)
}

fn heard(h: &mut Hands) -> String {
    h.eval("heard.splice(0).join(', ')")
}

fn turn(h: &mut Hands, x: f32, y: f32, down: bool, mods: u32, ask: Option<u64>) -> Option<Spot> {
    h.page.other_button(&mut h.net, &mut h.fonts, &Turn { x, y, down, mods, ask })
}

/// Press the other button and let it go, as the window tells of it on Windows.
fn press(h: &mut Hands, x: f32, y: f32, mods: u32) -> Option<Spot> {
    assert_eq!(turn(h, x, y, true, mods, None), None);
    turn(h, x, y, false, mods, Some(7))
}

fn on(h: &mut Hands, id: &str) -> Option<Spot> {
    let (x, y) = h.middle(id);
    press(h, x, y, 0)
}

fn menu_key(h: &mut Hands) -> Option<Spot> {
    h.page.menu_key(&mut h.net, &mut h.fonts, "F10", SHIFT, true, 9)
}

#[test]
fn the_page_hears_of_the_other_button_and_then_of_the_menu() {
    let mut h = page("<p id=p style='height:40px;margin:0'>text</p><script>let last; addEventListener('contextmenu', e => last = e)</script>");
    let spot = press(&mut h, 20.0, 10.0, 0).unwrap();
    assert_eq!(spot.id, 7);
    assert_eq!(heard(&mut h), "pointerdown p 2 2, mousedown p 2 2, pointerup p 2 0, mouseup p 2 0, auxclick p 2 0, contextmenu p 2 0");
    assert_eq!(
        h.eval("[last.constructor.name, last.isTrusted, last.bubbles, last.cancelable, last.composed, last.detail, last.pointerId, last.pointerType, last.isPrimary, last.pressure, last.which, last.view === window].join()"),
        "PointerEvent,true,true,true,true,0,1,mouse,false,0,3,true"
    );
    assert_eq!(h.eval("[last.clientX, last.clientY, last.pageX, last.pageY].join()"), "20,10,20,10");
    // Where the menu comes as the button goes down, so does the event.
    assert!(turn(&mut h, 20.0, 10.0, true, 0, Some(1)).is_some());
    assert!(turn(&mut h, 20.0, 10.0, false, 0, None).is_none());
    assert_eq!(heard(&mut h), "pointerdown p 2 2, mousedown p 2 2, contextmenu p 2 0, pointerup p 2 0, mouseup p 2 0, auxclick p 2 0");
    // The page is scrolled: the point of the window and that of the document are two.
    let mut h = page("<div style='height:3000px'></div><script>let last; addEventListener('contextmenu', e => last = e)</script>");
    h.page.view.0 = 500.0;
    h.page.pump(&mut h.net, &mut h.fonts, 500.0, 800.0, 600.0);
    press(&mut h, 5.0, 530.0, 0);
    assert_eq!(h.eval("[last.clientY, last.pageY].join()"), "30,530");
}

#[test]
fn a_page_with_a_menu_of_its_own_keeps_the_windows_away() {
    for (what, script) in [
        ("<p id=p oncontextmenu='return false'>x</p>", ""),
        ("<p id=p oncontextmenu='event.preventDefault()'>x</p>", ""),
        ("<p id=p>x</p>", "p.oncontextmenu = () => false"),
        ("<p id=p>x</p>", "p.addEventListener('contextmenu', e => e.preventDefault())"),
        ("<p id=p>x</p>", "document.oncontextmenu = () => false"),
        ("<p id=p>x</p>", "window.oncontextmenu = () => false"),
        ("<p id=p>x</p>", "document.body.setAttribute('oncontextmenu', 'return false')"),
    ] {
        let mut h = page(&format!("{what}<script>{{const p = document.getElementById('p');{script}}}</script>"));
        assert_eq!(on(&mut h, "p"), None, "{what} {script}");
        assert!(heard(&mut h).ends_with("contextmenu p 2 0"));
        assert_eq!(menu_key(&mut h).is_some(), h.eval("document.oncontextmenu === null && window.oncontextmenu === null") == "true", "in the corner there is only the document: {script}");
        heard(&mut h);
        // With Shift the window's menu opens all the same, and the page is not asked.
        let (x, y) = h.middle("p");
        assert!(press(&mut h, x, y, SHIFT).is_some());
        assert!(!heard(&mut h).contains("contextmenu"));
    }
    // That the press was turned down is not that the menu is.
    let mut h = page("<input id=q><script>addEventListener('mousedown', e => e.preventDefault())</script>");
    assert!(on(&mut h, "q").is_some());
    assert_eq!(h.focused(), "");
}

#[test]
fn the_event_is_sent_in_shadow_trees_and_frames() {
    let mut h = page("<div id=host style='height:40px'></div><script>\
        const root = document.getElementById('host').attachShadow({mode:'open'}); root.innerHTML = '<p id=in style=\"margin:0;height:40px\">inside</p>';\
        let inner; root.addEventListener('contextmenu', e => inner = e.target.id);</script>");
    assert!(press(&mut h, 10.0, 10.0, 0).is_some());
    assert_eq!(h.eval("inner"), "in");
    assert!(heard(&mut h).ends_with("contextmenu host 2 0"), "outside it happened to the host");

    let mut h = page("<iframe id=f style='border:0;display:block;margin:50px 0 0 100px;width:300px;height:200px'></iframe>\
        <script>const d = document.getElementById('f').contentDocument; d.open(); d.write(\"<body style='margin:0'><a id=a href='http://site.example/to' style='display:block;height:40px'>link</a><p id=p>text</p>\"); d.close();\
        let got = ''; d.addEventListener('contextmenu', e => { got = [e.target.id || e.target.nodeName, e.clientX, e.clientY].join(); });</script>");
    h.page.pump(&mut h.net, &mut h.fonts, 0.0, 800.0, 600.0);
    let spot = press(&mut h, 110.0, 70.0, 0).unwrap();
    assert_eq!(h.eval("got"), "a,10,20");
    assert_eq!(spot.link.unwrap().as_str(), "http://site.example/to");
    assert!(spot.framed);
    assert_eq!(heard(&mut h), "", "the page around it hears nothing");
    // Below all that is in it, it is still the frame.
    assert!(press(&mut h, 110.0, 240.0, 0).unwrap().framed);
    assert_eq!(h.eval("got"), "HTML,10,190");
    // With the keys, the menu opens where the link of the frame is in the page.
    h.eval("d.getElementById('a').focus()");
    let at = menu_key(&mut h).unwrap().at.unwrap();
    assert!((at.0 - 250.0).abs() < 1.0 && (at.1 - 70.0).abs() < 1.0, "{at:?}");
}

#[test]
fn a_key_opens_the_menu_at_what_is_in_hand() {
    let mut h = page("<p id=p style='margin:0 0 0 40px;font:20px/30px monospace'>words</p><a id=a href=/x style='display:block;width:200px;height:40px'>link</a><input id=q value='some text' style='display:block;height:30px;width:200px'>\
        <div style='height:3000px'></div><script>let last, keys = []; addEventListener('contextmenu', e => last = e); addEventListener('keydown', e => keys.push(e.key + e.keyCode + e.shiftKey));</script>");
    // Nothing is: the corner of what shows.
    let spot = menu_key(&mut h).unwrap();
    assert_eq!((spot.id, spot.at, spot.link), (9, Some((1.0, 1.0)), None));
    assert_eq!(h.eval("[keys, last.button, last.buttons, last.pointerId, last.pointerType === '', last.detail].join()"), "F10121true,0,0,-1,true,0");
    // An element with the focus: its middle, and the event is sent to it.
    h.key("Tab", 0);
    let (x, y) = h.middle("a");
    let spot = menu_key(&mut h).unwrap();
    assert_eq!((spot.at, spot.link.unwrap().path()), (Some((x, y)), "/x"));
    assert_eq!(h.eval("last.target.id + last.clientX"), format!("a{x}"));
    // The caret of a field; and the start of what is selected in it.
    h.key("Tab", 0);
    h.key("End", 0);
    let (r, end) = (h.rect("q"), menu_key(&mut h).unwrap());
    assert!(end.editable.field && !end.editable.picked);
    let end = end.at.unwrap();
    assert!(end.0 > r.0 + 20.0 && end.0 < r.2 && end.1 > r.1 && end.1 < r.3, "{end:?} in {r:?}");
    h.page.command(&mut h.net, &mut h.fonts, Edit::SelectAll);
    let spot = menu_key(&mut h).unwrap();
    assert!(spot.editable.picked && spot.at.unwrap().0 < end.0 - 20.0);
    assert_eq!(spot.text, "some text");
    // What is selected in the text of the page.
    let r = h.rect("p");
    h.press(r.0 + 5.0, (r.1 + r.3) / 2.0, 2);
    let spot = menu_key(&mut h).unwrap();
    assert_eq!((spot.text.as_str(), spot.editable), ("words", Editable { field: false, picked: true }));
    let at = spot.at.unwrap();
    assert!((at.0 - 40.0).abs() < 1.0 && at.1 > r.1 && at.1 < r.3, "{at:?} in {r:?}");
    // A page that turns the key down hears nothing of a menu, and there is none.
    h.eval("last = null; addEventListener('keydown', e => e.preventDefault())");
    assert_eq!(menu_key(&mut h), None);
    assert_eq!(h.eval("String(last)"), "null");
}

#[test]
fn what_is_at_the_place_is_told() {
    let dot = "data:image/gif;base64,R0lGODlhAQABAIAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";
    let mut h = page(&format!("<a id=a href='/x'><img id=i src='{dot}' style='display:block;width:40px;height:40px'></a><picture><source srcset='{dot}#two'><img id=j src='/none' style='display:block;width:40px;height:40px'></picture>\
        <canvas id=c width=40 height=40 style='display:block'></canvas><canvas id=e width=40 height=40 style='display:block'></canvas>\
        <a id=s href='javascript:1' style='display:block;height:20px'>s</a><a id=f href='file:///etc/passwd' style='display:block;height:20px'>f</a>\
        <input id=pw type=password value=secret style='display:block'><input id=r readonly value=fixed style='display:block'><p id=p>plain</p>\
        <script>document.getElementById('c').getContext('2d').fillRect(0, 0, 9, 9)</script>"));
    let s = on(&mut h, "i").unwrap();
    assert_eq!((s.link.map(|u| u.to_string()).as_deref(), s.goes, s.picture.unwrap().as_str(), s.drawn), (Some("http://site.example/x"), true, dot, false));
    // The address is that of the picture chosen, not the one the element names first.
    assert!(on(&mut h, "j").unwrap().picture.unwrap().as_str().ends_with("#two"));
    let s = on(&mut h, "c").unwrap();
    assert_eq!((s.picture, s.drawn), (None, true));
    assert!(!on(&mut h, "e").unwrap().drawn, "nothing was drawn there");
    // What runs in the page, and files of the user's, are not gone to from a page of the web.
    for id in ["s", "f"] {
        let s = on(&mut h, id).unwrap();
        assert!(s.link.is_some() && !s.goes, "{id}");
    }
    // A password is not to be copied, and what is fixed not to be cut.
    on(&mut h, "pw");
    h.page.command(&mut h.net, &mut h.fonts, Edit::SelectAll);
    let s = on(&mut h, "pw").unwrap();
    assert_eq!((s.editable, s.text.as_str()), (Editable { field: true, picked: false }, ""));
    assert!(!on(&mut h, "r").unwrap().editable.field);
    let s = on(&mut h, "p").unwrap();
    assert_eq!(s, Spot { id: 7, ..Spot::default() });
}

#[test]
fn what_is_selected_stays_so_only_under_the_press() {
    let mut h = page("<p id=p style='margin:0;font:20px/30px monospace'>alpha beta</p><p id=o>other</p><input id=q value='some text' style='display:block;font:20px monospace'>");
    let (r, y) = (h.rect("p"), h.middle("p").1);
    h.press(r.0 + 5.0, y, 2);
    let s = press(&mut h, r.0 + 15.0, y, 0).unwrap();
    assert_eq!((s.editable.picked, s.text.as_str()), (true, "alpha"));
    assert!(!on(&mut h, "o").unwrap().editable.picked);
    // The pointer moving on afterwards selects nothing.
    h.page.pointer_move(&mut h.net, &mut h.fonts, r.0 + 90.0, y);
    assert!(!h.page.editable().picked);
    // In a field the caret goes where the press was, unless that is in what is selected.
    let q = h.rect("q");
    assert!(press(&mut h, q.0 + 30.0, (q.1 + q.3) / 2.0, 0).unwrap().editable.field);
    let (a, b) = h.span();
    assert!(a == b && a > 0 && a < 9, "{a} {b}");
    h.page.command(&mut h.net, &mut h.fonts, Edit::SelectAll);
    assert_eq!(press(&mut h, q.0 + 30.0, (q.1 + q.3) / 2.0, 0).unwrap().text, "some text");
}

/// What saving comes to, which is told on another thread.
fn saved(h: &mut Hands, want: Want) -> Result<(String, Vec<u8>), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    h.page.save(&h.net, want, Box::new(move |got| tx.send(got.map(|g| (g.name, g.bytes))).unwrap()));
    rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap()
}

#[test]
fn what_the_menu_was_opened_at_is_got_to_be_saved() {
    let mut h = page("<a id=a download='my table' href='data:text/csv,1%2C2' style='display:block;height:20px'>a</a><a id=b href='data:text/plain,b' style='display:block;height:20px'>b</a><a id=s href='javascript:1' style='display:block;height:20px'>s</a>\
        <canvas id=c width=4 height=4 style='display:block'></canvas><img id=i src='data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>' style='display:block;width:20px;height:20px'><p id=p>text</p>\
        <script>document.getElementById('c').getContext('2d').fillRect(0, 0, 9, 9)</script>");
    on(&mut h, "a");
    assert_eq!(saved(&mut h, Want::Link).unwrap(), ("my table.csv".to_string(), b"1,2".to_vec()));
    on(&mut h, "b");
    assert_eq!(saved(&mut h, Want::Link).unwrap().1, b"b");
    on(&mut h, "s");
    assert!(saved(&mut h, Want::Link).is_err());
    // A picture is saved as it came, and one that was drawn as what it shows.
    on(&mut h, "i");
    assert!(saved(&mut h, Want::Picture).unwrap().1.starts_with(b"<svg "));
    on(&mut h, "c");
    let (name, png) = saved(&mut h, Want::Picture).unwrap();
    assert!(name.ends_with(".png") && png.starts_with(b"\x89PNG"));
    on(&mut h, "p");
    assert!(saved(&mut h, Want::Picture).is_err() && saved(&mut h, Want::Link).is_err());
    // What a form was answered with is not asked for again: the page is written as it stands.
    h.page.posted = true;
    let (name, html) = saved(&mut h, Want::Page).unwrap();
    let html = String::from_utf8(html).unwrap();
    assert!(name == "page.html" && html.starts_with("<!DOCTYPE html>") && html.contains("<p id=\"p\">text</p>"), "{name}: {html}");
}
