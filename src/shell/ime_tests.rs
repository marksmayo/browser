// What an input method says, in the window: to lines of its own, and to the page.

use super::*;
use crate::shell::ime::To;
use winit::event::Ime;

const PAGE: &str = "<!DOCTYPE html><title>-</title><body style='margin:0'><input id=i style='display:block;margin:0;width:300px;height:40px'><input type=password style='display:block;margin:0;width:300px;height:40px'><div style='height:3000px'></div><script>
const all = []; for (const k of ['keydown', 'keyup', 'compositionstart', 'compositionend', 'input']) i.addEventListener(k, e => { all.push(k + (e.key ? ' ' + e.key : '')); document.title = i.value + '|' + all.join(); });</script>";

fn pre(app: &mut App, text: &str, part: Option<(usize, usize)>) {
    app.ime_event(&WindowEvent::Ime(Ime::Preedit(text.into(), part)));
}

fn commit(app: &mut App, text: &str) {
    // The system always empties it first.
    pre(app, "", None);
    app.ime_event(&WindowEvent::Ime(Ime::Commit(text.into())));
    app.ime_tick();
}

fn draw(app: &mut App) {
    let (w, h) = (app.canvas.w as u32, app.canvas.h as u32);
    app.render(w, h);
    app.caret_drawn();
    app.ime_tick();
}

fn title(app: &App) -> String {
    app.tabs[0].frame.as_ref().map(|f| f.title.clone()).unwrap_or_default()
}

/// A window with the page, its field having the keyboard.
fn in_field() -> App {
    // A folder for each test: they run side by side, and each clears its own away.
    let mut app = window(site(&format!("ime-{}", crate::hoard::random_name()), &[("a.html", PAGE)]));
    app.ime.silent = false;
    app.ime_tick();
    assert!(!app.ime.allowed, "nothing on the page takes text yet");
    over(&mut app, 50.0, 20.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the field to take text", |a| matches!(a.ime_to(), Some(To::Page(..))));
    app.ime_tick();
    assert!(app.ime.allowed);
    app
}

#[test]
fn the_address_shows_what_is_put_together_and_takes_what_comes_of_it() {
    let mut app = window(site("ime-address", &[("a.html", PAGE)]));
    app.focus_address();
    key(&mut app, "x");
    draw(&mut app);
    let before = app.ime.area.unwrap();
    pre(&mut app, "にほん", Some((3, 6)));
    assert_eq!((app.address.as_str(), app.ime.open), ("x", Some(To::Address)));
    assert_eq!(app.places.line.preedit.as_ref().map(|p| p.text.as_str()), Some("にほん"));
    draw(&mut app);
    assert!(app.ime.area.unwrap().0 > before.0, "the list stands at the part in hand");
    // Meanwhile the keys are not the line's.
    for k in ["Enter", "Backspace", "Escape", "ArrowLeft"] {
        key(&mut app, k);
    }
    assert!(app.editing && app.address == "x");
    commit(&mut app, "日本");
    assert_eq!((app.address.as_str(), app.ime.open, app.places.line.preedit.is_none()), ("x日本", None, true));
    // Emptied and nothing after it: it was given up.
    pre(&mut app, "に", None);
    draw(&mut app);
    pre(&mut app, "", None);
    assert!(app.places.line.preedit.is_some(), "what comes next says what it meant");
    app.ime_tick();
    assert!(app.places.line.preedit.is_none() && app.address == "x日本");
    // So does the input method's being switched off.
    pre(&mut app, "に", None);
    app.ime_event(&WindowEvent::Ime(Ime::Disabled));
    app.ime_tick();
    assert!(app.places.line.preedit.is_none() && app.ime.open.is_none());
    // Text for good without anything before it, and with a key held.
    app.mods = ModifiersState::CONTROL;
    commit(&mut app, "\u{1F600}\u{7}");
    assert_eq!((app.address.as_str(), app.mods), ("x日本\u{1F600}", ModifiersState::CONTROL));
    app.mods = ModifiersState::empty();
    commit(&mut app, "");
    assert_eq!(app.address, "x日本\u{1F600}");
}

#[test]
fn the_find_bar_keeps_what_was_put_together_when_something_else_ends_it() {
    let mut app = window(site("ime-find", &[("a.html", PAGE)]));
    key(&mut app, "Ctrl+f");
    assert_eq!(app.ime_to(), Some(To::Find));
    pre(&mut app, "に", None);
    draw(&mut app);
    let text = |a: &App| a.tabs[0].find.as_ref().map(|b| b.text.clone()).unwrap_or_default();
    assert_eq!(text(&app), "");
    app.ime_event(&WindowEvent::Focused(false));
    assert_eq!((text(&app).as_str(), app.ime.open), ("に", None));
    // The input method says the same as it lets go: that is not typed again.
    commit(&mut app, "に");
    assert_eq!(text(&app), "に");
    app.ime_event(&WindowEvent::Ime(Ime::Enabled));
    commit(&mut app, "ほ");
    assert_eq!(text(&app), "にほ");
    // A command of the keyboard's ends it as well.
    pre(&mut app, "ん", None);
    key(&mut app, "Ctrl+a");
    assert_eq!(text(&app), "にほん");
    // The bar goes while something is put together in it.
    pre(&mut app, "x", None);
    app.find_close();
    app.ime_tick();
    assert_eq!(app.ime.open, None);
}

#[test]
fn the_page_hears_of_it_and_says_where_its_caret_is() {
    let mut app = in_field();
    let top = app.chrome();
    let at = app.ime.area.expect("the page says where its caret is");
    assert!(at.1 >= top && at.3 <= top + 40.0 && at.0 < 20.0, "{at:?}");
    key(&mut app, "Process");
    pre(&mut app, "にほ", Some((6, 6)));
    until(&mut app, "the field to show it", |a| title(a).starts_with("にほ|"));
    draw(&mut app);
    assert!(app.ime.area.unwrap().0 > at.0);
    commit(&mut app, "日本");
    until(&mut app, "the text for good", |a| title(a).starts_with("日本|"));
    assert!(title(&app).contains("keydown Process") && title(&app).ends_with("input,compositionend"), "{}", title(&app));
    // Further down the page the field is out of sight: the place stays within the page.
    app.scroll_by(500.0);
    until(&mut app, "the page to be painted there", |a| a.tabs[0].frame.as_ref().is_some_and(|f| f.scroll == 500.0));
    app.ime_tick();
    assert!(app.ime.allowed && app.ime.area.is_none_or(|a| a.1 >= top));
}

#[test]
fn keys_the_system_keeps_to_itself_are_made_up_for_the_page() {
    let mut app = in_field();
    app.ime.silent = true;
    pre(&mut app, "n", None);
    until(&mut app, "the page to hear a key", |a| title(a).ends_with("input,keyup Process"));
    assert!(title(&app).starts_with("n|keydown Process,compositionstart,input"), "{}", title(&app));
}

#[test]
fn what_the_page_ends_is_let_go_of() {
    let mut app = in_field();
    pre(&mut app, "n", None);
    until(&mut app, "the field to show it", |a| title(a).starts_with("n|"));
    // A press in the field, and not where the last one was, or it would pick a word.
    over(&mut app, 150.0, 20.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the input method to be stopped", |a| a.ime.open.is_none());
    assert!(!app.ime.allowed);
    commit(&mut app, "n");
    // The keyboard goes to the address: what the page has stays.
    app.ime_event(&WindowEvent::Ime(Ime::Enabled));
    pre(&mut app, "m", None);
    until(&mut app, "the field to show that", |a| title(a).starts_with("nm|") || title(a).starts_with("mn|"));
    app.focus_address();
    app.ime_tick();
    assert_eq!(app.ime.open, None);
    until(&mut app, "the page to hear the end", |a| title(a).ends_with("compositionend"));
    // A page whose field is for a password takes none of it.
    app.sync_address();
    over(&mut app, 50.0, 60.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the password to have the keyboard", |a| a.ime_to().is_none());
    app.ime_tick();
    assert!(!app.ime.allowed);
    pre(&mut app, "x", None);
    assert_eq!(app.ime.open, None);
}

#[test]
fn the_tools_take_it_too() {
    let mut app = window(site("ime-tools", &[("a.html", PAGE)]));
    key(&mut app, "Ctrl+Shift+j");
    assert_eq!(app.ime_to(), Some(To::Tools));
    pre(&mut app, "にほ", Some((3, 3)));
    draw(&mut app);
    assert!(app.ime.area.is_some());
    let line = |a: &App| a.tabs[0].dev.as_ref().unwrap().input.clone();
    assert_eq!(line(&app), "", "it is there only to be seen");
    commit(&mut app, "日本");
    assert_eq!(line(&app), "日本");
    pre(&mut app, "x", None);
    app.ime_event(&WindowEvent::Focused(false));
    assert_eq!(line(&app), "日本x");
}

#[test]
fn a_menu_takes_no_text() {
    let mut app = in_field();
    app.open_menu(0, true);
    assert_eq!(app.ime_to(), None);
    pre(&mut app, "x", None);
    commit(&mut app, "x");
    assert!(app.menu.is_some() && app.ime.open.is_none());
}
