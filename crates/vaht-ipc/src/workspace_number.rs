//! A workspace by its number, as settings name it.

use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroUsize;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

/// A workspace's number, from 1: in files a table's name
/// (`[workspace_styles.2]`), so written as a string there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WorkspaceNumber(NonZeroUsize);

impl WorkspaceNumber {
    /// Returns workspace `number`.
    #[must_use]
    pub const fn new(number: NonZeroUsize) -> Self {
        Self(number)
    }

    /// Returns the number.
    #[must_use]
    pub const fn get(self) -> NonZeroUsize {
        self.0
    }
}

impl fmt::Display for WorkspaceNumber {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for WorkspaceNumber {
    type Err = NotAWorkspaceNumber;

    fn from_str(written: &str) -> Result<Self, Self::Err> {
        written
            .parse()
            .map(Self)
            .map_err(|_not_a_number| NotAWorkspaceNumber(written.to_owned()))
    }
}

impl TryFrom<String> for WorkspaceNumber {
    type Error = NotAWorkspaceNumber;

    fn try_from(written: String) -> Result<Self, Self::Error> {
        written.parse()
    }
}

impl From<WorkspaceNumber> for String {
    fn from(number: WorkspaceNumber) -> Self {
        number.to_string()
    }
}

impl JsonSchema for WorkspaceNumber {
    fn schema_name() -> Cow<'static, str> {
        "WorkspaceNumber".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        String::json_schema(generator)
    }
}

/// What was written is no workspace's number.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("workspaces are named by number from 1, not `{0}`")]
pub struct NotAWorkspaceNumber(String);
