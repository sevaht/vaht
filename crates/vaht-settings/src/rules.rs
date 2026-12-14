//! The Window rules window: what happens to particular windows when they
//! open.
//!
//! vaht says the rules of a running vaht and checks and applies every change
//! to them; [`vaht_settings_model::rules`] decides what each rule's fields
//! hold and what they become, and this module draws them ([`app`], with the
//! fields of the rule picked) and passes them on ([`link`]).

pub mod app;
mod editor;
pub mod link;

pub use app::RulesApp;
