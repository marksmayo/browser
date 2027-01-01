// Tests of the bookmarks bar, the bubble, the lists and the address field's offers, in a window
// that is on no screen. They are part of `shell::tests` (see the end of shell.rs), whose pages
// and whose ways of pointing, pressing and typing they use.

use crate::places::{self, How, BAR, OTHER};
use bar::At;

/// A point inside the first place of the window that is a given part of it.
fn place_of(app: &mut App, want: Hit) -> (f32, f32) {
    let (w, h) = (app.canvas.w, app.canvas.h);
    for y in (0..h).step_by(3) {
        for x in (0..w).step_by(3) {
            if app.hit(x as f32, y as f32) == want {
                let mut x1 = x;
                while x1 + 1 < w && app.hit((x1 + 1) as f32, y as f32) == want {
                    x1 += 1;
                }
                return ((x + x1) as f32 / 2.0, y as f32 + 4.0);
            }
        }
    }
    panic!("{want:?} is nowhere in the window");
}

/// Move the pointer onto a part of the window.
fn point_at(app: &mut App, want: Hit) -> (f32, f32) {
    let at = place_of(app, want);
    point(app, at.0, at.1);
    at
}

/// What the rows of an open list say.
fn labels(app: &App, level: usize) -> Vec<String> {
    app.places.pops[level].rows.iter().map(|r| r.label.clone()).collect()
}

fn on_bar(app: &App) -> Vec<String> {
    app.places.items.iter().map(|n| n.title.clone()).collect()
}

fn last_visit() -> Option<(String, How)> {
    places::with(|s| s.history.visits.last().map(|v| (s.history.places[v.place as usize].url.clone(), v.how)))
}

#[test]
fn the_bookmarks_bar_holds_bookmarks_and_folders() {
    let first = site("bar", &[("a.html", A), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = window(first.clone());
    places::change(|t, now| {
        t.add(BAR, None, "Bee", Some(second.as_str()), now);
        let folder = t.add(BAR, None, "Folder", None, now).unwrap();
        t.add(folder, None, "Inner", Some(second.as_str()), now);
        let deeper = t.add(folder, None, "Deeper", None, now).unwrap();
        t.add(deeper, None, "Deepest", Some(first.as_str()), now);
        t.add(OTHER, None, "Elsewhere", Some(first.as_str()), now);
    });
    // The bar is put under the toolbar with Ctrl+Shift+B, and the page makes room for it.
    assert_eq!((app.chrome(), app.viewport().1), (108.0, 600.0));
    assert_eq!(app.hit(450.0, 120.0), Hit::Page);
    key(&mut app, "Ctrl+Shift+b");
    assert!(app.places.shown && app.state().bar);
    assert_eq!((app.chrome(), app.viewport().1), (138.0, 570.0));
    assert_eq!(app.hit(450.0, 120.0), Hit::Place(At::Strip));
    assert_eq!(on_bar(&app), ["Bee", "Folder"]);
    assert_eq!(seen(&mut app, 450.0, 120.0), PAPER);

    // A press on a bookmark goes there, and the visit is known for one made from a bookmark.
    let bee = point_at(&mut app, Hit::Place(At::Item(0)));
    assert_eq!(app.hover, Hit::Place(At::Item(0)));
    assert_eq!(seen(&mut app, bee.0, 113.0), PAPER_HOVER, "the bookmark under the pointer is in hand");
    click(&mut app, MouseButton::Left);
    arrive(&mut app);
    assert_eq!(title(&app), "B");
    assert_eq!(last_visit(), Some((second.to_string(), How::Marked)));
    // With the middle button it opens in a tab of its own, behind this one.
    click(&mut app, MouseButton::Middle);
    assert_eq!((app.tabs.len(), app.active), (2, 0));
    assert_eq!(app.tabs[1].loading.as_ref().unwrap().url, second);
    until(&mut app, "the tab behind", |a| a.tabs[1].loading.is_none());

    // A folder opens as a list; a folder in it opens another beside it when it is pointed at.
    point_at(&mut app, Hit::Place(At::Item(1)));
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(labels(&app, 0), ["Inner", "Deeper"]);
    point_at(&mut app, Hit::Place(At::Pop(0, Some(1))));
    assert_eq!((app.places.pops.len(), labels(&app, 1)), (2, vec!["Deepest".to_string()]));
    let inside = place_of(&mut app, Hit::Place(At::Pop(1, Some(0))));
    assert_eq!(seen(&mut app, inside.0 + 60.0, inside.1 - 3.0), Color::WHITE, "the list is drawn over the page");
    // The arrows and Enter work in the lists; Escape closes the one in front.
    key(&mut app, "Escape");
    assert_eq!((app.places.pops.len(), app.places.pops[0].at), (1, Some(1)));
    key(&mut app, "ArrowRight");
    assert_eq!((app.places.pops.len(), app.places.pops[1].at), (2, Some(0)));
    key(&mut app, "Enter");
    assert!(app.places.pops.is_empty());
    arrive(&mut app);
    assert_eq!(title(&app), "A");

    // "Other bookmarks" stands at the end of the bar; a press elsewhere puts its list away.
    point_at(&mut app, Hit::Place(At::Other));
    click(&mut app, MouseButton::Left);
    assert_eq!(labels(&app, 0), ["Elsewhere"]);
    point(&mut app, 450.0, 400.0);
    click(&mut app, MouseButton::Left);
    assert!(app.places.pops.is_empty() && !app.pressing, "and the press is not one on the page");

    // The other button on a bookmark opens a menu for it.
    point(&mut app, bee.0, bee.1);
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0), ["Open", "Open in new tab", "Open in new window", "Open in private window", "", "Edit\u{2026}", "Delete", "", "New folder\u{2026}"]);
    point_at(&mut app, Hit::Place(At::Pop(0, Some(3))));
    click(&mut app, MouseButton::Left);
    assert_eq!(app.places.spawned, [format!("private {second}")]);
    // Edit opens the bubble, with the address as well as the name.
    point(&mut app, bee.0, bee.1);
    click(&mut app, MouseButton::Right);
    for _ in 0..5 {
        key(&mut app, "ArrowDown");
    }
    key(&mut app, "Enter");
    let fields: Vec<(&str, String)> = app.places.bubble.as_ref().unwrap().fields.clone();
    assert_eq!(fields, [("Name", "Bee".to_string()), ("Address", second.to_string())]);
    typed(&mut app, "Wasp");
    key(&mut app, "Enter");
    assert_eq!(on_bar(&app), ["Wasp", "Folder"]);
    // Delete takes it off the bar, and says how to have it back.
    point(&mut app, bee.0, bee.1);
    click(&mut app, MouseButton::Right);
    for _ in 0..6 {
        key(&mut app, "ArrowDown");
    }
    key(&mut app, "Enter");
    assert_eq!(on_bar(&app), ["Folder"]);
    assert!(app.notice.as_ref().is_some_and(|n| n.0.contains("Wasp")));
    // The menu of the bar itself, on an empty place of it.
    point_at(&mut app, Hit::Place(At::Strip));
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0)[..2], ["Bookmark this page\u{2026}", "New folder\u{2026}"]);
    key(&mut app, "Escape");
    assert!(app.places.pops.is_empty());

    // A bookmark dragged along the bar is moved to where it is let go.
    places::change(|t, now| {
        t.add(BAR, None, "One", Some("https://one.example/"), now);
        t.add(BAR, None, "Two", Some("https://two.example/"), now);
    });
    let (to, from) = (place_of(&mut app, Hit::Place(At::Item(0))), place_of(&mut app, Hit::Place(At::Item(2))));
    point(&mut app, from.0, from.1);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    point(&mut app, to.0 - 20.0, to.1);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(on_bar(&app), ["Two", "Folder", "One"]);
    assert!(app.tabs[0].loading.is_none(), "it is not gone to as well");
    // Let go on a folder, it goes into it.
    let (from, to) = (place_of(&mut app, Hit::Place(At::Item(0))), place_of(&mut app, Hit::Place(At::Item(1))));
    point(&mut app, from.0, from.1);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    point(&mut app, to.0, to.1);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(on_bar(&app), ["Folder", "One"]);
    point_at(&mut app, Hit::Place(At::Item(0)));
    click(&mut app, MouseButton::Left);
    assert_eq!(labels(&app, 0), ["Inner", "Deeper", "Two"]);
    // The other button in a list opens the menu of what is under it, a folder too.
    point_at(&mut app, Hit::Place(At::Pop(0, Some(1))));
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0)[0], "Open all (1)");
    key(&mut app, "Escape");

    // What does not fit is behind the chevron at the end.
    places::change(|t, now| {
        for i in 0..30 {
            t.add(BAR, None, &format!("Bookmark number {i}"), Some(&format!("https://n{i}.example/")), now);
        }
    });
    point_at(&mut app, Hit::Place(At::More));
    click(&mut app, MouseButton::Left);
    let rest = labels(&app, 0);
    assert!(rest.len() > 15 && rest.len() < 33 && rest.last().unwrap() == "Bookmark number 29", "{rest:?}");
    // A list longer than the window is rolled with the wheel.
    places::change(|t, now| {
        for i in 0..40 {
            t.add(OTHER, None, &format!("Other {i}"), Some(&format!("https://o{i}.example/")), now);
        }
    });
    key(&mut app, "Escape");
    point_at(&mut app, Hit::Place(At::Other));
    click(&mut app, MouseButton::Left);
    assert_eq!(labels(&app, 0).len(), 41);
    let low = (0..app.canvas.h).rev().find_map(|y| match app.hit(app.canvas.w as f32 - 60.0, y as f32) {
        Hit::Place(At::Pop(0, Some(row))) => Some(row),
        _ => None,
    });
    assert!(low.is_some_and(|row| row < 40), "{low:?}");
    key(&mut app, "End");
    assert_eq!(app.places.pops[0].at, Some(40));
    let last = point_at(&mut app, Hit::Place(At::Pop(0, Some(40))));
    wheel(&mut app, 1.0);
    assert_ne!(app.hit(last.0, last.1), Hit::Place(At::Pop(0, Some(40))));
    key(&mut app, "Escape");

    // The bar is put away again from the View menu's entry.
    assert_eq!(Act::MarksBar.label(&app.state()), "Hide bookmarks bar");
    assert!(!app.run(Act::MarksBar));
    assert_eq!((app.places.shown, app.chrome()), (false, 108.0));
}

#[test]
fn a_bookmark_is_named_and_filed_from_its_bubble() {
    let first = site("bubble", &[("a.html", A), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = window(first.clone());
    let work = places::change(|t, now| t.add(OTHER, None, "Work", None, now)).flatten().unwrap();
    key(&mut app, "Ctrl+d");
    let shown = app.places.bubble.as_ref().map(|b| (b.fields[0].1.clone(), b.folder.1.clone())).unwrap();
    assert_eq!(shown, ("A".to_string(), "Bookmarks bar".to_string()));
    assert_eq!(seen(&mut app, 700.0, 148.0), Color::WHITE, "the bubble hangs from the end of the field");
    assert_eq!(app.hit(700.0, 148.0), Hit::Place(At::Bubble(255)));
    // What is typed takes the place of the name, which was selected; the caret can go back into it.
    typed(&mut app, "Alpha");
    key(&mut app, "Home");
    typed(&mut app, "The ");
    // The folder is chosen from a list of them all.
    key(&mut app, "Tab");
    key(&mut app, "Enter");
    assert_eq!(labels(&app, 0), ["Bookmarks bar", "Other bookmarks", "Work"]);
    key(&mut app, "ArrowDown");
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    assert!(app.places.pops.is_empty());
    assert_eq!(app.places.bubble.as_ref().unwrap().folder, (work, "Work".to_string()));
    key(&mut app, "Tab");
    key(&mut app, "Tab");
    key(&mut app, "Enter");
    assert!(app.places.bubble.is_none());
    let kept = places::with(|s| s.tree.find(work).unwrap().kids.iter().map(|k| (k.title.clone(), k.url.clone().unwrap())).collect::<Vec<_>>());
    assert_eq!(kept, [("The Alpha".to_string(), first.to_string())]);
    assert!(app.tabs[0].marked && on_bar(&app).is_empty());
    // On a page that is a bookmark the bubble edits it; Remove, pressed, takes it out.
    assert_eq!(Act::Mark.label(&app.state()), "Edit this bookmark\u{2026}");
    key(&mut app, "Ctrl+d");
    point_at(&mut app, Hit::Place(At::Bubble(2)));
    click(&mut app, MouseButton::Left);
    assert!(app.places.bubble.is_none() && !places::marked(&first) && !app.tabs[0].marked);

    // Ctrl+Shift+D puts every tab's page in a new folder, which the bubble names.
    app.new_tab();
    app.load(second.clone(), true);
    arrive(&mut app);
    key(&mut app, "Ctrl+Shift+d");
    let (id, name) = app.places.bubble.as_ref().map(|b| (b.id, b.fields[0].1.clone())).unwrap();
    assert!(name.starts_with("Tabs of 2"), "{name}");
    typed(&mut app, "Both");
    // A press outside the bubble puts it away and keeps what it says.
    point(&mut app, 300.0, 500.0);
    click(&mut app, MouseButton::Left);
    assert!(app.places.bubble.is_none());
    let folder = places::with(|s| s.tree.find(id).map(|f| (f.title.clone(), f.kids.iter().map(|k| k.title.clone()).collect::<Vec<_>>())));
    assert_eq!(folder, Some(("Both".to_string(), vec!["A".to_string(), "B".to_string()])));
    assert_eq!(on_bar(&app), ["Both"]);
    assert!(app.tabs[0].marked && app.tabs[1].marked, "both pages are bookmarks now");
    // Escape leaves a name as it was.
    key(&mut app, "Ctrl+d");
    typed(&mut app, "Changed");
    key(&mut app, "Escape");
    assert_eq!(places::with(|s| s.tree.by_url(second.as_str()).map(|n| n.title.clone())), Some("B".to_string()));
}

#[test]
fn the_address_field_offers_places_and_is_edited_at_the_caret() {
    use omnibox::Kind;
    let first = site("offers", &[("a.html", A), ("c.html", "<!DOCTYPE html><title>C</title>c"), ("z.html", "<!DOCTYPE html><title>Zebra crossing</title>z")]);
    let (cee, zebra) = (first.join("c.html").unwrap(), first.join("z.html").unwrap());
    let mut app = window(first.clone());
    let (guide, other) = ("https://docs.example.org/guide", "https://other.example/");
    for (address, name) in [(guide, "The guide"), (cee.as_str(), "Docs of C"), (other, "Docs elsewhere"), (guide, "The guide")] {
        places::visit(&Url::parse(address).unwrap());
        places::name(&Url::parse(address).unwrap(), name);
    }
    places::change(|t, now| t.add(BAR, None, "Docs of C", Some(cee.as_str()), now));
    app.new_tab();
    app.load(zebra.clone(), true);
    arrive(&mut app);
    app.switch_tab(0);
    let rows = |a: &App| a.places.drop.as_ref().map(|d| d.rows.iter().map(|r| (r.kind.clone(), r.url.clone(), r.marked)).collect::<Vec<_>>()).unwrap_or_default();

    // What is typed is looked for at the beginnings of words in names and addresses: the place
    // gone to most first, then the bookmark; before them, what Enter does with the text as it stands.
    key(&mut app, "Ctrl+l");
    typed(&mut app, "doc");
    let search = omnibox::search_url("doc").to_string();
    assert_eq!(rows(&app), [(Kind::Search, search, false), (Kind::Place, guide.to_string(), false), (Kind::Place, cee.to_string(), true), (Kind::Place, other.to_string(), false)]);
    assert_eq!(app.hint.as_deref(), Some("s.example.org"), "and the address is still finished in the field");
    assert_eq!(seen(&mut app, 500.0, 108.0), Color::WHITE, "the list hangs under the field");
    assert_eq!(app.hit(500.0, 130.0), Hit::Place(At::Offer(0)));
    // Down and Tab go through the places offered, and the field shows the one in hand; Escape gives back what was typed.
    key(&mut app, "ArrowDown");
    assert_eq!(app.address, "doc");
    key(&mut app, "ArrowDown");
    assert_eq!((app.address.as_str(), app.hint.as_deref()), (guide, None));
    key(&mut app, "Tab");
    assert_eq!(app.address, cee.as_str());
    key(&mut app, "Shift+Tab");
    assert_eq!(app.address, guide);
    key(&mut app, "Escape");
    assert_eq!((app.address.as_str(), app.editing, app.places.drop.as_ref().and_then(|d| d.at)), ("doc", true, None));
    // Shift+Delete forgets the place in hand: it is not offered again.
    key(&mut app, "ArrowDown");
    key(&mut app, "ArrowDown");
    key(&mut app, "Shift+Delete");
    assert_eq!(rows(&app).iter().map(|r| r.1.as_str()).collect::<Vec<_>>()[1..], [cee.as_str(), other]);
    assert_eq!(app.address, cee.as_str(), "the next is in hand");
    assert!(places::with(|s| s.history.find(guide).is_none_or(|p| p.visits == 0)));
    // Enter goes to the one in hand, as to an address that was typed.
    key(&mut app, "Enter");
    assert!(!app.editing && app.places.drop.is_none());
    arrive(&mut app);
    assert_eq!(title(&app), "C");
    assert_eq!(last_visit(), Some((cee.to_string(), How::Typed)));

    // A page that is open in another tab is gone to there.
    key(&mut app, "Ctrl+l");
    typed(&mut app, "zeb");
    assert_eq!(rows(&app)[1], (Kind::Tab(1), zebra.to_string(), false));
    assert_eq!(rows(&app).len(), 2, "it is not offered twice");
    key(&mut app, "ArrowDown");
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    assert_eq!((app.active, app.editing, app.tabs[1].loading.is_none()), (1, false, true));
    // A press on a place offered goes there.
    app.switch_tab(0);
    key(&mut app, "Ctrl+l");
    typed(&mut app, "docs of");
    assert_eq!(rows(&app).iter().map(|r| r.1.as_str()).collect::<Vec<_>>()[1..], [cee.as_str()]);
    point_at(&mut app, Hit::Place(At::Offer(1)));
    assert_eq!(app.hover, Hit::Place(At::Offer(1)));
    click(&mut app, MouseButton::Left);
    assert_eq!(app.tabs[0].loading.as_ref().unwrap().url, cee);
    arrive(&mut app);
    // What looks like an address is gone to, with a search of the web for it offered last.
    key(&mut app, "Ctrl+l");
    typed(&mut app, "example.org");
    let kinds: Vec<Kind> = app.places.drop.as_ref().unwrap().rows.iter().map(|r| r.kind.clone()).collect();
    assert_eq!((kinds.first(), kinds.last()), (Some(&Kind::Go), Some(&Kind::Search)));

    // The line is edited where its caret is.
    key(&mut app, "Home");
    typed(&mut app, "www.");
    assert_eq!(app.address, "www.example.org");
    key(&mut app, "Ctrl+ArrowRight");
    typed(&mut app, "2");
    assert_eq!(app.address, "www.example2.org");
    key(&mut app, "End");
    key(&mut app, "Shift+Home");
    assert!(app.selected);
    typed(&mut app, "x");
    assert_eq!((app.address.as_str(), app.selected), ("x", false));
    key(&mut app, "Ctrl+z");
    assert_eq!(app.address, "www.example2.org");
    key(&mut app, "End");
    key(&mut app, "Ctrl+Shift+ArrowLeft");
    key(&mut app, "Delete");
    assert_eq!(app.address, "www.example2.");
    // A press puts the caret there; twice selects the word, which is then copied and typed over.
    let f = app.field();
    point(&mut app, f.0 + 34.0 + 6.0, 86.0);
    click(&mut app, MouseButton::Left);
    assert!(!app.selected && app.places.line.caret <= 1);
    click(&mut app, MouseButton::Left);
    assert_eq!(app.places.line.range(), (0, 3));
    key(&mut app, "Ctrl+c");
    assert_eq!(app.clip, "www");
    typed(&mut app, "ftp");
    assert_eq!(app.address, "ftp.example2.");
    // Held and moved, the pointer selects.
    point(&mut app, f.0 + 34.0 + 40.0, 86.0);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    point(&mut app, f.2 - 40.0, 86.0);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(app.places.line.range().1, app.address.len());
    assert!(app.places.line.picked());
    key(&mut app, "Escape");
    assert!(!app.editing && app.places.drop.is_none());
}

#[test]
fn closed_tabs_and_windows_are_opened_again() {
    let first = site("closed", &[("a.html", A), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = window(first.clone());
    // A second tab that has been to two places.
    app.new_tab();
    app.load(first.clone(), true);
    arrive(&mut app);
    app.load(second.clone(), true);
    arrive(&mut app);
    app.go(-1);
    arrive(&mut app);
    assert_eq!((app.tabs.len(), app.active, app.tabs[1].hist_pos), (2, 1, 0));
    key(&mut app, "Ctrl+w");
    assert_eq!((app.tabs.len(), app.places.closed.len()), (1, 1));
    // The right button on Back lists where the tab has been; the History menu lists what was closed.
    key(&mut app, "Alt+s");
    let rows = app.menu.as_ref().unwrap().rows.clone();
    let closed = rows.iter().position(|r| *r == Some(Act::Closed)).unwrap();
    while app.menu.as_ref().unwrap().at != Some(closed) {
        key(&mut app, "ArrowDown");
    }
    key(&mut app, "ArrowRight");
    assert!(app.menu.is_some(), "the menu stays open under its list");
    assert_eq!(labels(&app, 0), ["A"]);
    assert_eq!(app.places.pops[0].at, Some(0));
    // Left goes back to the menu; pointing at the entry opens the list again.
    key(&mut app, "ArrowLeft");
    assert!(app.places.pops.is_empty() && app.menu.is_some());
    let panel = app.panel().unwrap();
    point(&mut app, (panel.x0 + panel.x1) / 2.0, (panel.rows[closed].0 + panel.rows[closed].1) / 2.0);
    assert_eq!(app.places.pops.len(), 1);
    assert!(app.places.pops[0].rows[0].does == bar::Does::Tab(0));
    // Chosen, the tab is back where it was, with the places it could go on to.
    point_at(&mut app, Hit::Place(At::Pop(0, Some(0))));
    click(&mut app, MouseButton::Left);
    assert!(app.menu.is_none() && app.places.pops.is_empty());
    assert_eq!((app.tabs.len(), app.active, app.tabs[1].history.clone(), app.tabs[1].hist_pos), (2, 1, vec![first.clone(), second.clone()], 0));
    arrive(&mut app);
    assert_eq!(title(&app), "A");
    assert!(app.state().forward && app.places.closed.is_empty());
    // Ctrl+Shift+T does the same for the tab closed last.
    key(&mut app, "Ctrl+w");
    key(&mut app, "Ctrl+Shift+t");
    assert_eq!((app.tabs.len(), app.active), (2, 1));
    arrive(&mut app);
    // The list of where the tab has been: the other button on Forward.
    point(&mut app, 62.0, 86.0);
    assert_eq!(app.hover, Hit::Forward);
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0), ["B"]);
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[1].hist_pos), ("B", 1));
    point(&mut app, 26.0, 86.0);
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0), ["A"]);
    key(&mut app, "Escape");

    // A window that closes leaves its tabs written down; another window lists it, and opens it again.
    app.places_end();
    let mut next = window(first.clone());
    key(&mut next, "Alt+s");
    assert!(next.sub_open(Act::Closed, true));
    let label = labels(&next, 0);
    assert_eq!(label, ["Window of 2 tabs: B"]);
    let bar::Does::Window(at) = next.places.pops[0].rows[0].does.clone() else { panic!("not a window") };
    key(&mut next, "Enter");
    assert_eq!(next.places.spawned, [format!("reopen {at}")]);
    // The window that is opened for it takes the tabs back, each with where it had been.
    let mut again = window(Url::parse("about:blank").unwrap());
    again.restore_window(at);
    assert_eq!((again.tabs.len(), again.active), (2, 1));
    assert_eq!((again.tabs[1].history.clone(), again.tabs[1].hist_pos), (vec![first.clone(), second.clone()], 1));
    arrive(&mut again);
    assert_eq!(title(&again), "B");
    // It can be opened once only.
    key(&mut again, "Alt+s");
    assert!(again.sub_open(Act::Closed, true));
    assert_eq!(labels(&again, 0), ["Nothing was closed lately"]);
    key(&mut again, "Escape");
    key(&mut again, "Escape");
    // The places gone to lately are in the History menu too.
    key(&mut again, "Alt+s");
    assert!(again.sub_open(Act::Recent, true));
    let recent = labels(&again, 0);
    assert_eq!(recent.last().map(String::as_str), Some("Show all history"));
    assert!(recent.contains(&"B".to_string()) && recent.contains(&"A".to_string()), "{recent:?}");
}

#[test]
fn only_pages_that_were_really_gone_to_are_remembered() {
    let first = site("kept", &[("a.html", A), ("b.html", B)]);
    let mut app = window(first.clone());
    let seen_at = |u: &Url| places::with(|s| s.history.find(u.as_str()).map_or(0, |p| p.visits));
    assert_eq!((seen_at(&first), last_visit().map(|v| v.1)), (1, Some(How::Link)));
    // A page that is not there is not a place been to.
    let missing = first.join("missing.html").unwrap();
    app.load(missing.clone(), true);
    arrive(&mut app);
    assert_eq!(seen_at(&missing), 0);
    // Nor are the browser's own pages, or a page that is all in its address.
    for address in ["about:swish", "data:text/html,<title>D</title>d"] {
        app.load(Url::parse(address).unwrap(), true);
        arrive(&mut app);
    }
    assert_eq!(places::with(|s| s.history.visits.len()), 1);
    // Going back is not going there again; going there again is.
    for page in ["b.html", "a.html", "b.html"] {
        app.load(first.join(page).unwrap(), true);
        arrive(&mut app);
    }
    app.go(-1);
    arrive(&mut app);
    assert_eq!((seen_at(&first), places::with(|s| s.history.visits.len())), (2, 4));
    // A private window writes nothing down.
    places::set_private(true);
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    places::set_private(false);
    assert_eq!(places::with(|s| s.history.visits.len()), 4);
}
