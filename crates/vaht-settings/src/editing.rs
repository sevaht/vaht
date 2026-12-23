//! What the windows that edit a list share (Bindings, Menus, Window rules).
//!
//! The line to vaht ([`link`]), how things are with it, the Save and Revert
//! bar and the questions before something is undone ([`bar`]), and the
//! fields of a command ([`command_entry`]).

pub(crate) mod bar;
pub(crate) mod command_entry;
pub(crate) mod command_field;
pub(crate) mod completion;
pub(crate) mod link;

/// What such a window has to say about vaht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    /// Waiting for the first reading.
    Loading,
    /// Showing what vaht says.
    Ready,
    /// vaht refused the last change, for this reason.
    Refused(String),
    /// vaht cannot be reached, or said something unreadable.
    Disconnected(String),
}

/// What a confirmation says.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Question<'text> {
    /// What is asked.
    pub headline: &'text str,
    /// What doing it does.
    pub consequence: &'text str,
    /// What the button that does it says.
    pub yes: &'text str,
    /// What the button that leaves things as they are says; it has the
    /// focus, so Enter keeps.
    pub no: &'text str,
}
