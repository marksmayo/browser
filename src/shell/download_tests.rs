// Tests of downloads in the window. They are part of `shell::tests` (see the end of shell.rs).

#[test]
fn a_window_tells_of_files_and_asks_before_it_closes_on_them() {
    let s = slow(&[("/home", HOME)]);
    let dir = std::env::temp_dir().join(format!("swish-window-files-{}", std::process::id()));
    crate::downloads::keep_in(&dir);
    let mut app = window(s.url("home"));
    app.hear();
    assert!(app.may_close());
    let told = |a: &App| a.notice.as_ref().map(|n| n.0.clone()).unwrap_or_default();
    app.load(s.url("filed"), true);
    until(&mut app, "the file", |a| told(a) == "filed.zip is coming to Downloads (Ctrl+J)");
    rests(&mut app);
    assert_eq!((title(&app), crate::downloads::under_way()), ("home", 1));
    // No is a press of Escape away, and yes is not what was being pressed anyway.
    assert!(!app.may_close());
    app.render(900, 700);
    key(&mut app, "Escape");
    assert!(!app.aside.leave && !app.may_close());
    key(&mut app, "Tab");
    key(&mut app, "Enter");
    assert!(!app.aside.leave);
    std::thread::sleep(Duration::from_millis(520));
    key(&mut app, "Enter");
    assert!(app.aside.leave && app.may_close());
    s.seen.lock().unwrap().go = true;
    until(&mut app, "the end", |a| told(a) == "filed.zip is kept in Downloads (Ctrl+J)");
    assert_eq!(std::fs::read(dir.join("filed.zip")).unwrap(), b"first last");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ctrl_s_saves_the_page_where_the_user_says() {
    let s = slow(&[("/home", HOME), ("/own", "<title>own</title><script>addEventListener('keydown', (e) => { if (e.key === 's') { e.preventDefault(); document.title = 'mine'; } })</script>")]);
    let dir = std::env::temp_dir().join(format!("swish-window-page-{}", std::process::id()));
    crate::downloads::keep_in(&dir);
    let mut app = window(s.url("home"));
    app.hear();
    let to = dir.join("mine.html");
    app.aside.answer = Some(to.clone());
    key(&mut app, "Ctrl+s");
    until(&mut app, "the page to be saved", |a| a.notice.as_ref().is_some_and(|n| n.0.starts_with("mine.html is saved in")));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), HOME);
    // The user would rather not: nothing stays of it.
    app.aside.answer = None;
    app.mods = ModifiersState::empty();
    key(&mut app, "Ctrl+l");
    key(&mut app, "Ctrl+s");
    until(&mut app, "the user to have been asked", |a| a.aside.asked.lock().unwrap().len() == 2);
    until(&mut app, "it to be over", |_| crate::downloads::under_way() == 0);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    // A page with a use for the key has it.
    app.load(s.url("own"), true);
    until(&mut app, "the page", |a| title(a) == "own" && a.tabs[0].loading.is_none());
    key(&mut app, "Ctrl+s");
    until(&mut app, "the page to hear", |a| title(a) == "mine");
    assert_eq!(app.aside.asked.lock().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
