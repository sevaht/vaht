//! Looks: the style each output is drawn with.
//!
//! `settings.toml` chooses a style and its options for every output
//! ([`LookChoice`]), and may choose others for particular ones
//! (`[outputs.<connector>]`). [`Looks`] holds each distinct choice's style,
//! read once, so that asking what an output looks like is a lookup.

use std::collections::BTreeMap;

use vaht_ui::Style;

use super::SettingChange;

/// A style and the choices of its options, as a configuration names them.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct LookChoice {
    /// The style: `styles/<name>.toml`; `default` when absent.
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub(crate) style: Option<String>,
    /// The choice made of each option the style declares; one left out has
    /// its default choice.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) style_options: BTreeMap<String, String>,
}

impl LookChoice {
    /// Returns the name of the style chosen.
    pub(crate) fn name(&self) -> &str {
        self.style.as_deref().unwrap_or(Style::DEFAULT_NAME)
    }
}

/// What a change of look is for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum LookScope {
    /// Every output without a look of its own.
    #[default]
    EveryOutput,
    /// The output with this connector, which has one.
    Output(String),
}

impl LookScope {
    /// Returns the change giving the output `connector` a look of its own,
    /// at first `look`.
    pub(crate) fn own(connector: &str, look: &LookChoice) -> SettingChange {
        let complete = LookChoice {
            style: Some(look.name().to_owned()),
            style_options: look.style_options.clone(),
        };
        let value = toml::Value::try_from(complete).expect("a look is a table of strings");
        SettingChange::set(Self::Output(connector.to_owned()).key(&[]), &value)
    }

    /// Returns the change taking the output `connector`'s own look away.
    pub(crate) fn shared(connector: &str) -> SettingChange {
        SettingChange::unset(Self::Output(connector.to_owned()).key(&[]))
    }

    /// Returns the change of the style to `name`.
    pub(crate) fn style(&self, name: &str) -> SettingChange {
        SettingChange::set(self.key(&["style"]), &toml::Value::String(name.to_owned()))
    }

    /// Returns the change of the choice of the style's option `option` to
    /// `choice`.
    pub(crate) fn style_option(&self, option: &str, choice: &str) -> SettingChange {
        SettingChange::set(
            self.key(&["style_options", option]),
            &toml::Value::String(choice.to_owned()),
        )
    }

    /// Returns the change putting every option back to its default.
    pub(crate) fn reset_options(&self) -> SettingChange {
        SettingChange::unset(self.key(&["style_options"]))
    }

    /// Returns the setting's key, `rest` being its parts within a look.
    fn key(&self, rest: &[&str]) -> Vec<String> {
        let output = match self {
            Self::EveryOutput => None,
            Self::Output(connector) => Some(["outputs", connector.as_str()]),
        };
        output
            .into_iter()
            .flatten()
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect()
    }
}

/// Which of the [`Looks`]' styles; the default is every output's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(crate) struct LookId(usize);

/// The styles in use, and which output has which.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Looks {
    /// Each distinct style, the one for every output first.
    styles: Vec<Style>,
    /// The outputs, by connector, that have a choice of their own.
    connector_to_look: BTreeMap<String, LookId>,
}

impl Looks {
    /// Reads `common`, every output's look, and the looks `particular`
    /// outputs have of their own, `read` once per distinct choice.
    ///
    /// `read` is told the connector a choice is first made for, none for
    /// the common one.
    ///
    /// # Errors
    ///
    /// Returns the first error `read` does.
    pub(crate) fn read<E>(
        common: &LookChoice,
        particular: &BTreeMap<String, LookChoice>,
        mut read: impl FnMut(Option<&str>, &LookChoice) -> Result<Style, E>,
    ) -> Result<Self, E> {
        let mut styles = vec![read(None, common)?];
        let mut choices = vec![common];
        let mut connector_to_look = BTreeMap::new();
        for (connector, choice) in particular {
            let index = if let Some(index) = choices.iter().position(|known| *known == choice) {
                index
            } else {
                styles.push(read(Some(connector), choice)?);
                choices.push(choice);
                styles.len() - 1
            };
            connector_to_look.insert(connector.clone(), LookId(index));
        }
        Ok(Self {
            styles,
            connector_to_look,
        })
    }

    /// Returns every output looking as `style`.
    pub(crate) fn of_one(style: Style) -> Self {
        Self {
            styles: vec![style],
            connector_to_look: BTreeMap::new(),
        }
    }

    /// Returns which look the output `connector` has.
    pub(crate) fn id_on(&self, connector: &str) -> LookId {
        self.connector_to_look
            .get(connector)
            .copied()
            .unwrap_or_default()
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

    use super::*;

    /// A choice of the style `name`.
    fn choice(name: &str) -> LookChoice {
        LookChoice {
            style: Some(name.to_owned()),
            style_options: BTreeMap::new(),
        }
    }

    #[test]
    fn each_distinct_choice_is_read_once_and_outputs_without_one_share_the_common_look() {
        let particular = BTreeMap::from([
            ("DP-1".to_owned(), choice("dark")),
            ("DP-2".to_owned(), choice("plain")),
            ("HDMI-A-1".to_owned(), choice("dark")),
        ]);
        let mut read = Vec::new();
        let looks = Looks::read(&choice("plain"), &particular, |_, choice| {
            read.push(choice.name().to_owned());
            Ok::<_, Infallible>(Style::built_in())
        })
        .expect("nothing fails");
        assert_eq!(read, ["plain", "dark"]);
        assert_eq!(looks.id_on("DP-1"), looks.id_on("HDMI-A-1"));
        assert_ne!(looks.id_on("DP-1"), looks.id_on("DP-2"));
        assert_eq!(looks.id_on("DP-2"), looks.id_on("eDP-1"));
    }
}
