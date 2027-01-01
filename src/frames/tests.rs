//! What is checked here was done the same way in Chrome first, whose answers these are.

use crate::apart::tests::{html, serve};
use crate::dom::NodeId;
use crate::font::Fonts;
use crate::interact::tests::Hands;
use crate::interact::{CTRL, SHIFT};
use crate::net::Net;
use crate::page::Page;
use url::Url;

/// A page from a server.
pub(crate) fn live(url: &Url) -> Hands {
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let page = Page::load_live(url, &mut net, &mut fonts, 800.0, 600.0);
    let mut h = Hands { net, fonts, page };
    pass(&mut h);
    h
}

/// Let what scripts and frames asked for be done, and the window follow.
pub(crate) fn pass(h: &mut Hands) {
    for _ in 0..6 {
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        let scroll = h.page.pending_scroll.take().unwrap_or(h.page.view.0);
        h.page.pump(&mut h.net, &mut h.fonts, scroll, 800.0, 600.0);
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
}

const OUTER: &str = "<!DOCTYPE html><body style='margin:0;height:2000px'><input id=a style='display:block;height:20px;border:0;padding:0'><iframe id=f src='/inner' width=200 height=100 style='border:0;display:block'></iframe><input id=b style='display:block'>
<script>var log=[];const L=(w,n)=>{for(const k of['focus','blur'])w.addEventListener(k,e=>log.push(n+k[0]+':'+(e.target===w?'win':e.target.id||e.target.localName)),true);w.addEventListener('keydown',e=>log.push(n+'key:'+e.key+'@'+(e.target.id||e.target.localName)+(e.view===w)));w.addEventListener('scroll',e=>log.push(n+'scroll:'+(e.target===w.document?'doc':e.target.id)))};L(window,'P ');
var f=document.getElementById('f');f.onload=()=>L(f.contentWindow,'F ');
function st(){const w=f.contentWindow,d=w.document;const r=[document.activeElement.id||document.activeElement.localName,d.activeElement&&(d.activeElement.id||d.activeElement.localName),d.hasFocus(),scrollY,w.scrollY,log.join(' ')].join(' | ');log=[];return r}</script>";
const INNER: &str = "<!DOCTYPE html><body style='margin:0'><input id=x style='display:block;height:20px;width:100px;border:0;padding:0'><a href='#deep' id=l style='display:block;height:20px'>deep</a><div style='height:460px'>t</div><input id=y style='display:block;height:20px;border:0;padding:0'><div id=deep style='height:20px'>deep</div><div style='height:280px'></div>";

/// A page with a frame of its own origin, of 200 by 100 and 20 down, whose document is 820 high.
fn pair() -> Hands {
    live(&serve(|_, path| html("", if path.starts_with("/inner") { INNER } else { OUTER })))
}

fn inner(h: &Hands, id: &str) -> NodeId {
    let doc = *h.page.dom.frames.keys().next().unwrap();
    h.page.dom.all_under(doc).into_iter().find(|&n| h.page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap()
}

fn st(h: &mut Hands) -> String {
    pass(h);
    h.eval("st()")
}

fn wheel(h: &mut Hands, y: f32, by: f32) -> bool {
    h.page.wheel(&mut h.net, &mut h.fonts, 100.0, y, by)
}

#[test]
fn the_focus_goes_into_a_frame_and_out_of_it_again() {
    let mut h = pair();
    assert_eq!(st(&mut h), "body | body | false | 0 | 0 | ");
    h.press(50.0, 30.0, 1);
    assert_eq!(st(&mut h), "f | x | true | 0 | 0 | P b:win F f:win F f:x");
    h.type_in("hi");
    assert_eq!(st(&mut h), "f | x | true | 0 | 0 | F key:h@xtrue F key:i@xtrue");
    assert_eq!(h.eval("f.contentDocument.getElementById('x').value+f.contentDocument.activeElement.selectionStart"), "hi2");
    h.key("Tab", 0);
    assert_eq!(st(&mut h), "f | l | true | 0 | 0 | F key:Tab@xtrue F b:x F f:l");
    // What is further down in the frame is scrolled to there.
    h.key("Tab", 0);
    let s = st(&mut h);
    assert!(s.starts_with("f | y | true | 0 | 4"), "{s}");
    assert!(s.ends_with("F key:Tab@ltrue F b:l F f:y F scroll:doc"), "{s}");
    h.key("Tab", 0);
    let s = st(&mut h);
    assert!(s.starts_with("b | body | false | 0 | ") && s.ends_with("F key:Tab@ytrue F b:y F b:win P f:win P f:b"), "{s}");
    h.key("Tab", SHIFT);
    assert!(st(&mut h).starts_with("f | y | true"));
    h.keys(&["Tab", "Tab"]);
    assert!(st(&mut h).starts_with("a | body | false"));
    h.key("Tab", 0);
    assert!(st(&mut h).starts_with("f | x | true"));
    h.key("Tab", SHIFT);
    assert!(st(&mut h).starts_with("a | body | false"));
}

#[test]
fn scripts_move_the_focus_between_a_page_and_its_frame() {
    let mut h = pair();
    h.eval("f.contentDocument.getElementById('y').focus()");
    let s = st(&mut h);
    assert!(s.starts_with("f | y | true | 0 | 4") && s.ends_with("P b:win F f:win F f:y F scroll:doc"), "{s}");
    for (code, want) in [
        ("a.focus()", "a | body | false | F b:y F b:win P f:win P f:a"),
        ("f.focus()", "f | body | true | P b:a P b:win F f:win P f:f"),
        ("f.contentWindow.focus()", "f | body | true | "),
        ("f.blur()", "body | body | false | F b:win P f:win"),
        ("f.contentDocument.getElementById('x').focus()", "f | x | true | P b:win F f:win F f:x"),
        ("f.contentDocument.activeElement.blur()", "f | body | true | F b:x"),
        ("window.focus()", "body | body | false | F b:win P f:win"),
    ] {
        h.eval(code);
        let s = st(&mut h);
        let parts: Vec<&str> = s.split(" | ").collect();
        assert_eq!([&parts[..3], &[&parts[5].replace(" F scroll:doc", "").replace("F scroll:doc", "")]].concat().join(" | "), want, "{code}");
    }
    // What is gone has no focus any more.
    h.eval("f.contentDocument.getElementById('x').focus()");
    h.eval("f.remove()");
    assert_eq!(h.eval("document.activeElement.localName"), "body");
    h.type_in("z");
    assert_eq!(h.eval("log.pop()"), "P key:z@bodytrue");
}

#[test]
fn the_wheel_scrolls_a_frame_and_then_what_is_around_it() {
    let mut h = pair();
    assert!(wheel(&mut h, 60.0, 100.0));
    assert_eq!(st(&mut h), "body | body | false | 0 | 100 | F scroll:doc");
    assert!(wheel(&mut h, 60.0, 2000.0));
    assert_eq!(st(&mut h), "body | body | false | 0 | 720 | F scroll:doc");
    // At its end it is for the window.
    assert!(!wheel(&mut h, 60.0, 100.0));
    assert!(wheel(&mut h, 60.0, -700.0));
    assert!(!wheel(&mut h, 300.0, -700.0));
    assert_eq!(st(&mut h), "body | body | false | 0 | 20 | F scroll:doc");
    // What is under the pointer is what shows there now.
    h.press(50.0, 50.0, 1);
    assert_eq!(h.eval("f.contentWindow.scrollY + f.contentDocument.activeElement.localName"), "20body");
    h.press(50.0, 25.0, 1);
    pass(&mut h);
    assert_eq!(h.eval("f.contentWindow.scrollY + f.contentWindow.location.hash"), "520#deep");
}

#[test]
fn keys_scroll_the_frame_that_has_them_and_then_the_page() {
    let mut h = pair();
    h.press(150.0, 90.0, 1);
    assert_eq!(st(&mut h), "f | body | true | 0 | 0 | P b:win F f:win");
    for (key, want) in [("PageDown", 90), ("ArrowDown", 130), ("End", 720), ("ArrowUp", 680), ("Home", 0)] {
        assert!(h.key(key, 0), "{key}");
        assert_eq!(st(&mut h), format!("f | body | true | 0 | {want} | F key:{key}@bodytrue F scroll:doc"));
    }
    // It can go no further: the window does.
    assert!(!h.key("Home", 0));
    assert!(!h.key("q", 0));
}

#[test]
fn a_frame_has_a_bar_that_can_be_pressed_and_dragged() {
    let mut h = pair();
    let size = |h: &mut Hands| h.eval("f.contentWindow.scrollY").parse::<i32>().unwrap();
    // 100 of 820 is less than the least a handle is long.
    h.press(195.0, 100.0, 1);
    pass(&mut h);
    assert_eq!(size(&mut h), 90);
    h.press(195.0, 21.0, 1);
    pass(&mut h);
    assert_eq!(size(&mut h), 0);
    h.page.pointer_down(&mut h.net, &mut h.fonts, 195.0, 25.0, 1);
    h.page.pointer_move(&mut h.net, &mut h.fonts, 195.0, 65.0);
    pass(&mut h);
    assert_eq!(size(&mut h), 360, "half way");
    h.page.pointer_move(&mut h.net, &mut h.fonts, 195.0, 400.0);
    h.page.pointer_up(&mut h.net, &mut h.fonts, 195.0, 400.0, 1);
    pass(&mut h);
    assert_eq!(size(&mut h), 720);
    // It is drawn where it is.
    let mut c = crate::paint::Canvas::new(800, 600);
    h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
    let at = |c: &crate::paint::Canvas, x: usize, y: usize| c.px[y * 800 + x] & 0xFF_FFFF;
    assert_eq!(at(&c, 195, 30), 0xFF_FFFF);
    assert_ne!(at(&c, 195, 110), 0xFF_FFFF);
    // Not where the document or the frame says that it is not to be scrolled.
    for code in ["f.contentDocument.body.style.overflow='hidden'", "f.contentDocument.body.style.overflow='';f.scrolling='no'"] {
        h.eval("f.contentWindow.scrollTo(0, 50)");
        h.eval(code);
        pass(&mut h);
        assert!(!wheel(&mut h, 60.0, 100.0), "{code}");
        assert_eq!(size(&mut h), 50, "but scripts can");
    }
}

#[test]
fn scripts_scroll_the_documents_in_frames() {
    let mut h = pair();
    h.eval("f.contentWindow.scrollTo(0, 9999)");
    assert_eq!(st(&mut h), "body | body | false | 0 | 720 | F scroll:doc");
    assert_eq!(h.eval("(()=>{const w=f.contentWindow,d=w.document,r=d.documentElement;return [w.innerHeight,w.innerWidth,r.clientHeight,r.clientWidth,r.scrollHeight,r.scrollTop,w.pageYOffset,d.scrollingElement===r,d.getElementById('deep').getBoundingClientRect().top]})()+''"), "100,200,100,200,820,720,720,true,-200");
    h.eval("f.contentWindow.scrollBy({top:-20});f.contentDocument.documentElement.scrollTop-=50");
    assert_eq!(h.eval("f.contentWindow.scrollY+f.contentDocument.elementFromPoint(5,5).localName"), "650div");
    // Into view: in the frame, and the frame in the page.
    h.eval("f.contentWindow.scrollTo(0,0);f.style.marginTop='900px';f.contentDocument.getElementById('deep').scrollIntoView()");
    assert!(st(&mut h).starts_with("body | body | false | 920 | 520"));
    h.eval("f.contentDocument.getElementById('x').scrollIntoView({block:'nearest'})");
    assert!(st(&mut h).starts_with("body | body | false | 920 | 0"));
    // The fragment of an address, from a script and as the frame is loaded.
    h.eval("f.style.marginTop='';scrollTo(0,0);f.contentWindow.location.hash='deep'");
    assert!(st(&mut h).starts_with("body | body | false | 20 | 520"));
    assert_eq!(h.eval("f.contentDocument.querySelector(':target').id"), "deep");
    h.eval("scrollTo(0,0);f.src='/inner#deep'");
    for _ in 0..50 {
        pass(&mut h);
        if h.eval("f.contentWindow.scrollY") == "520" {
            break;
        }
    }
    assert_eq!(h.eval("[scrollY,f.contentWindow.scrollY]+''"), "0,520");
    // One that is gone is scrolled nowhere, and one that is made smaller hears of it.
    h.eval("var w=f.contentWindow;w.onresize=()=>log.push('resized '+w.innerHeight);f.height=60");
    pass(&mut h);
    assert_eq!(h.eval("log.filter(l=>/resized/.test(l))+''"), "resized 60");
    h.eval("f.remove();w.scrollTo(0,10)");
    assert_eq!(h.eval("w.scrollY"), "0");
}

#[test]
fn a_page_drawn_once_shows_its_frames_scrolled() {
    let url = serve(|_, path| html("", if path == "/in" { "<!DOCTYPE html><body style='margin:0'><div style='height:300px;background:#ff0000'></div><div id=d style='height:300px;background:#00ff00'></div>" } else { "<!DOCTYPE html><body style='margin:0'><iframe src='/in#d' width=200 height=100 style='border:0;display:block'></iframe>" }));
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let mut page = Page::load(&url, &mut net, &mut fonts, 800.0, 600.0);
    let mut c = crate::paint::Canvas::new(800, 600);
    page.paint(&mut c, &mut fonts, 0.0, 0.0);
    assert_eq!(c.px[50 * 800 + 50] & 0xFF_FFFF, 0x00_FF00);
}

const FORM: &str = "<!DOCTYPE html><style>input:focus{outline:0;background:#00ff00}a:hover{color:#ff0000}</style><body style='margin:0'><div style='height:120px'></div><input id=x value='one two' style='display:block;height:20px;width:100px;border:0;padding:0'>\
    <textarea id=t style='display:block;height:60px;width:100px;border:0;padding:0'>ab\ncd</textarea><select id=s style='display:block;height:20px'><option>One<option>Two</select><input type=range id=r style='display:block;width:116px;height:16px;margin:0'>\
    <label for=c id=lab style='display:block;height:20px'>label</label><input type=checkbox id=c><input type=radio name=g id=g1 checked><input type=radio name=g id=g2><p id=p>some words here</p>";

fn form() -> Hands {
    let mut h = live(&serve(|_, path| html("", if path == "/in" { FORM } else { "<!DOCTYPE html><body style='margin:0'><div style='height:30px'></div><iframe id=f src='/in' width=200 height=100 style='border:0;display:block'></iframe><label for=c>other</label><input type=radio name=g id=own checked><script>var f=document.getElementById('f'),got=i=>f.contentDocument.getElementById(i);</script>" })));
    // What was 120 down in the frame is at its top now, and 30 down in the page.
    h.eval("f.contentWindow.scrollTo(0,120)");
    pass(&mut h);
    h
}

#[test]
fn fields_in_a_scrolled_frame_are_typed_into_where_they_show() {
    let mut h = form();
    h.press(1.0, 40.0, 1);
    assert_eq!(h.page.dom.ui.focus, Some(inner(&h, "x")));
    assert_eq!(h.span(), (0, 0));
    h.press(95.0, 40.0, 1);
    assert_eq!(h.span(), (7, 7));
    h.press(5.0, 40.0, 2);
    assert_eq!(h.span(), (0, 3));
    h.type_in("1");
    assert_eq!(h.eval("got('x').value"), "1 two");
    h.key("z", CTRL);
    assert_eq!(h.eval("got('x').value"), "one two");
    // Dragging selects, and what is selected is cut and pasted.
    h.page.pointer_down(&mut h.net, &mut h.fonts, 1.0, 40.0, 1);
    h.page.pointer_move(&mut h.net, &mut h.fonts, 98.0, 40.0);
    h.page.pointer_up(&mut h.net, &mut h.fonts, 98.0, 40.0, 1);
    assert_eq!(h.span(), (0, 7));
    assert_eq!(h.eval("got('x').selectionStart+','+got('x').selectionEnd"), "0,7");
    h.key("x", CTRL);
    assert_eq!((h.eval("got('x').value"), h.page.input.clip.as_str()), (String::new(), "one two"));
    h.press(1.0, 52.0, 1);
    assert_eq!(h.page.dom.ui.focus, Some(inner(&h, "t")));
    assert_eq!(h.span(), (0, 0));
    h.key("ArrowDown", 0);
    assert_eq!(h.span(), (3, 3));
    h.key("End", 0);
    h.type_in("e");
    assert_eq!(h.eval("got('t').value"), "ab\ncde");
    // The caret is drawn in the frame.
    pass(&mut h);
    let mut c = crate::paint::Canvas::new(800, 600);
    h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
    let caret = crate::caret::take(&c).map(|c| (c.x, c.y));
    assert!(caret.is_some_and(|c| (50..110).contains(&c.1) && c.0 < 60), "{caret:?}");

}

#[test]
fn the_controls_in_a_frame_work_where_they_show() {
    let mut h = form();
    // The list opens under its control, in the page.
    h.press(10.0, 120.0, 1);
    assert!(h.page.input.popup.is_some());
    h.press(10.0, 132.0 + 30.0, 1);
    assert_eq!(h.eval("got('s').value"), "Two");
    h.eval("f.contentWindow.scrollTo(0,220)");
    pass(&mut h);
    // A slider of 116, whose thumb has 100 to go.
    h.page.pointer_down(&mut h.net, &mut h.fonts, 33.0, 38.0, 1);
    assert_eq!(h.eval("got('r').value"), "25");
    h.page.pointer_move(&mut h.net, &mut h.fonts, 83.0, 38.0);
    h.page.pointer_up(&mut h.net, &mut h.fonts, 83.0, 38.0, 1);
    assert_eq!(h.eval("got('r').value"), "75");
    // Names and numbers are of one document, not of the other.
    h.press(10.0, 56.0, 1);
    assert_eq!(h.eval("got('c').checked"), "true");
    h.eval("got('g1').focus()");
    h.key("ArrowDown", 0);
    assert_eq!(h.eval("[got('g1').checked,got('g2').checked,own.checked]+''"), "false,true,true");
}

#[test]
fn a_field_in_a_frame_looks_as_it_does_with_the_focus() {
    let mut h = form();
    let colour = |h: &mut Hands| {
        let mut c = crate::paint::Canvas::new(800, 600);
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
        c.px[32 * 800 + 98] & 0xFF_FFFF
    };
    assert_ne!(colour(&mut h), 0x00_FF00);
    h.press(5.0, 40.0, 1);
    assert_eq!(colour(&mut h), 0x00_FF00);
    h.key("Tab", 0);
    assert_ne!(colour(&mut h), 0x00_FF00);
}

#[test]
fn words_in_a_frame_are_selected_past_its_edge() {
    let mut h = form();
    h.eval("f.contentWindow.scrollTo(0,0);got('p').style.marginTop='500px'");
    h.eval("f.contentWindow.scrollTo(0,9999)");
    pass(&mut h);
    let y = h.eval("got('p').getBoundingClientRect().top+35").parse::<f32>().unwrap();
    h.page.pointer_down(&mut h.net, &mut h.fonts, 1.0, y, 1);
    h.page.pointer_move(&mut h.net, &mut h.fonts, 60.0, 5.0);
    let at = h.eval("f.contentWindow.scrollY").parse::<f32>().unwrap();
    assert!(h.page.pick_scroll(&mut h.net, &mut h.fonts));
    assert!(h.eval("f.contentWindow.scrollY").parse::<f32>().unwrap() < at);
    h.page.pointer_up(&mut h.net, &mut h.fonts, 60.0, 5.0, 1);
    h.key("a", CTRL);
    assert!(h.eval("f.contentWindow.getSelection()+''").contains("some words here"));
    assert_eq!(h.eval("getSelection()+''"), "");
}

#[test]
fn what_is_seen_of_a_frame_is_what_observers_in_it_are_told() {
    let url = serve(|_, path| html("", if path == "/in" {
        "<!DOCTYPE html><body style='margin:0'><div id=one style='height:100px'></div><div id=two style='height:100px'></div><script>var at={};new IntersectionObserver(l=>{for(const e of l)at[e.target.id]=e.isIntersecting},{threshold:0.5}).observe(one);const o=new IntersectionObserver(l=>{for(const e of l)at[e.target.id]=e.isIntersecting},{threshold:0.5});o.observe(two)</script>"
    } else { "<!DOCTYPE html><body style='margin:0;height:3000px'><div style='height:550px'></div><iframe id=f src='/in' width=200 height=100 style='border:0;display:block'></iframe><script>var f=document.getElementById('f'),said=()=>JSON.stringify(f.contentWindow.at)</script>" }));
    let mut h = live(&url);
    let until = |h: &mut Hands, want: &str| {
        for _ in 0..30 {
            pass(h);
            if h.eval("said()") == want {
                return;
            }
        }
        assert_eq!(h.eval("said()"), want);
    };
    until(&mut h, "{\"one\":true,\"two\":false}");
    h.eval("f.contentWindow.scrollTo(0,100)");
    until(&mut h, "{\"one\":false,\"two\":true}");
    h.eval("scrollTo(0,800)");
    until(&mut h, "{\"one\":false,\"two\":false}");
}

#[test]
fn pages_of_other_origins_get_the_focus_by_the_tab_key_and_give_it_back() {
    let far = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0'><input id=one><input id=two><script>const say=x=>parent.postMessage(x+' '+document.hasFocus()+' '+(document.activeElement.id||document.activeElement.localName),'*');for(const k of['focus','blur'])addEventListener(k,e=>{if(e.target===window)say(k)});addEventListener('focusin',e=>say('in'));say('there')</script>"));
    let url = serve(move |_, _| html("", &format!("<!DOCTYPE html><body style='margin:0'><input id=a><iframe id=f src='{}' width=200 height=100></iframe><input id=b><script>var heard=[],log=[];onmessage=e=>heard.push(e.data);for(const k of['focus','blur'])addEventListener(k,()=>log.push(k))</script>", far.as_str().replace("127.0.0.1", "localhost"))));
    let mut h = live(&url);
    let until = |h: &mut Hands, want: &str| {
        for _ in 0..400 {
            pass(h);
            crate::apart::tests::pass_on(h);
            if h.eval("heard+''") == want {
                h.eval("heard=[]");
                return;
            }
        }
        assert_eq!(h.eval("heard+''"), want);
    };
    until(&mut h, "there false body");
    h.keys(&["Tab", "Tab"]);
    until(&mut h, "focus true body,in true one");
    assert_eq!(h.eval("document.activeElement.id+log"), "fblur");
    h.key("Tab", 0);
    until(&mut h, "in true two");
    h.key("Tab", 0);
    until(&mut h, "blur false body");
    assert_eq!(h.eval("document.activeElement.id+log"), "bblur,focus");
    h.key("Tab", SHIFT);
    until(&mut h, "focus true body,in true two");
    h.key("Tab", SHIFT);
    until(&mut h, "in true one");
    h.key("Tab", SHIFT);
    until(&mut h, "blur false body");
    assert_eq!(h.eval("document.activeElement.id"), "a");
}
