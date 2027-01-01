//! Stopping what a tab is loading: the button that reloads the page is the one that stops it while
//! there is something to stop, and so are Escape and the View menu. The page's thread breaks it off
//! (see `halt`); here the tab is put back to where it was if nothing came of it.

use super::*;
use std::time::{Duration, Instant};

const STOPPING: &str = "Stopping";

impl Tab {
    /// Is there something to stop?
    pub(super) fn busy(&self) -> bool {
        self.loading.as_ref().map_or(self.filling, |l| l.stage != STOPPING && l.url.scheme() != "about")
    }

    /// The page's thread says what it is doing. Once it is to stop, that is all there is to say.
    pub(super) fn doing(&mut self, stage: &'static str) {
        if let Some(l) = self.loading.as_mut().filter(|l| l.stage != STOPPING) {
            l.stage = stage;
        }
    }

    /// Was there something to stop until just now? Whoever goes for the button then does not mean to reload.
    pub(super) fn just_there(&self) -> bool {
        self.ended.is_some_and(|t| t.elapsed() < Duration::from_millis(300))
    }
}

impl App {
    /// Stop what the tab on show is loading, or what its page still waits for.
    pub(super) fn stop(&mut self) {
        let tab = &mut self.tabs[self.active];
        if !tab.busy() {
            return;
        }
        tab.remote.stop();
        tab.doing(STOPPING);
        tab.filling = false;
        tab.ended = (self.hover == Hit::Reload).then(Instant::now);
        // A script that waits for the user is answered as if they had turned its question down.
        if self.tabs[self.active].dialog.is_some() {
            self.dialog_answer(false);
        }
        self.redraw();
    }

    /// The load asked for last is over without a page of its own: the one on show stays.
    pub(super) fn came_to_nothing(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        tab.loading = None;
        if let Some((id, url, push)) = tab.back_again() {
            // Meanwhile the page of an earlier load has come. It is there after all.
            let latest = std::mem::replace(&mut tab.load_id, id);
            self.note(i, Note::Loaded { id, url, push });
            self.tabs[i].load_id = latest;
        }
        if i == self.active && !self.editing {
            self.sync_address();
        }
        self.redraw();
    }
}
