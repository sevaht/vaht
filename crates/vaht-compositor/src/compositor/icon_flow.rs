//! Finding icons in the background, and warming the fonts and menu icons.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Compositor;
use crate::mailbox::Mailbox;

impl Compositor {
    /// Watches the directories of desktop entries.
    ///
    /// A program installed or an entry edited while vaht runs shows its icon
    /// without a reload.
    pub(crate) fn watch_desktop_entries(&mut self) {
        match crate::entry_watch::EntryWatch::start(
            &self.loop_handle,
            &self.ledger,
            self.icons.data_directories(),
        ) {
            Ok(watch) => self.entry_watch = Some(watch),
            Err(error) => tracing::debug!(
                error = &error as &dyn std::error::Error,
                "not watching the desktop entries; a reload looks at them again"
            ),
        }
    }

    /// Forgets what the icon store found, and has the taskbars look again.
    ///
    /// Icons and entries installed or changed since then show.
    pub(crate) fn forget_desktop_entries(&mut self) {
        self.icons.forget();
        self.warm_menu_icons();
        for taskbar in self.taskbars.iter_mut() {
            taskbar.forget_icons();
        }
        self.schedule_render();
    }

    /// Returns an icon store that finds icons on a thread of its own, in the
    /// icon theme `theme` if given, else the GTK settings files'.
    ///
    /// It has the compositor look at what it found, once for any number of
    /// icons found together.
    pub(crate) fn icons_in_background(
        mailbox: &Mailbox,
        theme: Option<String>,
    ) -> vaht_ui::IconStore {
        let is_posted = Arc::new(AtomicBool::new(false));
        let mailbox = mailbox.clone();
        let mut store = vaht_ui::IconStore::from_environment();
        store.set_theme(theme);
        store.in_background(move || {
            if !is_posted.swap(true, Ordering::AcqRel) {
                let is_posted = Arc::clone(&is_posted);
                mailbox.post("icons found", move |state| {
                    is_posted.store(false, Ordering::Release);
                    state.icons_arrived();
                });
            }
        })
    }

    /// Takes in the icons the store's thread found, and has what shows them
    /// show them.
    ///
    /// That is the taskbars, and window frames, which look their icons up as
    /// they are painted.
    pub(crate) fn icons_arrived(&mut self) {
        if self.icons.receive() {
            for taskbar in self.taskbars.iter_mut() {
                taskbar.forget_icons();
            }
            // An open menu is made with the icons found when it opened.
            if let Some(snapshot) = self.menus.snapshot() {
                self.reopen_menus(&snapshot);
            }
            self.schedule_render();
        } else {
            // Nothing found, but the work is done: a pass reports what waited
            // for that.
            self.schedule_capture_render();
        }
    }

    /// Lays text out once in each typeface the styles use.
    ///
    /// So the first use of each is not paid for by a frame or a tooltip.
    pub(crate) fn warm_fonts(&mut self) {
        for style in self.config.looks.styles() {
            self.typesetter.warm(&style.fonts());
        }
    }

    /// Has the store start finding the icons the menus show, so they are there
    /// when a menu opens.
    ///
    /// A menu is made with the icons found by then.
    pub(crate) fn warm_menu_icons(&mut self) {
        self.named_icons_for_menus((&[], &[]), self.pointer_location());
    }
}
