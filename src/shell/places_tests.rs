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
    assert_eq!(labels(&app, 0), ["Open", "Open in new tab", "Open in new window", "Open in private window", "", "Edit\u{2026}", "Delete", "", "New folder\u{2026}", "New separator", "", "Cut", "Copy", "Paste"]);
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
    assert_eq!(fields, [("Name", "Bee".to_string()), ("Address", second.to_string()), ("Tags", String::new()), ("Keyword", String::new())]);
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
    // Its tags come next; the folder is chosen from a list of them all.
    key(&mut app, "Tab");
    typed(&mut app, "greek, first");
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
    assert_eq!(places::with(|s| s.tree.by_url(first.as_str()).unwrap().tags.clone()), ["greek", "first"]);
    assert!(app.tabs[0].marked && on_bar(&app).is_empty());
    // On a page that is a bookmark the bubble edits it; Remove, pressed, takes it out.
    assert_eq!(Act::Mark.label(&app.state()), "Edit this bookmark\u{2026}");
    key(&mut app, "Ctrl+d");
    point_at(&mut app, Hit::Place(At::Bubble(3)));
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
    assert_eq!(labels(&app, 0), ["B", "", "Show all history"]);
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[1].hist_pos), ("B", 1));
    point(&mut app, 26.0, 86.0);
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0), ["A", "", "Show all history"]);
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
    let mut again = started(Some(&at.to_string()));
    assert_eq!((again.tabs.len(), again.active), (2, 1));
    assert_eq!((again.tabs[1].history.clone(), again.tabs[1].hist_pos), (vec![first.clone(), second.clone()], 1));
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

/// Press the main button at one place and let it go at another, by way of a point between.
fn drag(app: &mut App, from: (f32, f32), to: (f32, f32)) {
    point(app, from.0, from.1);
    button(app, ElementState::Pressed, MouseButton::Left);
    point(app, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    point(app, to.0, to.1);
}

/// Where a row of an open list is: its middle, and its top.
fn row_of(app: &mut App, level: usize, row: usize) -> ((f32, f32), f32) {
    let at = place_of(app, Hit::Place(At::Pop(level, Some(row))));
    let mut y = at.1;
    while app.hit(at.0, y - 1.0) == Hit::Place(At::Pop(level, Some(row))) {
        y -= 1.0;
    }
    ((at.0, y + 14.0), y)
}

fn names_in(folder: u64) -> Vec<String> {
    places::with(|s| s.tree.find(folder).unwrap().kids.iter().map(|k| k.title.clone()).collect())
}

#[test]
fn bookmarks_are_dragged_into_lists_and_out_of_them() {
    let first = site("drag", &[("a.html", "<!DOCTYPE html><title>A</title><body style='margin:0'><a href='b.html' style='display:block;height:200px'>to b</a>"), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = window(first.clone());
    let (folder, deep) = places::change(|t, now| {
        let folder = t.add(BAR, None, "Folder", None, now).unwrap();
        for name in ["One", "Two", "Three"] {
            t.add(folder, None, name, Some(&format!("https://{name}.example/")), now);
        }
        let deep = t.add(folder, None, "Deep", None, now).unwrap();
        t.add(BAR, None, "Loose", Some("https://loose.example/"), now);
        (folder, deep)
    })
    .unwrap();
    app.run(Act::MarksBar);
    let open = |app: &mut App| {
        point_at(app, Hit::Place(At::Item(0)));
        click(app, MouseButton::Left);
    };
    // Within a list: let go in the upper half of a row, it goes before it. The list stays, in the new order.
    open(&mut app);
    let (three, one) = (row_of(&mut app, 0, 2).0, row_of(&mut app, 0, 0));
    drag(&mut app, three, (one.0 .0, one.1 + 3.0));
    assert_eq!(seen(&mut app, one.0 .0, one.1), EMBER, "a line shows where it will land");
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((names_in(folder), labels(&app, 0)), (vec!["Three".into(), "One".into(), "Two".into(), "Deep".into()], vec!["Three".into(), "One".into(), "Two".into(), "Deep".to_string()]));
    assert!(app.tabs[0].loading.is_none(), "what was dragged is not gone to");
    // Into a folder of the list, which opens beside it.
    let (two, into) = (row_of(&mut app, 0, 2).0, row_of(&mut app, 0, 3).0);
    drag(&mut app, two, into);
    assert_eq!(app.places.pops.len(), 2);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((names_in(folder).len(), names_in(deep)), (3, vec!["Two".to_string()]));
    // A folder does not go into itself, and Escape leaves everything where it was.
    let (from, at) = (row_of(&mut app, 0, 2).0, row_of(&mut app, 1, 0).0);
    drag(&mut app, from, at);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((names_in(folder).len(), names_in(deep).len()), (3, 1));
    let one = row_of(&mut app, 0, 1).0;
    drag(&mut app, one, (one.0, one.1 - 24.0));
    key(&mut app, "Escape");
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(names_in(folder)[..2], ["Three", "One"]);
    key(&mut app, "Escape");
    key(&mut app, "Escape");
    // Out of a list onto the bar; and from the bar into a folder, whose list opens on the way.
    open(&mut app);
    let (three, loose) = (row_of(&mut app, 0, 0).0, place_of(&mut app, Hit::Place(At::Item(1))));
    drag(&mut app, three, (loose.0 + 200.0, loose.1));
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((on_bar(&app), app.places.pops.len()), (vec!["Folder".into(), "Loose".into(), "Three".to_string()], 0));
    let (loose, over) = (place_of(&mut app, Hit::Place(At::Item(1))), place_of(&mut app, Hit::Place(At::Item(0))));
    drag(&mut app, loose, over);
    assert_eq!(labels(&app, 0), ["One", "Deep"]);
    let last = row_of(&mut app, 0, 1);
    point(&mut app, last.0 .0, last.1 + 26.0);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((names_in(folder), on_bar(&app)), (vec!["One".into(), "Deep".into(), "Loose".into()], vec!["Folder".into(), "Three".to_string()]));
    app.pops_close();

    // A link of the page: the bubble opens to name the new bookmark, and the link is not followed.
    over_link(&mut app, &second);
    let from = app.cursor;
    drag(&mut app, from, (600.0, 122.0));
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert!(!app.pressing, "the page has heard that the button came up");
    assert_eq!((app.places.items.len(), app.places.items[2].url.as_deref()), (3, Some(second.as_str())));
    typed(&mut app, "Bee");
    key(&mut app, "Enter");
    assert_eq!(on_bar(&app), ["Folder", "Three", "Bee"]);
    assert!(app.tabs[0].loading.is_none() && app.tabs[0].url.as_ref() == Some(&first));
    // The page on show, by the sign before its address. A press there is still one on the field.
    let f = app.field();
    let first_place = place_of(&mut app, Hit::Place(At::Item(0))).0 - 30.0;
    drag(&mut app, (f.0 + 16.0, 86.0), (first_place.max(8.0), 122.0));
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((on_bar(&app)[0].as_str(), app.places.items[0].url.as_deref(), app.tabs[0].marked, app.editing), ("A", Some(first.as_str()), true, false));
    key(&mut app, "Escape");
    point(&mut app, f.0 + 16.0, 86.0);
    click(&mut app, MouseButton::Left);
    assert!(app.editing);
}

/// Move the pointer onto the link at the top of the page, and wait for the page to say what it is.
fn over_link(app: &mut App, to: &Url) {
    over(app, 300.0, 100.0);
    until(app, "the link under the pointer", |a| a.tabs[a.active].link.as_ref() == Some(to));
}

#[test]
fn the_bar_is_used_from_the_keys_and_opens_things_aside() {
    let first = site("barkeys", &[("a.html", A), ("b.html", B)]);
    let second = first.join("b.html").unwrap();
    let mut app = window(first.clone());
    places::change(|t, now| {
        let folder = t.add(BAR, None, "Folder", None, now).unwrap();
        t.add(folder, None, "Zed", Some(second.as_str()), now);
        t.add(folder, None, "Ada", Some(first.as_str()), now);
        t.add(folder, None, "Run", Some("javascript:document.title='Ran'"), now);
        t.add(BAR, None, "Bee", Some(second.as_str()), now);
    });
    app.run(Act::MarksBar);
    // F6 goes to the address, to the bar, and back to the page.
    key(&mut app, "F6");
    assert!(app.editing && app.places.keys.is_none());
    key(&mut app, "F6");
    assert_eq!((app.editing, app.places.keys), (false, Some(0)));
    key(&mut app, "F6");
    assert_eq!((app.editing, app.places.keys), (false, None));
    key(&mut app, "F6");
    key(&mut app, "F6");
    key(&mut app, "ArrowDown");
    assert_eq!((labels(&app, 0), app.places.pops[0].at), (vec!["Zed".into(), "Ada".into(), "Run".to_string()], Some(0)));
    key(&mut app, "Escape");
    key(&mut app, "ArrowLeft");
    assert_eq!(app.places.keys, Some(1), "round to the other end");
    key(&mut app, "Enter");
    assert_eq!(app.places.keys, None);
    arrive(&mut app);
    assert_eq!(title(&app), "B");
    // The middle button on a folder opens what is in it, the script left out; its menu puts it in order.
    let folder = point_at(&mut app, Hit::Place(At::Item(0)));
    click(&mut app, MouseButton::Middle);
    let opening: Vec<Url> = app.tabs[1..].iter().map(|t| t.loading.as_ref().unwrap().url.clone()).collect();
    assert_eq!(opening, [second.clone(), first.clone()]);
    until(&mut app, "the tabs behind", |a| a.tabs.iter().all(|t| t.loading.is_none()));
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0)[0], "Open all (2)");
    let sort = labels(&app, 0).iter().position(|l| l == "Sort by name").unwrap();
    point_at(&mut app, Hit::Place(At::Pop(0, Some(sort))));
    click(&mut app, MouseButton::Left);
    assert_eq!(names_in(app.places.items[0].id), ["Ada", "Run", "Zed"]);
    // Copied from a menu and pasted into the folder; an address on the clipboard can be pasted too.
    let menu = |app: &mut App, at: (f32, f32), what: &str| {
        point(app, at.0, at.1);
        click(app, MouseButton::Right);
        let row = labels(app, 0).iter().position(|l| l == what).unwrap();
        point_at(app, Hit::Place(At::Pop(0, Some(row))));
        click(app, MouseButton::Left);
    };
    let bee = place_of(&mut app, Hit::Place(At::Item(1)));
    menu(&mut app, bee, "Copy");
    assert_eq!(app.clip, second.as_str());
    menu(&mut app, folder, "Paste");
    assert_eq!(names_in(app.places.items[0].id), ["Ada", "Run", "Zed", "Bee"]);
    app.clip = "https://pasted.example/page".to_string();
    menu(&mut app, folder, "Paste");
    assert_eq!(names_in(app.places.items[0].id)[4], "pasted.example/page");
    menu(&mut app, bee, "Cut");
    assert_eq!(on_bar(&app), ["Folder"]);
    // Back, with the middle button, opens where the tab was in another.
    point(&mut app, 26.0, 86.0);
    let n = app.tabs.len();
    click(&mut app, MouseButton::Middle);
    assert_eq!((app.tabs.len(), app.active, app.tabs[n].loading.as_ref().unwrap().url.clone()), (n + 1, 0, first.clone()));
    assert_eq!(app.tabs[0].hist_pos, 1, "and this one stays where it is");
}

#[test]
fn a_keyword_goes_to_its_bookmark_with_the_words_filled_in() {
    use omnibox::Kind;
    let first = site("keyword", &[("a.html", A)]);
    let mut app = window(first.clone());
    places::visit(&Url::parse("https://www.example.org/").unwrap());
    places::change(|t, now| {
        let id = t.add(OTHER, None, "Find a page", Some("https://find.example/?q=%s"), now).unwrap();
        t.set_keyword(id, "w");
        let js = t.add(OTHER, None, "Gadget", Some("javascript:document.title='Ran'"), now).unwrap();
        t.set_keyword(js, "g");
    });
    key(&mut app, "Ctrl+l");
    typed(&mut app, "w");
    assert_eq!(app.hint, None, "the keyword is not finished to an address");
    typed(&mut app, " cats & dogs");
    let row = app.places.drop.as_ref().unwrap().rows[0].clone();
    assert_eq!((row.kind, row.title.as_str(), row.url.as_str()), (Kind::Keyword, "Find a page", "https://find.example/?q=cats%20%26%20dogs"));
    key(&mut app, "Enter");
    assert_eq!(app.tabs[0].loading.as_ref().unwrap().url.as_str(), "https://find.example/?q=cats%20%26%20dogs");
    // A script is not among what is offered, by its name, its address or a keyword.
    for text in ["gadget", "g", "g x", "javascript", "document.title"] {
        key(&mut app, "Ctrl+l");
        typed(&mut app, text);
        assert!(app.places.drop.as_ref().unwrap().rows.iter().all(|r| !r.url.starts_with("javascript:")), "{text}");
        assert!(app.hint.is_none());
        key(&mut app, "Escape");
    }
}

#[test]
fn a_script_runs_only_when_it_is_chosen_and_only_in_a_page_of_the_web() {
    let first = site("script", &[("a.html", A), ("b.html", B)]);
    let mut app = window(first.clone());
    let code = "javascript:void(document.title='Ran%20'+location.pathname.slice(-6))";
    places::change(|t, now| {
        t.add(BAR, None, "Gadget", Some(code), now);
        let folder = t.add(BAR, None, "Folder", None, now).unwrap();
        t.add(folder, None, "Inside", Some(code), now);
    });
    app.run(Act::MarksBar);
    let ran = |app: &mut App| {
        // What was sent to the page before this question has been done once it is answered.
        let end = std::time::Instant::now() + std::time::Duration::from_millis(400);
        while std::time::Instant::now() < end {
            app.read_notes();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        app.tabs.iter().any(|t| t.title.starts_with("Ran"))
    };
    // Not with the middle button, by opening all, or by going to it like a page.
    let gadget = point_at(&mut app, Hit::Place(At::Item(0)));
    click(&mut app, MouseButton::Middle);
    point_at(&mut app, Hit::Place(At::Item(1)));
    click(&mut app, MouseButton::Middle);
    assert_eq!((app.tabs.len(), ran(&mut app)), (1, false));
    // Its menu offers to run it and to open it nowhere.
    point(&mut app, gadget.0, gadget.1);
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0)[..3], ["Run in this page", "", "Edit\u{2026}"]);
    key(&mut app, "Escape");
    // Chosen from the bar, a list or the menu, it runs in the page on show, which stays.
    click(&mut app, MouseButton::Left);
    until(&mut app, "the script from the bar", |a| title(a) == "Ran a.html");
    assert_eq!((app.tabs[0].url.as_ref(), app.tabs[0].history.len()), (Some(&first), 1));
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    point_at(&mut app, Hit::Place(At::Item(1)));
    click(&mut app, MouseButton::Left);
    point_at(&mut app, Hit::Place(At::Pop(0, Some(0))));
    click(&mut app, MouseButton::Left);
    until(&mut app, "the script from a list", |a| title(a) == "Ran b.html");
    // In the browser's own pages, a page that is all in its address and a page that did not come, it does not run.
    for address in ["about:bookmarks", "about:history", "about:blank", "about:swish", "data:text/html,<title>D</title>d", first.join("gone.html").unwrap().as_str()] {
        app.load(Url::parse(address).unwrap(), true);
        arrive(&mut app);
        app.notice = None;
        point(&mut app, gadget.0, gadget.1);
        click(&mut app, MouseButton::Left);
        until(&mut app, "word that it does not run there", |a| a.notice.as_ref().is_some_and(|n| n.0 == places::NO_PAGE));
        assert!(!ran(&mut app), "{address}");
    }
    // While another page is on its way it is not clear which page is meant.
    app.load(first.clone(), true);
    app.notice = None;
    click(&mut app, MouseButton::Left);
    assert!(app.notice.is_some());
    arrive(&mut app);
    assert!(!ran(&mut app) && title(&app) == "A");
    // Loaded as an address, as at the start, in a tab, or from a window that was closed, it is no page and does nothing.
    let js = Url::parse(code).unwrap();
    app.load(js.clone(), true);
    arrive(&mut app);
    assert!(!ran(&mut app));
    let mut fresh = window(js.clone());
    assert!(!ran(&mut fresh));
    app.load(first.clone(), true);
    arrive(&mut app);
    app.note(0, Note::OpenTab(js));
    until(&mut app, "the other tab", |a| a.tabs.iter().all(|t| t.loading.is_none()));
    assert!(!ran(&mut app) && title(&app) == "A");
}

#[test]
fn what_a_script_writes_is_shown_in_place_of_the_page() {
    let first = site("written", &[("a.html", A), ("b.html", B)]);
    let mut app = window(first.clone());
    places::change(|t, now| {
        t.add(BAR, None, "Writes", Some("javascript:'<title>Mine</title><p>'+document.title+'<p style=height:3000px>'"), now);
        t.add(BAR, None, "Counts", Some("javascript:document.body.append('more'),7"), now);
    });
    app.run(Act::MarksBar);
    let visits = places::with(|s| s.history.visits.len());
    let writes = point_at(&mut app, Hit::Place(At::Item(0)));
    click(&mut app, MouseButton::Left);
    until(&mut app, "what the script wrote", |a| title(a) == "Mine" && a.tabs[0].height > 2900.0);
    // It is at the same place, and no place of its own.
    let tab = &app.tabs[0];
    assert_eq!((tab.url.as_ref(), tab.history.len(), tab.hist_pos, tab.scroll, tab.loading.is_none()), (Some(&first), 1, 0, 0.0, true));
    assert_eq!((app.address.as_str(), places::with(|s| s.history.visits.len())), (first.as_str(), visits));
    // Loaded again, the page is what its server sends.
    key(&mut app, "F5");
    arrive(&mut app);
    until(&mut app, "the page itself", |a| title(a) == "A");
    // So it is when it is come back to.
    point(&mut app, writes.0, writes.1);
    click(&mut app, MouseButton::Left);
    until(&mut app, "what the script wrote", |a| title(a) == "Mine");
    app.load(first.join("b.html").unwrap(), true);
    arrive(&mut app);
    until(&mut app, "the next page", |a| title(a) == "B");
    app.go(-1);
    arrive(&mut app);
    until(&mut app, "the page itself", |a| title(a) == "A");
    // What is no string changes nothing but what the script did.
    point_at(&mut app, Hit::Place(At::Item(1)));
    click(&mut app, MouseButton::Left);
    let end = std::time::Instant::now() + std::time::Duration::from_millis(300);
    while std::time::Instant::now() < end {
        app.read_notes();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!((title(&app), app.tabs[0].history.len()), ("A", 2));
}

#[test]
fn separators_stand_on_the_bar_and_in_the_lists() {
    let first = site("rules", &[("a.html", A)]);
    let mut app = window(first.clone());
    places::change(|t, now| {
        t.add(BAR, None, "One", Some("https://one.example/"), now);
        t.divide(BAR, None, now);
        t.add(BAR, None, "Two", Some("https://two.example/"), now);
        let folder = t.add(BAR, None, "Folder", None, now).unwrap();
        t.add(folder, None, "In", Some("https://in.example/"), now);
        t.divide(folder, None, now);
        t.add(folder, None, "Last", Some("https://last.example/"), now);
    });
    app.run(Act::MarksBar);
    let kinds = |app: &App| app.places.items.iter().map(|n| if n.rule { "-" } else { &n.title[..1] }).collect::<String>();
    // A press on one does nothing, with any button but the other, which opens its menu.
    let at = point_at(&mut app, Hit::Place(At::Item(1)));
    click(&mut app, MouseButton::Left);
    click(&mut app, MouseButton::Middle);
    assert_eq!((app.tabs.len(), app.tabs[0].loading.is_none(), app.places.pops.len()), (1, true, 0));
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0), ["Delete", "", "New folder\u{2026}", "New separator", "", "Cut", "Copy", "Paste"]);
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    assert_eq!(kinds(&app), "OTF");
    // A new one goes after what the menu was opened for.
    point_at(&mut app, Hit::Place(At::Item(1)));
    click(&mut app, MouseButton::Right);
    let row = labels(&app, 0).iter().position(|l| l == "New separator").unwrap();
    point_at(&mut app, Hit::Place(At::Pop(0, Some(row))));
    click(&mut app, MouseButton::Left);
    assert_eq!(kinds(&app), "OT-F");
    // It is dragged as a bookmark is.
    let from = place_of(&mut app, Hit::Place(At::Item(2)));
    drag(&mut app, from, (at.0 - 4.0, at.1));
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!(kinds(&app), "O-TF");
    // The keys pass over it: on the bar, and in a list.
    key(&mut app, "F6");
    key(&mut app, "F6");
    key(&mut app, "ArrowRight");
    key(&mut app, "ArrowRight");
    key(&mut app, "Enter");
    assert_eq!(labels(&app, 0), ["In", "", "Last"]);
    key(&mut app, "ArrowDown");
    assert_eq!(app.places.pops[0].at, Some(2));
    // In a list it has a menu too.
    point_at(&mut app, Hit::Place(At::Pop(0, Some(1))));
    click(&mut app, MouseButton::Left);
    assert_eq!(app.places.pops.len(), 1, "a press on it leaves the list open");
    click(&mut app, MouseButton::Right);
    assert_eq!(labels(&app, 0)[0], "Delete");
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    assert_eq!(places::with(|s| s.tree.roots[0].kids[3].kids.len()), 2);
}

#[test]
fn back_and_forward_held_open_their_lists() {
    let first = site("held", &[("a.html", A), ("b.html", B), ("c.html", "<title>C</title>c")]);
    let mut app = window(first.clone());
    for page in ["b.html", "c.html"] {
        app.load(first.join(page).unwrap(), true);
        arrive(&mut app);
        until(&mut app, "its name", |a| !title(a).is_empty());
    }
    let hold = |app: &mut App| {
        // (As if it had been held for as long as it takes.)
        app.places.hold.as_mut().unwrap().since -= std::time::Duration::from_secs(1);
        assert!(app.hold_tick().is_none());
    };
    point(&mut app, 26.0, 86.0);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    assert!(app.hold_tick().is_some() && app.places.pops.is_empty() && app.tabs[0].loading.is_none(), "not at once, and nothing is gone to yet");
    hold(&mut app);
    assert_eq!(labels(&app, 0), ["B", "A", "", "Show all history"]);
    // Let go where it is, the list stays; a row chosen goes that many steps.
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert_eq!((app.places.pops.len(), app.tabs[0].loading.is_none()), (1, true));
    key(&mut app, "ArrowDown");
    key(&mut app, "ArrowDown");
    key(&mut app, "Enter");
    arrive(&mut app);
    until(&mut app, "the first page", |a| title(a) == "A");
    assert_eq!((app.tabs[0].hist_pos, app.tabs[0].history.len()), (0, 3));
    // With nowhere to go back to there is no list.
    point(&mut app, 26.0, 86.0);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    assert!(app.places.hold.as_ref().is_none_or(|_| app.state().forward && !app.state().back));
    if app.places.hold.is_some() {
        hold(&mut app);
    }
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert!(app.places.pops.is_empty() && app.tabs[0].loading.is_none());
    // Forward, drawn down: the list opens at once, and a row is chosen by letting go on it.
    point(&mut app, 62.0, 86.0);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    point(&mut app, 62.0, 100.0);
    assert_eq!(labels(&app, 0), ["B", "C", "", "Show all history"]);
    point_at(&mut app, Hit::Place(At::Pop(0, Some(1))));
    button(&mut app, ElementState::Released, MouseButton::Left);
    arrive(&mut app);
    until(&mut app, "the last page", |a| title(a) == "C");
    assert_eq!(app.tabs[0].hist_pos, 2);
    // Let go somewhere else before the list is there, nothing comes of it.
    point(&mut app, 26.0, 86.0);
    button(&mut app, ElementState::Pressed, MouseButton::Left);
    point(&mut app, 400.0, 80.0);
    button(&mut app, ElementState::Released, MouseButton::Left);
    assert!(app.places.pops.is_empty() && app.tabs[0].loading.is_none());
    // A short press goes one step; with Ctrl, in a tab of its own.
    point(&mut app, 26.0, 86.0);
    click(&mut app, MouseButton::Left);
    arrive(&mut app);
    until(&mut app, "the page before", |a| title(a) == "B");
    // The end of the list leads to the whole history.
    click(&mut app, MouseButton::Right);
    key(&mut app, "End");
    key(&mut app, "Enter");
    arrive(&mut app);
    assert_eq!(app.tabs.last().unwrap().url.as_ref().map(Url::as_str), Some("about:history"));
}
