//! Showing the desktop, and putting back what was on it.
//!
//! `show-desktop` minimizes the windows shown; again, it restores those it
//! minimized, and no others, with the focus as it was. That is forgotten once
//! a window on the workspace has focus (restored, opened), as in Windows:
//! the next `show-desktop` then minimizes what is shown.

use super::{Window, WindowId, WindowManager, Workspace};

/// What showing the desktop hid on a workspace.
#[derive(Debug)]
struct HiddenWindows {
    /// The windows it minimized.
    windows: Vec<WindowId>,
    /// The one that had focus.
    focused: Option<WindowId>,
}

/// The workspaces whose desktop is shown, and what each hid.
#[derive(Debug, Default)]
pub(super) struct ShownDesktops(Vec<(Workspace, HiddenWindows)>);

impl ShownDesktops {
    /// Forgets what was hidden on `workspace`, and returns it.
    fn take(&mut self, workspace: Workspace) -> Option<HiddenWindows> {
        let index = self.0.iter().position(|(shown, _)| *shown == workspace)?;
        Some(self.0.swap_remove(index).1)
    }

    /// Forgets what was hidden on `workspace`: it is no longer to be put
    /// back.
    pub(super) fn forget(&mut self, workspace: Workspace) {
        self.take(workspace);
    }
}

/// What a program asks to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopView {
    /// The desktop, its windows minimized.
    Desktop,
    /// The windows again.
    Windows,
}

impl WindowManager {
    /// Minimizes every window shown, or, when none is because this did,
    /// restores those it minimized.
    pub(crate) fn show_desktop(&mut self) {
        let current = self.workspaces.current();
        let shown: Vec<WindowId> = self
            .windows
            .shown_top_down(current)
            .map(Window::id)
            .collect();
        if shown.is_empty() {
            self.put_windows_back(current);
            return;
        }
        let focused = self.focused();
        for &window in &shown {
            self.change_window(Some(window), |window| window.set_minimized(true));
        }
        self.desktops.forget(current);
        self.desktops.0.push((
            current,
            HiddenWindows {
                windows: shown,
                focused,
            },
        ));
        self.focus_most_recent();
    }

    /// Returns whether the desktop or its windows are showing.
    pub(crate) fn desktop_view(&self) -> DesktopView {
        let current = self.workspaces.current();
        let is_hidden_by_showing = self.desktops.0.iter().any(|(shown, _)| *shown == current);
        if is_hidden_by_showing && self.windows.shown_top_down(current).next().is_none() {
            DesktopView::Desktop
        } else {
            DesktopView::Windows
        }
    }

    /// Shows the desktop, or the windows showing it hid, as a program asks.
    pub(crate) fn set_desktop_view(&mut self, view: DesktopView) {
        let current = self.workspaces.current();
        let has_windows_shown = self.windows.shown_top_down(current).next().is_some();
        match view {
            DesktopView::Desktop if has_windows_shown => self.show_desktop(),
            DesktopView::Windows if !has_windows_shown => self.put_windows_back(current),
            DesktopView::Desktop | DesktopView::Windows => {}
        }
    }

    /// Restores the windows showing the desktop of `workspace` hid, those
    /// still there.
    fn put_windows_back(&mut self, workspace: Workspace) {
        let Some(hidden) = self.desktops.take(workspace) else {
            return;
        };
        for window in hidden.windows {
            self.change_window(Some(window), |window| {
                if window.state().is_sticky || window.workspace() == workspace {
                    window.set_minimized(false);
                }
            });
        }
        self.focus(hidden.focused);
        self.focus_most_recent();
    }
}
