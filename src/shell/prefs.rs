//! What the window does when a setting has changed, be it on the page of the settings, in a menu or
//! in another window. What is asked for only when it is needed (see `settings`) needs nothing here.

use super::*;
use crate::settings;

/// The settings that a window acts on by itself, as it last saw them.
pub(super) struct Prefs {
    stamp: u64,
    zoom: f32,
    pub dark: bool,
}

impl Prefs {
    pub(super) fn now() -> Prefs {
        Prefs { stamp: settings::stamp(), zoom: settings::zoom(), dark: settings::dark() }
    }
}

impl App {
    /// Take in what was set since the window last looked.
    pub(super) fn settings_tick(&mut self) {
        if settings::stamp() == self.prefs.stamp {
            return;
        }
        let was = std::mem::replace(&mut self.prefs, Prefs::now());
        self.session.continues = settings::get("start") == "continue";
        let bar = settings::on("bar");
        if bar != self.places.shown {
            self.show_bar(bar);
        }
        if was.zoom != self.prefs.zoom {
            // A page that the user has made larger or smaller stays so.
            for i in 0..self.tabs.len() {
                if (self.tabs[i].zoom - was.zoom).abs() < 0.001 {
                    self.tabs[i].zoom = self.prefs.zoom;
                    self.send_view(i);
                }
            }
        }
        if was.dark != self.prefs.dark {
            self.tabs.iter().for_each(|t| t.remote.send(Cmd::Relight));
        }
        self.redraw();
    }

    /// Show the bookmarks bar, or put it away.
    pub(super) fn show_bar(&mut self, on: bool) {
        self.places.shown = on;
        self.places.seen = None;
        for i in 0..self.tabs.len() {
            self.send_view(i);
        }
    }
}
