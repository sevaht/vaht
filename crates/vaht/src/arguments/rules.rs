//! `vaht rules`: window rules.

/// What `vaht rules` does.
///
/// A rule is JSON with the keys `rules.toml` gives one:
/// `'{"match": {"app_id": "kitty"}, "sticky": true}'`. Rules are numbered
/// from 1, as `list` prints them; later ones override earlier ones. Changes
/// are made in place: `vaht config save` writes them, `vaht config revert
/// rules` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum RulesCommand {
    /// Lists every rule: its number and the rule, a tab between.
    List,
    /// Adds a rule, at the end unless `--at` says where.
    Add {
        /// The rule.
        #[arg(value_parser = Self::rule)]
        rule: serde_json::Value,
        /// The number it is to have.
        #[arg(long)]
        at: Option<std::num::NonZeroUsize>,
    },
    /// Puts a rule in place of another.
    Set {
        /// The number of the one replaced.
        number: std::num::NonZeroUsize,
        /// The rule.
        #[arg(value_parser = Self::rule)]
        rule: serde_json::Value,
    },
    /// Removes a rule.
    Remove {
        /// Its number.
        number: std::num::NonZeroUsize,
    },
    /// Moves a rule.
    Move {
        /// Its number.
        number: std::num::NonZeroUsize,
        /// The number it is to have.
        to: std::num::NonZeroUsize,
    },
    /// Puts vaht's built-in rules back in place of the file's.
    RestoreBuiltIn,
}

impl RulesCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::RuleEdit;
        let at = |number: std::num::NonZeroUsize| number.get() - 1;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::RulesRead {},
            Self::Add { rule, at: number } => RuleEdit::Insert {
                at: number.map(at),
                rule,
            },
            Self::Set { number, rule } => RuleEdit::Replace {
                at: at(number),
                rule,
            },
            Self::Remove { number } => RuleEdit::Remove { at: at(number) },
            Self::Move { number, to } => RuleEdit::Move {
                from: at(number),
                to: at(to),
            },
            Self::RestoreBuiltIn => RuleEdit::RestoreBuiltIn {},
        };
        vaht_ipc::Request::RulesEdit { edits: vec![edit] }
    }

    /// Reads a rule given on the command line.
    fn rule(text: &str) -> Result<serde_json::Value, String> {
        serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))
    }
}
