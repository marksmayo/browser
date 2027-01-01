// Tests of what pages ask with `alert`, `confirm` and `prompt`. They are part of `shell::tests`
// (see the end of shell.rs).

use crate::dialogs::Kind as Asked;

/// Buttons thirty pixels high, one under the other, each of which runs a script.
fn buttons(scripts: &[&str]) -> String {
    let all: String = scripts.iter().map(|s| format!("<button style='display:block;height:30px;width:200px' onclick=\"{s}\">b</button>")).collect();
    format!("<!DOCTYPE html><title>none</title><body style='margin:0'>{all}")
}

/// Press the button of the page that is so many down from the top, and wait for what it asks.
fn asks(app: &mut App, n: usize) {
    over(app, 50.0, 30.0 * n as f32 + 15.0);
    click(app, MouseButton::Left);
    put(app);
}

/// Wait for a dialog in the tab on show, and then as long as someone needs to read it.
fn put(app: &mut App) {
    until(app, "a dialog", |a| a.tabs[a.active].dialog.is_some());
    app.render(app.canvas.w as u32, app.canvas.h as u32);
    app.tabs[app.active].dialog.as_mut().unwrap().read();
}

fn says(app: &mut App, title: &str) {
    until(app, title, |a| a.tabs[a.active].title == title);
}

/// Wait until the threads that were given this to wake the window with have ended.
#[track_caller]
fn ended(wake: &Wake) {
    let begun = Instant::now();
    while std::sync::Arc::strong_count(wake) > 1 {
        assert!(begun.elapsed() < Duration::from_secs(20), "the page's thread goes on");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_script_waits_for_what_the_user_says_and_gets_it() {
    let page = buttons(&["document.title = 'alert ' + alert('Hello')", "document.title = 'confirm ' + confirm('Sure?')", "document.title = 'prompt ' + JSON.stringify(prompt('Name?', 'Ada'))"]);
    let mut app = window(data(&page));
    asks(&mut app, 0);
    assert_eq!(title(&app), "none", "the script waits");
    key(&mut app, "Enter");
    says(&mut app, "alert undefined");
    for (press, want) in [("Enter", "confirm true"), ("Escape", "confirm false"), ("Space", "confirm true")] {
        asks(&mut app, 1);
        key(&mut app, press);
        says(&mut app, want);
    }
    // Tab goes from OK to Cancel, and Enter presses what has the keyboard.
    asks(&mut app, 1);
    key(&mut app, "Tab");
    key(&mut app, "Enter");
    says(&mut app, "confirm false");
    // What a prompt is filled in with is selected: typing takes its place.
    asks(&mut app, 2);
    key(&mut app, "Enter");
    says(&mut app, "prompt \"Ada\"");
    asks(&mut app, 2);
    typed(&mut app, "Grave");
    key(&mut app, "Backspace");
    key(&mut app, "Backspace");
    typed(&mut app, "ce");
    key(&mut app, "Enter");
    says(&mut app, "prompt \"Grace\"");
    asks(&mut app, 2);
    key(&mut app, "Backspace");
    key(&mut app, "Enter");
    says(&mut app, "prompt \"\"");
    asks(&mut app, 2);
    key(&mut app, "Escape");
    says(&mut app, "prompt null");
}

#[test]
fn a_dialog_is_answered_with_the_mouse_but_not_before_it_can_be_read() {
    let mut app = window(data(&buttons(&["document.title = 'confirm ' + confirm('Sure?')", "document.title = 'pressed'"])));
    asks(&mut app, 0);
    app.tabs[0].dialog.as_mut().unwrap().fresh();
    let [ok, _] = app.dialog_buttons();
    point(&mut app, ok.0, ok.1);
    click(&mut app, MouseButton::Left);
    key(&mut app, "Enter");
    assert!(app.tabs[0].dialog.is_some(), "too soon to be meant");
    // The page under it hears of nothing.
    over(&mut app, 50.0, 45.0);
    click(&mut app, MouseButton::Left);
    app.tabs[0].dialog.as_mut().unwrap().read();
    point(&mut app, ok.0, ok.1);
    click(&mut app, MouseButton::Left);
    says(&mut app, "confirm true");
    asks(&mut app, 0);
    // The second dialog has one row more, which moves its buttons.
    let [_, cancel] = app.dialog_buttons();
    point(&mut app, cancel.0, cancel.1);
    click(&mut app, MouseButton::Left);
    says(&mut app, "confirm false");
}

#[test]
fn the_window_and_its_other_tabs_go_on_while_a_page_waits() {
    let page = buttons(&["document.title = 'said ' + prompt('Name?')", "setTimeout(() => { document.title = 'said ' + confirm('Still there?') }, 300)"]);
    let mut app = window(data(&page));
    asks(&mut app, 0);
    typed(&mut app, "ab");
    key(&mut app, "Ctrl+t");
    arrive(&mut app);
    typed(&mut app, "about:swish");
    key(&mut app, "Enter");
    arrive(&mut app);
    assert_eq!(title(&app), "About Swish");
    // A mark in the strip says that the other has something to ask; it is asked when that is looked at.
    let marked = |app: &mut App| seen(app, 8.0 + 27.0, menu::BAR_H + 6.0 + 17.0 - 7.0) == EMBER;
    assert!(marked(&mut app));
    key(&mut app, "Ctrl+Tab");
    assert!(app.active == 0 && !marked(&mut app));
    typed(&mut app, "c");
    key(&mut app, "Enter");
    says(&mut app, "said abc");
    // One that comes while its tab is not on show waits for it.
    over(&mut app, 50.0, 45.0);
    click(&mut app, MouseButton::Left);
    key(&mut app, "Ctrl+Tab");
    until(&mut app, "the other tab to ask", |a| a.tabs[0].dialog.is_some());
    key(&mut app, "Escape");
    assert!(app.tabs[0].dialog.is_some() && app.active == 1);
    key(&mut app, "Ctrl+Tab");
    put(&mut app);
    key(&mut app, "Enter");
    says(&mut app, "said true");
}

#[test]
fn a_tab_is_closed_with_a_dialog_open_and_its_thread_ends() {
    let mut app = window(data("<title>One</title>one"));
    // A page's thread holds the means to wake the window until it ends.
    let wake: Wake = std::sync::Arc::new(|| {});
    let page = data("<title>t</title><script>for (;;) confirm('Again')</script>");
    app.tabs.push(Tab::new(&wake));
    app.switch_tab(1);
    app.load(page.clone(), true);
    put(&mut app);
    assert!(!app.close_tab(1));
    ended(&wake);
    // The same where the window has not heard of the dialog yet.
    app.tabs.push(Tab::new(&wake));
    app.load_tab(1, page.clone(), true);
    std::thread::sleep(Duration::from_millis(300));
    app.close_tab(1);
    ended(&wake);
    // The last tab takes the window with it.
    app.tabs[0] = Tab::new(&wake);
    app.load(page, true);
    put(&mut app);
    assert!(key(&mut app, "Ctrl+w"));
    drop(app);
    ended(&wake);
}

#[test]
fn going_elsewhere_does_away_with_a_dialog_and_the_script_that_waits() {
    let mut app = window(data(&buttons(&["for (;;) alert('Again')", "location = 'about:swish'; alert('Before'); document.title = 'on'"])));
    asks(&mut app, 0);
    key(&mut app, "Ctrl+l");
    typed(&mut app, "about:help");
    assert!(app.editing && app.tabs[0].dialog.is_some(), "the address is typed in while the page waits");
    key(&mut app, "Enter");
    assert!(app.tabs[0].dialog.is_none());
    arrive(&mut app);
    assert_eq!(app.address, "about:help");
    key(&mut app, "Alt+ArrowLeft");
    arrive(&mut app);
    // A page that asks on its way out is heard first.
    asks(&mut app, 1);
    key(&mut app, "Enter");
    until(&mut app, "the next page", |a| a.tabs[0].title == "About Swish");
}

#[test]
fn a_page_that_asks_while_it_loads_does_not_ask_over_the_one_before() {
    let mut app = window(data("<title>One</title><body style='margin:0;background:rgb(200,0,0)'>"));
    app.load(data("<title>Two</title><script>document.title = 'Two ' + confirm('Go on?')</script>"), true);
    put(&mut app);
    assert!(app.tabs[0].frame.is_none(), "the page before is gone from view");
    key(&mut app, "Enter");
    says(&mut app, "Two true");
}

#[test]
fn a_page_that_keeps_asking_is_stopped_for_good() {
    let mut app = window(data(&buttons(&["let n = 0; while (confirm('More?')) n++; document.title = 'n ' + n", "document.title = 'later ' + prompt('?')"])));
    asks(&mut app, 0);
    assert!(!app.tabs[0].dialog.as_ref().unwrap().offers(), "the first makes no offer");
    key(&mut app, "Enter");
    put(&mut app);
    assert!(app.tabs[0].dialog.as_ref().unwrap().offers());
    // The offer is before OK in the order of Tab.
    for k in ["Shift+Tab", "Space", "Enter"] {
        key(&mut app, k);
    }
    says(&mut app, "n 2");
    over(&mut app, 50.0, 45.0);
    click(&mut app, MouseButton::Left);
    says(&mut app, "later null");
}

#[test]
fn frames_ask_only_if_they_are_of_the_page_and_may() {
    let other = dev::tests::served("<script>const said = confirm('From afar'); parent.postMessage('far ' + said, '*')</script>");
    let inner = |name: &str| format!("srcdoc=\"<script>parent.say('{name} ' + confirm('{name}'))</script>\"");
    let page = format!(
        "<!DOCTYPE html><title></title><script>const all = []; function say(t) {{ all.push(t); if (all.length == 4) document.title = all.sort().join() }} onmessage = e => say(e.data)</script>\
         <iframe src='{other}'></iframe><iframe sandbox='allow-scripts allow-same-origin' {}></iframe>\
         <iframe sandbox='allow-scripts allow-same-origin allow-modals' {}></iframe><iframe {}></iframe>",
        inner("boxed"), inner("let"), inner("own"));
    let page: &'static str = Box::leak(page.into_boxed_str());
    let mut app = new_app(Url::parse("about:blank").unwrap(), (900, 600), std::sync::Arc::new(|| {}), true);
    app.canvas = Canvas::new(900, 700);
    // At another address than the frame, so of another origin.
    app.load(dev::tests::served(page), true);
    for name in ["let", "own"] {
        put(&mut app);
        let d = app.tabs[0].dialog.as_ref().unwrap();
        assert_eq!(d.asked(), (Asked::Confirm, name.to_string()));
        assert!(d.who().starts_with("localhost:") && d.who().ends_with(" says, in a part of the page"), "{}", d.who());
        key(&mut app, "Enter");
        until(&mut app, "the answer to be taken", |a| a.tabs[0].dialog.as_ref().is_none_or(|d| d.asked().1 != name));
    }
    says(&mut app, "boxed false,far false,let true,own true");
}

#[test]
fn a_long_message_is_scrolled_and_keeps_its_buttons_in_the_smallest_window() {
    let page = buttons(&["alert(Array.from({length: 200}, (_, i) => 'Line ' + i + ' ' + 'word '.repeat(30)).join('\\n'))"]);
    let mut app = window(data(&page));
    asks(&mut app, 0);
    let first = |a: &App| a.tabs[0].dialog.as_ref().unwrap().first();
    assert!(first(&app).starts_with("Line 0 "));
    key(&mut app, "PageDown");
    let down = first(&app);
    assert!(!down.starts_with("Line 0 "));
    let [ok, _] = app.dialog_buttons();
    point(&mut app, ok.0, ok.1 - 100.0);
    wheel(&mut app, 50.0);
    assert!(first(&app).starts_with("Line 0 "));
    key(&mut app, "End");
    assert!(app.tabs[0].dialog.as_ref().unwrap().last().contains("…"), "what is too long is cut");
    for (w, h) in [(420, 260), (900, 700), (300, 200)] {
        app.canvas = Canvas::new(w, h);
        app.render(w as u32, h as u32);
        let [ok, _] = app.dialog_buttons();
        assert!(ok.1 > 0.0 && ok.1 < h as f32 - 16.0 && ok.0 < w as f32, "{ok:?} in {w} by {h}");
    }
    key(&mut app, "Enter");
    assert!(app.tabs[0].dialog.is_none());
}
