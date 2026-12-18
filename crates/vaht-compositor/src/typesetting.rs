//! What vaht's own panels are painted with: a look, and the typesetter that
//! sets their text in it.
//!
//! The two always go together, the look borrowed and the typesetter lent,
//! so they are passed as one [`Typesetting`].

use vaht_ui::{Style, Typesetter};

use crate::config::Looks;

/// A look, and the typesetter that sets text in it.
///
/// The look is a [`Style`], or the [`Looks`] of every output for what picks
/// its output's style itself.
#[derive(Debug)]
pub(crate) struct Typesetting<'paint, Look> {
    /// What is painted is styled so.
    pub(crate) look: &'paint Look,
    /// Sets the text; there is one, lent here.
    pub(crate) typesetter: &'paint mut Typesetter,
}

impl<'paint, Look> Typesetting<'paint, Look> {
    /// Returns `look` with `typesetter`.
    pub(crate) const fn new(look: &'paint Look, typesetter: &'paint mut Typesetter) -> Self {
        Self { look, typesetter }
    }

    /// Returns it lent for one call, to be used again after.
    pub(crate) const fn again(&mut self) -> Typesetting<'_, Look> {
        Typesetting {
            look: self.look,
            typesetter: self.typesetter,
        }
    }
}

impl<'paint> Typesetting<'paint, Looks> {
    /// Returns the style of the output `connector`, with the typesetter.
    pub(crate) fn on(self, connector: &str) -> Typesetting<'paint, Style> {
        Typesetting {
            look: self.look.on(connector),
            typesetter: self.typesetter,
        }
    }
}
