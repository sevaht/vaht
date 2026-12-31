//! Looks: the style each output is drawn with.
//!
//! `settings.toml` makes a choice of style and options for every output,
//! and may make others for particular workspaces and outputs
//! ([`Look`]). [`Looks`] holds each distinct choice's style, read once, so
//! that asking what an output looks like is a lookup.

use std::collections::{BTreeMap, BTreeSet};

use vaht_ipc::{Look, LookChoice, LookWithVariants, Scope, Scoped, StyleBase, WorkspaceNumber};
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
    look: LookWithVariants,
    /// Which style each output with choices of its own, and every other, has on
    /// each workspace some choice is for, and on the rest.
    scope_to_id: BTreeMap<Scope, LookId>,
    /// The workspace shown, which chrome (the taskbar, menus) is styled for;
    /// none before one is.
    shown: Option<WorkspaceNumber>,
}

impl Looks {
    /// Returns the name of the style `choice` chooses.
    pub(crate) fn style_name(choice: &LookChoice) -> &str {
        choice.style_name()
    }

    /// Reads the style shown wherever `look` makes a choice, `read` once per
    /// distinct one.
    ///
    /// `read` is told the scope it is first shown for, the widest first.
    ///
    /// # Errors
    ///
    /// Returns the first error `read` does.
    pub(crate) fn read<E>(
        look: LookWithVariants,
        mut read: impl FnMut(&Scope, &LookChoice) -> Result<Style, E>,
    ) -> Result<Self, E> {
        let mut styles = Vec::new();
        let mut choices: Vec<LookChoice> = Vec::new();
        let mut scope_to_id = BTreeMap::new();
        for scope in Self::told_apart(&look.look) {
            let choice = look.resolved(&scope);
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

    /// Returns every scope that may look unlike the others, each wider one
    /// before those it holds.
    ///
    /// An output's choice matches every output's of a workspace where it says
    /// nothing, so it may look otherwise there with no choice for it.
    fn told_apart(look: &Look) -> Vec<Scope> {
        let workspaces: Vec<Option<WorkspaceNumber>> = std::iter::once(None)
            .chain(look.workspaces_with_own().into_iter().map(Some))
            .collect();
        std::iter::once(None)
            .chain(look.outputs.keys().cloned().map(Some))
            .flat_map(|output| {
                workspaces.iter().map(move |&workspace| Scope {
                    output: output.clone(),
                    workspace,
                })
            })
            .collect()
    }

    /// Returns every output looking as `style`.
    pub(crate) fn of_one(style: Style) -> Self {
        Self {
            styles: vec![style],
            look: LookWithVariants::default(),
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
                .look
                .workspaces_with_own()
                .iter()
                .any(|named| *named == workspace || Some(*named) == before)
    }

    /// Returns which look the output `connector` has on `workspace`; none is
    /// a workspace without choices of its own.
    pub(crate) fn id_for(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> LookId {
        self.id_of(&Scope {
            output: Some(connector.to_owned()),
            workspace,
        })
    }

    /// Returns which look `scope` has.
    pub(crate) fn id_of(&self, scope: &Scope) -> LookId {
        scope
            .widening()
            .iter()
            .find_map(|scope| self.scope_to_id.get(scope).copied())
            .unwrap_or_default()
    }

    /// Returns which look the output `connector` has now.
    pub(crate) fn id_on(&self, connector: &str) -> LookId {
        self.id_for(connector, self.shown)
    }

    /// Returns every workspace some look is for.
    pub(crate) fn workspaces_named(&self) -> BTreeSet<WorkspaceNumber> {
        self.look.look.workspaces_with_own()
    }

    /// Returns each scope that names a style variant there is none of, and what
    /// it names: it has the style as it is.
    pub(crate) fn missing_variants(&self) -> Vec<(Scope, StyleBase)> {
        self.look.missing_variants()
    }

    /// Returns the style of the look `id`.
    ///
    /// It is every output's for one that is gone, as one kept from before a
    /// reload may be.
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

    /// Returns `look`, there being no style variants.
    fn without_variants(look: Look) -> LookWithVariants {
        LookWithVariants {
            look,
            ..LookWithVariants::default()
        }
    }

    /// A choice of the style `name`.
    fn choice(name: &str) -> LookChoice {
        LookChoice {
            style: Some(name.to_owned()),
            ..LookChoice::default()
        }
    }

    #[test]
    fn each_distinct_choice_is_read_once_and_follows_the_workspace_shown() {
        let two = WorkspaceNumber::new(NonZeroUsize::new(2).expect("the number is not zero"));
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
        let mut looks = Looks::read(without_variants(look), |_, choice| {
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

    #[test]
    fn an_output_of_its_own_look_follows_every_outputs_choices_for_a_workspace() {
        let two = WorkspaceNumber::new(NonZeroUsize::new(2).expect("the number is not zero"));
        let look: Look = serde_json::from_value(serde_json::json!({
            "style_options": { "font": "Adwaita Sans" },
            "workspace_styles": { "2": { "style_options": { "font": "Serif" } } },
            "outputs": { "DP-2": { "style_options": { "palette": "crimson" } } },
        }))
        .expect("the test's JSON has the type's shape");
        let mut read = Vec::new();
        let looks = Looks::read(without_variants(look), |_, choice| {
            read.push(choice.style_options.clone());
            Ok::<_, Infallible>(Style::built_in())
        })
        .expect("nothing fails");
        let options_on = |connector: &str, workspace| {
            let options = &read[looks.id_for(connector, workspace).0];
            (
                options["font"].as_str(),
                options.get("palette").map(String::as_str),
            )
        };
        assert_eq!(options_on("DP-1", None), ("Adwaita Sans", None));
        assert_eq!(options_on("DP-1", Some(two)), ("Serif", None));
        assert_eq!(options_on("DP-2", None), ("Adwaita Sans", Some("crimson")));
        assert_eq!(options_on("DP-2", Some(two)), ("Serif", Some("crimson")));
    }
}
