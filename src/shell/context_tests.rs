// Tests of the menu for a place on the page: asking the page for it, with the button and the keys,
// and its entries for saving and frames. They are part of `shell::tests` (see the end of shell.rs).

use std::path::Path;

const C: &str = "<!DOCTYPE html><title>C</title><body style='margin:0'><a href='b.html' style='display:block;height:30px'>to b</a>\
    <p style='margin:0;height:30px' oncontextmenu=\"document.title='own'; return false\">own menu</p>\
    <p style='margin:0;height:30px' onmousedown='const t=performance.now();while(performance.now()-t<400);'>busy</p>\
    <input value=word style='display:block;height:30px;width:200px;box-sizing:border-box'>\
    <iframe src='b.html' style='border:0;display:block;width:300px;height:100px'></iframe>";

/// Press the other button on the page and wait for the menu.
fn aside(app: &mut App, x: f32, y: f32) {
    over(app, x, y);
    click(app, MouseButton::Right);
    until(app, "the menu", |a| a.menu.is_some());
}

fn rows(app: &App) -> Vec<Act> {
    app.menu.as_ref().unwrap().rows.iter().flatten().copied().collect()
}

/// Press an entry of the open menu with the pointer.
fn choose(app: &mut App, act: Act) {
    let p = app.panel().unwrap();
    let i = app.menu.as_ref().unwrap().rows.iter().position(|r| *r == Some(act)).unwrap_or_else(|| panic!("{act:?} is not in the menu"));
    point(app, p.x0 + 20.0, (p.rows[i].0 + p.rows[i].1) / 2.0);
    click(app, MouseButton::Left);
    assert!(app.menu.is_none());
}

#[test]
fn the_menu_comes_when_the_page_lets_it() {
    let first = site("context", &[("c.html", C), ("b.html", B)]);
    let mut app = window(first.clone());
    // A menu of the page's own: none of the window's.
    over(&mut app, 50.0, 45.0);
    click(&mut app, MouseButton::Right);
    until(&mut app, "the page to hear", |a| title(a) == "own");
    assert!(app.menu.is_none());
    // With Shift it comes all the same, and has what there is to do with a page.
    app.mods = ModifiersState::SHIFT;
    aside(&mut app, 50.0, 45.0);
    app.mods = ModifiersState::empty();
    assert_eq!(rows(&app), [Act::Back, Act::Forward, Act::Reload, Act::SavePage, Act::SelectAll, Act::Inspect]);
    // A press elsewhere takes the menu there.
    over(&mut app, 300.0, 15.0);
    click(&mut app, MouseButton::Right);
    until(&mut app, "the other menu", |a| a.menu.is_some());
    assert_eq!(rows(&app)[..5], [Act::OpenLink, Act::OpenLinkWindow, Act::OpenLinkPrivate, Act::SaveLink, Act::CopyLink]);
    choose(&mut app, Act::OpenLinkPrivate);
    assert_eq!(app.places.spawned, [format!("private {}", first.join("b.html").unwrap())]);

    // The page is busy: the window goes on, and a menu that is no longer wanted does not come.
    over(&mut app, 50.0, 75.0);
    let begun = Instant::now();
    click(&mut app, MouseButton::Right);
    assert!(begun.elapsed() < Duration::from_millis(300), "the window waited for the page");
    assert!(app.menu.is_none());
    key(&mut app, "Escape");
    // The next one asked for is not taken for it either.
    aside(&mut app, 50.0, 15.0);
    assert!(app.spot.link.is_some());
    key(&mut app, "Escape");
    assert!(app.menu.is_none());
}

#[test]
fn the_keys_open_the_menu_and_work_it() {
    let first = site("contextkeys", &[("c.html", C), ("b.html", B)]);
    let mut app = window(first.clone());
    // Nothing in hand: in the corner of the page, and about what is there, with the first entry in hand.
    key(&mut app, "Shift+F10");
    until(&mut app, "the menu", |a| a.menu.is_some());
    let m = app.menu.as_ref().unwrap();
    assert_eq!((m.corner, m.at.and_then(|i| m.rows[i])), ((1.0, app.chrome() + 1.0), Some(Act::OpenLink)));
    key(&mut app, "Menu");
    assert!(app.menu.is_none(), "the key puts it away again");
    // At the link that has the focus.
    key(&mut app, "Tab");
    key(&mut app, "Menu");
    until(&mut app, "the menu of the link", |a| a.menu.is_some());
    assert_eq!(app.menu.as_ref().unwrap().corner, (450.0, app.chrome() + 15.0));
    for _ in 0..4 {
        key(&mut app, "ArrowDown");
    }
    key(&mut app, "Enter");
    assert_eq!(app.clip, first.join("b.html").unwrap().as_str());
    // F10 by itself is for the menus of the bar; and in the address field the key is for that.
    key(&mut app, "F10");
    assert_eq!(app.menu.as_ref().unwrap().bar, Some(0));
    key(&mut app, "Escape");
    key(&mut app, "Ctrl+l");
    key(&mut app, "Menu");
    assert_eq!(app.menu.as_ref().unwrap().rows, menu::line_context());
    assert!(app.editing);
}

#[test]
fn nothing_is_saved_but_where_the_user_says() {
    let first = site("saving", &[("c.html", C), ("b.html", B)]);
    let dir = first.to_file_path().unwrap().parent().unwrap().to_path_buf();
    crate::downloads::keep_in(&dir.join("Downloads"));
    let files = |dir: &Path| std::fs::read_dir(dir).unwrap().count();
    let mut app = window(first.clone());
    let told = |a: &App| a.notice.as_ref().map(|n| n.0.clone()).unwrap_or_default();
    // The user is asked, with the name it would have, and would rather not.
    aside(&mut app, 50.0, 15.0);
    choose(&mut app, Act::SaveLink);
    until(&mut app, "the user to have been asked", |a| a.notice.is_none());
    assert_eq!(*app.aside.asked.lock().unwrap(), ["b.html"]);
    assert_eq!(files(&dir), 2);
    // The user says where.
    let to = dir.join("mine.html");
    app.aside.answer = Some(to.clone());
    aside(&mut app, 50.0, 15.0);
    choose(&mut app, Act::SaveLink);
    until(&mut app, "the link to be saved", |a| told(a).starts_with("mine.html is saved in"));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), B);
    // The page is saved as it came, not as scripts have made it, and over what the user chose.
    aside(&mut app, 500.0, 300.0);
    choose(&mut app, Act::SavePage);
    assert!(told(&app).starts_with("Fetching"));
    until(&mut app, "the page to be saved", |a| told(a).starts_with("mine.html is saved in"));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), C);
    assert_eq!(app.aside.asked.lock().unwrap().last().unwrap(), "c.html");
    assert_eq!(files(&dir), 3);
    // Where it cannot be put, the user is told.
    app.aside.answer = Some(dir.join("nowhere").join("x.html"));
    aside(&mut app, 50.0, 15.0);
    choose(&mut app, Act::SaveLink);
    until(&mut app, "the trouble to be told", |a| told(a).starts_with("Not saved: "));
}

#[test]
fn a_frame_has_entries_of_its_own() {
    let first = site("contextframe", &[("c.html", C), ("b.html", B)]);
    let dir = first.to_file_path().unwrap().parent().unwrap().to_path_buf();
    let mut app = window(first.clone());
    let place = (250.0, 200.0);
    until(&mut app, "the frame", |a| a.tabs[0].frame.is_some());
    // The document in the frame may come after the page.
    let begun = Instant::now();
    loop {
        aside(&mut app, place.0, place.1);
        if rows(&app).contains(&Act::ReloadFrame) {
            break;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "the frame never came: {:?} {:?}", app.spot, rows(&app));
        key(&mut app, "Escape");
    }
    assert_eq!(rows(&app)[5..], [Act::OpenFrame, Act::ReloadFrame, Act::Inspect]);
    choose(&mut app, Act::OpenFrame);
    until(&mut app, "the tab of the frame", |a| a.tabs.len() == 2 && a.tabs[1].title == "B");
    assert_eq!(app.active, 0);
    // What the frame shows has changed since, and is there once it is loaded afresh.
    std::fs::write(dir.join("b.html"), "<body style='margin:0;background:rgb(0,0,255)'>").unwrap();
    let blue = Color { r: 0, g: 0, b: 255, a: 255 };
    let top = app.chrome();
    assert_ne!(seen(&mut app, place.0, top + place.1), blue);
    aside(&mut app, place.0, place.1);
    choose(&mut app, Act::ReloadFrame);
    let begun = Instant::now();
    while seen(&mut app, place.0, top + place.1) != blue {
        app.read_notes();
        assert!(begun.elapsed() < Duration::from_secs(20), "the frame was not loaded afresh");
        std::thread::sleep(Duration::from_millis(5));
    }
}
