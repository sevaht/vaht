//! Looks: the style each output is drawn with.
//!
//! `settings.toml` makes a choice of style and options for every output,
//! and may make others for particular workspaces and outputs
//! ([`Look`]). [`Looks`] holds each distinct choice's style, read once, so
//! that asking what an output looks like is a lookup.

use std::collections::BTreeMap;

use vaht_ipc::{Look, LookChoice, LookScope, WorkspaceNumber};
use vaht_ui::Style;

/// Which of the [`Looks`]' styles; the default is every output's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(crate) struct LookId(usize);

/// The styles in use, which output and workspace has which, and which
/// workspace is shown.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Looks {
    /// Each distinct style, the one for every output first.
    styles: Vec<Style>,
    /// The choices the styles were read for.
    look: Look,
    /// Which style each choice of `look` is.
    scope_to_id: BTreeMap<LookScope, LookId>,
    /// The workspace shown, which chrome (the taskbar, menus) is styled for;
    /// none before one is.
    shown: Option<WorkspaceNumber>,
}

impl Looks {
    /// Returns the name of the style `choice` chooses.
    pub(crate) fn style_name(choice: &LookChoice) -> &str {
        choice.style.as_deref().unwrap_or(Style::DEFAULT_NAME)
    }

    /// Reads the style of every choice `look` makes, `read` once per distinct
    /// choice.
    ///
    /// `read` is told the scope a choice is first made for.
    ///
    /// # Errors
    ///
    /// Returns the first error `read` does.
    pub(crate) fn read<E>(
        look: Look,
        mut read: impl FnMut(&LookScope, &LookChoice) -> Result<Style, E>,
    ) -> Result<Self, E> {
        let mut styles = Vec::new();
        let mut choices: Vec<LookChoice> = Vec::new();
        let mut scope_to_id = BTreeMap::new();
        for (scope, choice) in look.choices() {
            let index = if let Some(index) = choices.iter().position(|known| *known == choice) {
                index
            } else {
                styles.push(read(&scope, &choice)?);
                choices.push(choice);
                styles.len() - 1
            };
            scope_to_id.insert(scope, LookId(index));
        }
        Ok(Self {
            styles,
            look,
            scope_to_id,
            shown: None,
        })
    }

    /// Returns every output looking as `style`.
    pub(crate) fn of_one(style: Style) -> Self {
        Self {
            styles: vec![style],
            look: Look::default(),
            scope_to_id: BTreeMap::new(),
            shown: None,
        }
    }

    /// Notes that `workspace` is shown; returns whether any output may look
    /// otherwise than it did.
    pub(crate) fn show(&mut self, workspace: WorkspaceNumber) -> bool {
        let before = self.shown.replace(workspace);
        before != Some(workspace)
            && self
                .look
                .workspaces_named()
                .any(|named| named == workspace || Some(named) == before)
    }

    /// Returns the style of the choice made for `scope`; every output's if
    /// none was.
    pub(crate) fn of_scope(&self, scope: &LookScope) -> &Style {
        self.style(self.scope_to_id.get(scope).copied().unwrap_or_default())
    }

    /// Returns which look the output `connector` has on `workspace`; none is
    /// a workspace without choices of its own.
    pub(crate) fn id_for(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> LookId {
        let (scope, _) = self.look.shown_on(connector, workspace);
        self.scope_to_id.get(&scope).copied().unwrap_or_default()
    }

    /// Returns which look the output `connector` has now.
    pub(crate) fn id_on(&self, connector: &str) -> LookId {
        self.id_for(connector, self.shown)
    }

    /// Returns every workspace some look is for.
    pub(crate) fn workspaces_named(&self) -> impl Iterator<Item = WorkspaceNumber> + '_ {
        self.look.workspaces_named()
    }

    /// Returns the style of the look `id`; every output's for one that is
    /// gone, as one kept from before a reload may be.
    pub(crate) fn style(&self, id: LookId) -> &Style {
        self.styles.get(id.0).unwrap_or_else(|| self.common())
    }

    /// Returns the style of the output `connector`.
    pub(crate) fn on(&self, connector: &str) -> &Style {
        self.style(self.id_on(connector))
    }

    /// Returns the style of every output without a choice of its own.
    pub(crate) fn common(&self) -> &Style {
        self.styles.first().expect("the common look is read first")
    }

    /// Returns every distinct style in use.
    pub(crate) fn styles(&self) -> impl Iterator<Item = &Style> {
        self.styles.iter()
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::num::NonZeroUsize;

    use vaht_ipc::OutputLook;

    use super::*;

    /// A choice of the style `name`.
    fn choice(name: &str) -> LookChoice {
        LookChoice {
            style: Some(name.to_owned()),
            style_options: BTreeMap::new(),
        }
    }

    #[test]
    fn each_distinct_choice_is_read_once_and_follows_the_workspace_shown() {
        let two = WorkspaceNumber::new(NonZeroUsize::new(2).expect("from 1"));
        let own = |name: &str| OutputLook::from(choice(name));
        let look = Look {
            style: Some("plain".to_owned()),
            workspace_styles: BTreeMap::from([(two, choice("dark"))]),
            outputs: BTreeMap::from([
                ("DP-1".to_owned(), own("dark")),
                ("DP-2".to_owned(), own("plain")),
            ]),
            ..Look::default()
        };
        let mut read = Vec::new();
        let mut looks = Looks::read(look, |_, choice| {
            read.push(Looks::style_name(choice).to_owned());
            Ok::<_, Infallible>(Style::built_in())
        })
        .expect("nothing fails");
        assert_eq!(read, ["plain", "dark"]);
        assert_eq!(looks.id_on("DP-2"), looks.id_on("eDP-1"));
        let before = looks.id_on("eDP-1");
        assert!(looks.show(two), "another workspace's styles");
        assert_ne!(looks.id_on("eDP-1"), before);
        assert_eq!(looks.id_on("eDP-1"), looks.id_on("DP-1"));
        assert_eq!(
            looks.id_on("DP-2"),
            before,
            "its own, whatever the workspace"
        );
        assert!(!looks.show(two), "no change");
    }
}
