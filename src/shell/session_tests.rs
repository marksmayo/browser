// Tests of bringing windows and tabs back: after a crash, by choice, and from what was closed.
// They are part of `shell::tests` (see the end of shell.rs), as those of the places are.

use crate::places::session as files;
use crate::trail::Move;

const LONG: &str = "<!DOCTYPE html><title>Long</title><body style='margin:0'>\
    <input id=word name=word style='display:block;height:30px;width:200px;box-sizing:border-box'>\
    <input type=password name=key value='' style='display:block;height:30px;width:200px;box-sizing:border-box'>\
    <button style='display:block;height:30px;width:200px' onclick=\"history.pushState({n:7,d:['x']},'','#seven')\">seven</button>\
    <div style='height:3000px'></div><p>end</p>\
    <script>onpopstate = e => document.title = 'popped ' + JSON.stringify(e.state); if (history.state) document.title = 'state ' + JSON.stringify(history.state)</script>";

/// A window whose tabs are written down, as soon as they change.
fn kept(url: Url) -> App {
    let mut app = window(url);
    app.session_prepare(None);
    assert!(!app.session_begin());
    app.session_hurry();
    app
}

/// The browser started again, with what its starter had to say.
fn started(asked: Option<&str>) -> App {
    let mut app = new_app(Url::parse("about:blank").unwrap(), (900, 600), std::sync::Arc::new(|| {}), true);
    app.canvas = Canvas::new(900, 600 + (menu::BAR_H + TABS_H + TOOL_H) as usize);
    app.session_prepare(asked);
    if !app.session_begin() {
        app.load(Url::parse("about:blank").unwrap(), true);
    }
    arrive(&mut app);
    app.session_hurry();
    app
}

/// See that the window is written down as it is now, and then have it end as in a crash: with nothing said.
fn crash(mut app: App) {
    app.session_tick();
    app.session_tick();
    drop(app);
}

fn open_files() -> Vec<files::Left> {
    files::left(&places::test_dir())
}

/// Wait for the question, as the window does.
fn asked(app: &mut App) {
    let begun = Instant::now();
    while !app.session_asks() {
        app.session_tick();
        assert!(begun.elapsed() < Duration::from_secs(20), "nobody was asked");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn after_a_crash_the_tabs_come_back_as_they_were_if_the_user_says_so() {
    let first = site("crash", &[("a.html", A), ("b.html", B), ("long.html", LONG)]);
    let long = first.join("long.html").unwrap();
    let mut app = kept(first.clone());
    app.load(long.clone(), true);
    arrive(&mut app);
    // Something typed, a word and a secret; then a state of the page's own, and some way down.
    for y in [15.0, 45.0] {
        over(&mut app, 50.0, y);
        click(&mut app, MouseButton::Left);
        typed(&mut app, "hello");
    }
    over(&mut app, 50.0, 75.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the place the page made", |a| a.tabs[0].history.len() == 3);
    until(&mut app, "what was typed", |a| a.session_form(0).len() == 1);
    app.scroll_by(700.0);
    app.zoom(1);
    // A second tab, in front.
    app.new_tab();
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    crash(app);
    let text = std::fs::read_dir(places::test_dir().join("windows")).unwrap().flatten().find(|f| f.path().extension().is_some_and(|e| e == "json")).map(|f| std::fs::read_to_string(f.path()).unwrap()).unwrap();
    assert!(text.contains("[\"text word 0\",\"hello\"]") && !text.contains("key"), "{text}");

    // Started again, the browser opens as it does, and asks.
    let mut app = started(None);
    assert!(app.tabs.len() == 1 && app.tabs[0].url.as_ref().unwrap().as_str() == "about:blank");
    asked(&mut app);
    let [panel, yes, _] = app.session_rects();
    assert_eq!(seen(&mut app, panel.0 + 60.0, panel.3 - 8.0), Color::WHITE);
    assert_eq!(seen(&mut app, yes.0 + 8.0, yes.1 + 16.0), INK);
    point(&mut app, (yes.0 + yes.2) / 2.0, (yes.1 + yes.3) / 2.0);
    assert_eq!(seen(&mut app, yes.0 + 8.0, yes.1 + 16.0), INK_HOVER);
    click(&mut app, MouseButton::Left);
    assert!(!app.session_asks());
    assert_eq!((app.tabs.len(), app.active), (2, 1));
    // The tab in front is loaded; the other has its name, and no page until it is looked at.
    arrive(&mut app);
    assert_eq!(title(&app), "B");
    assert!(app.tabs[0].frame.is_none() && app.tabs[0].loading.is_none());
    assert!(app.tabs[0].title == "Long" && app.tabs[0].url.as_ref().unwrap().fragment() == Some("seven"));
    app.switch_tab(0);
    arrive(&mut app);
    assert_eq!(title(&app), "state {\"n\":7,\"d\":[\"x\"]}");
    assert!((app.tabs[0].zoom - 1.1).abs() < 0.001);
    until(&mut app, "the page where it was", |a| (a.tabs[0].scroll - 700.0).abs() < 1.0);
    assert_eq!((app.tabs[0].history.len(), app.tabs[0].hist_pos), (3, 2));
    assert_eq!(app.tabs[0].history[0], first);
    // Further back is the same page without the state, with what was typed there.
    key(&mut app, "Alt+ArrowLeft");
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[0].hist_pos), ("Long", 1));
    until(&mut app, "the page at its top", |a| a.tabs[0].scroll == 0.0);
    // The window goes on in the file of the one it took over, so that nothing is asked twice.
    assert!(open_files().is_empty());
    crash(app);
    assert_eq!(open_files().iter().map(|l| l.tabs).collect::<Vec<_>>(), [2]);

    // Said no to, the window is among those closed lately.
    let mut app = started(None);
    asked(&mut app);
    key(&mut app, "Escape");
    assert!(!app.session_asks());
    key(&mut app, "Alt+s");
    assert!(app.sub_open(Act::Closed, true));
    assert_eq!(labels(&app, 0), ["Window of 2 tabs: Long"]);
    key(&mut app, "Escape");
    key(&mut app, "Escape");
    app.places_end();
    assert!(open_files().is_empty());
    let mut app = started(None);
    app.session_settle();
    app.session_tick();
    assert!(!app.session_asks());
}

#[test]
fn a_window_in_use_keeps_its_tabs_when_others_are_brought_back() {
    let first = site("others", &[("a.html", A), ("b.html", B)]);
    crash(kept(first.clone()));
    let name = open_files()[0].name.clone();
    let mut app = kept(first.join("b.html").unwrap());
    // A second one that was started meanwhile asks as well.
    let mut second = started(None);
    asked(&mut app);
    asked(&mut second);
    // The cross is for closing it, the rest of it does nothing, and elsewhere the page has the pointer.
    let [panel, _, no] = app.session_rects();
    point(&mut app, panel.0 + 10.0, panel.1 + 10.0);
    click(&mut app, MouseButton::Left);
    assert!(app.session_asks() && app.hover == Hit::None);
    point(&mut app, (no.0 + no.2) / 2.0, (no.1 + no.3) / 2.0);
    seen(&mut app, 0.0, 0.0);
    over(&mut app, 50.0, 400.0);
    assert_eq!(app.hover, Hit::Page);
    // Ctrl+Shift+T says yes too: this window has a page, so the other gets one of its own.
    key(&mut app, "Ctrl+Shift+t");
    assert_eq!(app.places.spawned, [format!("reopen {name}")]);
    assert_eq!(app.tabs.len(), 1);
    let again = started(Some(&name));
    assert_eq!(title(&again), "A");
    // Too late for the other: there is nothing left to bring back.
    key(&mut second, "Ctrl+Shift+t");
    assert!(second.tabs.len() == 1 && second.places.spawned.is_empty() && title(&second) != "A");
}

#[test]
fn by_choice_the_browser_goes_on_where_it_was() {
    let first = site("continue", &[("a.html", A), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = kept(first.clone());
    app.load(second.clone(), true);
    arrive(&mut app);
    app.places_end();
    // Not unless the user would have it so.
    assert_eq!(started(None).tabs[0].history.len(), 1);
    let at = files::closed(&places::test_dir())[0].at;
    assert!(files::take_closed(&places::test_dir(), at).is_some());
    let mut app = started(None);
    assert!(!app.state().continues);
    assert!(!app.run(Act::Continue));
    assert!(app.state().continues && app.notice.is_some());
    assert_ne!(Act::Continue.label(&app.state()), Act::Continue.label(&menu::State::default()));
    app.load(first.clone(), true);
    arrive(&mut app);
    app.places_end();
    drop(app);
    let mut app = started(None);
    assert_eq!((title(&app), app.tabs.len()), ("A", 1));
    // A new window does not do the same, nor a second start while this one is open.
    assert!(started(Some("none")).tabs[0].history.iter().all(|u| u.as_str() == "about:blank"));
    assert_eq!(started(None).tabs[0].url.as_ref().unwrap().as_str(), "about:blank");
    // With an address to go to, that comes in a tab beside them.
    app.places_end();
    drop(app);
    let mut app = new_app(second.clone(), (900, 600), std::sync::Arc::new(|| {}), true);
    app.canvas = Canvas::new(900, 708);
    app.session_prepare(None);
    assert!(app.session_begin());
    arrive(&mut app);
    assert_eq!((app.tabs.len(), app.active, title(&app)), (2, 1, "B"));
    // After a crash it asks, even so: a page that crashes the browser does it once.
    app.session_hurry();
    crash(app);
    let mut app = started(None);
    assert_eq!(app.tabs[0].url.as_ref().unwrap().as_str(), "about:blank");
    asked(&mut app);
    app.run(Act::Continue);
    assert!(!app.state().continues);
}

#[test]
fn closed_tabs_are_opened_again_after_a_restart() {
    let first = site("restart", &[("a.html", A), ("long.html", LONG)]);
    let mut app = kept(first.clone());
    app.new_tab();
    arrive(&mut app);
    app.load(first.join("long.html").unwrap(), true);
    arrive(&mut app);
    app.scroll_by(500.0);
    key(&mut app, "Ctrl+w");
    assert_eq!(app.tabs.len(), 1);
    app.places_end();
    drop(app);
    // The window was closed last, then the tab.
    let mut app = started(None);
    key(&mut app, "Alt+s");
    assert!(app.sub_open(Act::Closed, true));
    assert_eq!(labels(&app, 0), ["Long", "", "Window: A"]);
    key(&mut app, "Enter");
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs.len(), app.active, app.tabs[1].history.len()), ("Long", 2, 1, 2));
    until(&mut app, "the page where it was", |a| a.tabs[1].scroll == 500.0);
    key(&mut app, "Ctrl+Shift+t");
    assert_eq!(app.places.spawned.len(), 1);
    // Closed again and opened again without a restart, it is as it was too.
    key(&mut app, "Ctrl+w");
    key(&mut app, "Ctrl+Shift+t");
    arrive(&mut app);
    until(&mut app, "the page where it was", |a| a.tabs[1].scroll == 500.0);
}

#[test]
fn going_back_and_on_finds_pages_as_they_were_left() {
    let first = site("walk", &[("long.html", LONG), ("b.html", B)]);
    let mut app = window(first.clone());
    over(&mut app, 50.0, 15.0);
    click(&mut app, MouseButton::Left);
    typed(&mut app, "word");
    over(&mut app, 50.0, 75.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the place the page made", |a| a.tabs[0].history.len() == 2);
    app.scroll_by(300.0);
    // Among the places of one page its scripts are told: nothing is loaded.
    key(&mut app, "Alt+ArrowLeft");
    assert!(app.tabs[0].loading.is_none());
    until(&mut app, "the page to hear of it", |a| title(a) == "popped null");
    assert_eq!((app.tabs[0].hist_pos, app.tabs[0].history.len(), app.address.as_str()), (0, 2, first.as_str()));
    key(&mut app, "Alt+ArrowRight");
    until(&mut app, "the page to hear of the other", |a| title(a) == "popped {\"n\":7,\"d\":[\"x\"]}");
    assert_eq!((app.tabs[0].hist_pos, app.tabs[0].scroll), (1, 300.0));
    // To another page and back: loaded, and then as it was.
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    assert_eq!((app.tabs[0].hist_pos, app.tabs[0].scroll), (2, 0.0));
    app.go(-1);
    arrive(&mut app);
    until(&mut app, "the page where it was", |a| a.tabs[0].scroll == 300.0);
    assert!(title(&app).starts_with("state "));
    assert_eq!(app.session_form(0), [("text word 0".to_string(), "word".to_string())]);
    // The place before is of a page that is gone by now: it is loaded.
    app.go(-1);
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[0].hist_pos), ("Long", 0));
    // A page that makes a place while it loads has been at the one before it too.
    let eager = site("eager", &[("e.html", "<title>E</title><script>history.replaceState(1, '', '?one'); history.pushState(2, '', '?two')</script>")]);
    app.new_tab();
    app.load(eager.clone(), true);
    arrive(&mut app);
    until(&mut app, "both places", |a| a.tabs[1].history.len() == 2);
    assert_eq!(app.tabs[1].history.iter().map(|u| u.query().unwrap()).collect::<Vec<_>>(), ["one", "two"]);
    app.close_tab(1);
    // A page that has no such place has it loaded, rather than asked for it for ever.
    app.entry(0, Move::Lost(1));
    arrive(&mut app);
    assert_eq!(app.tabs[0].hist_pos, 1);
    app.entry(0, Move::By(40));
    assert_eq!(app.tabs[0].hist_pos, 1);
}

#[test]
fn nothing_is_written_of_private_windows_nor_kept_of_what_is_forgotten() {
    let first = site("forget", &[("a.html", A), ("b.html", B), ("long.html", LONG)]);
    places::set_private(true);
    let mut app = kept(first.clone());
    app.new_tab();
    app.load(first.clone(), true);
    arrive(&mut app);
    key(&mut app, "Ctrl+w");
    assert_eq!(app.places.closed.len(), 1, "it can be opened again as long as the window is there");
    app.places_end();
    crash(app);
    places::set_private(false);
    assert!(!places::test_dir().join("windows").exists() && !places::test_dir().join("closed.json").exists());

    let mut app = kept(first.clone());
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    app.new_tab();
    app.load(first.join("long.html").unwrap(), true);
    arrive(&mut app);
    key(&mut app, "Ctrl+w");
    app.session_tick();
    app.session_settle();
    assert_eq!((app.tabs[0].history.len(), app.places.closed.len()), (2, 1));
    places::forget();
    app.session_tick();
    // The page on show stays, as the user has it before them; the rest is gone, from the disk too.
    assert_eq!((app.tabs[0].history.clone(), app.tabs[0].hist_pos, app.places.closed.len()), (vec![first.join("b.html").unwrap()], 0, 0));
    app.session_settle();
    key(&mut app, "Alt+s");
    assert!(app.sub_open(Act::Closed, true));
    assert_eq!(labels(&app, 0), ["Nothing was closed lately"]);
    key(&mut app, "Escape");
    key(&mut app, "Escape");
    for f in std::fs::read_dir(places::test_dir().join("windows")).unwrap().flatten() {
        // The lock of a window that is open can be read by nobody else.
        let text = std::fs::read_to_string(f.path()).unwrap_or_default();
        assert!(!text.contains("a.html") && !text.contains("long.html"), "{}: {text}", f.path().display());
    }
    // One place forgotten by itself goes from the closed ones.
    app.places_end();
    assert_eq!(files::closed(&places::test_dir()).len(), 1);
    places::forget_place(first.join("b.html").unwrap().as_str());
    assert!(files::closed(&places::test_dir()).is_empty());
}
