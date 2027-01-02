// The window and what is set (included into the tests of `shell`).

#[test]
fn the_window_takes_in_what_is_set() {
    crate::places::reset();
    let first = site("prefs", &[("a.html", "<!DOCTYPE html><title>A</title><p>a")]);
    let mut app = window(first.clone());
    app.load(first, true);
    arrive(&mut app);
    app.new_tab();
    arrive(&mut app);
    // The one the user has made larger stays so.
    app.zoom(1);
    crate::settings::set("zoom", "150").unwrap();
    crate::settings::set("bar", "on").unwrap();
    crate::settings::set("start", "continue").unwrap();
    crate::settings::set("colours", "dark").unwrap();
    app.settings_tick();
    assert_eq!((app.tabs[0].zoom, app.tabs[1].zoom), (1.5, 1.1));
    assert!(app.places.shown && app.state().continues && app.prefs.dark);
    // Its own size is then the one that was set, for new tabs too.
    app.run(Act::ZoomReset);
    assert_eq!(app.tabs[1].zoom, 1.5);
    assert!(!Act::ZoomReset.enabled(&app.state()));
    app.run(Act::NewTab);
    assert_eq!(app.tabs[2].zoom, 1.5);
    // The menus set the same.
    app.run(Act::MarksBar);
    app.run(Act::Continue);
    assert!(!crate::settings::on("bar") && crate::settings::get("start") == "new");
    app.settings_tick();
    assert!(!app.places.shown && !app.state().continues);
}

#[test]
fn the_menu_and_a_key_lead_to_the_settings_and_the_web_does_not() {
    crate::places::reset();
    let mut app = window(Url::parse("about:blank").unwrap());
    let to = Url::parse(crate::settings::page::ADDRESS).unwrap();
    let n = app.tabs.len();
    app.note(0, Note::Navigate(to.clone()));
    app.note(0, Note::OpenTab(to));
    assert!(app.tabs.len() == n && app.tabs[0].loading.is_none());
    key(&mut app, "Ctrl+,");
    arrive(&mut app);
    assert_eq!((app.address.as_str(), title(&app), app.tabs.len()), ("about:settings", "Settings", n + 1));
}

#[test]
fn the_browser_starts_with_the_page_of_the_users_choice() {
    crate::places::reset();
    crate::settings::set("start", "page").unwrap();
    crate::settings::set("start-page", "https://start.example/").unwrap();
    let starts = |at: &str, asked: Option<&str>| {
        let mut app = new_app(Url::parse(at).unwrap(), (900, 600), std::sync::Arc::new(|| {}), true);
        app.session_prepare(asked);
        app.initial.to_string()
    };
    assert_eq!(starts("about:blank", None), "https://start.example/");
    // Not where there is somewhere to go already, in another window, or in a private one.
    assert_eq!(starts("https://a.example/", None), "https://a.example/");
    assert_eq!(starts("about:blank", Some("none")), "about:blank");
    crate::places::set_private(true);
    assert_eq!(starts("about:blank", None), "about:blank");
    crate::places::set_private(false);
}
