//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has, and those particular outputs have in
//! its place.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A style and the choices of its options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LookChoice {
    /// The style: `styles/<name>.toml`; `default` when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The choice made of each option the style declares; one left out has
    /// its default choice.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
}

/// What every output looks like.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// The style of every output without one of its own; `default` when
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// The choices of that style's options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The outputs, by connector, with a choice of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, LookChoice>,
}
