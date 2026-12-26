//! `vaht bindings`: keys, key modes and mouse buttons.

/// What `vaht bindings` does.
///
/// A table is `keys`, `key_modes.<mode>`, `mouse.<context>`, `switches` or `modifiers`. Changes are
/// made in place: `vaht config save` writes them, `vaht config revert
/// bindings` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum BindingsCommand {
    /// Lists every binding: table, trigger and command, tabs between.
    List,
    /// Waits for a key chord and prints its name, as a binding writes it;
    /// nothing if Escape is pressed.
    Record,
    /// Binds a trigger: `vaht bindings set keys Super+T "exec kitty"`. The
    /// command is a string, or JSON for the longer forms.
    Set {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// What is pressed.
        trigger: String,
        /// What it does.
        action: String,
    },
    /// Removes a binding.
    Remove {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// The trigger, as the file writes it.
        trigger: String,
    },
    /// Gives a binding another trigger.
    Rename {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// The trigger, as the file writes it.
        from: String,
        /// Its new trigger.
        to: String,
    },
    /// Adds a key mode.
    AddMode {
        /// Its name.
        mode: String,
    },
    /// Removes a key mode and its bindings.
    RemoveMode {
        /// Its name.
        mode: String,
    },
    /// Says what a key mode's popup says, in place of what it said.
    ///
    /// An example is `vaht bindings popup power --title Power --show on-entry
    /// --label "L=Lock the screen"`. What is left out is left unsaid, so none
    /// removes the popup.
    Popup {
        /// The key mode.
        mode: String,
        /// The popup's title; from the mode's keys if left out.
        #[arg(long)]
        title: Option<String>,
        /// When it shows: while-on, on-entry or never.
        #[arg(long, value_parser = parse_show)]
        show: Option<vaht_ipc::PopupShow>,
        /// What a key does in words, as `KEY=TEXT`; any number of them.
        #[arg(long = "label", value_parser = parse_label)]
        labels: Vec<(String, String)>,
    },
    /// Puts vaht's built-in bindings in place of every one.
    RestoreBuiltIn,
    /// Renames a key mode.
    RenameMode {
        /// Its name.
        from: String,
        /// Its new name.
        to: String,
    },
}

impl BindingsCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::BindingEdit;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::BindingsRead {},
            Self::Record => return vaht_ipc::Request::RecordChord {},
            Self::Set {
                table,
                trigger,
                action,
            } => BindingEdit::Set {
                table,
                trigger,
                // An array or a table where it is one, else the string.
                command: serde_json::from_str::<serde_json::Value>(&action)
                    .ok()
                    .filter(|value| value.is_array() || value.is_object())
                    .unwrap_or(serde_json::Value::String(action)),
            },
            Self::Remove { table, trigger } => BindingEdit::Remove { table, trigger },
            Self::Rename { table, from, to } => BindingEdit::Rename { table, from, to },
            Self::AddMode { mode } => BindingEdit::AddMode { mode },
            Self::RestoreBuiltIn => BindingEdit::RestoreBuiltIn {},
            Self::RemoveMode { mode } => BindingEdit::RemoveMode { mode },
            Self::Popup {
                mode,
                title,
                show,
                labels,
            } => BindingEdit::SetPopup {
                mode,
                popup: vaht_ipc::KeyModePopup {
                    title,
                    show,
                    labels: labels.into_iter().collect(),
                },
            },
            Self::RenameMode { from, to } => BindingEdit::RenameMode { from, to },
        };
        vaht_ipc::Request::BindingsEdit { edits: vec![edit] }
    }
}

/// Reads when a popup shows: `while-on`, `on-entry` or `never`.
fn parse_show(text: &str) -> Result<vaht_ipc::PopupShow, String> {
    serde_json::from_value(serde_json::Value::String(text.to_owned()))
        .map_err(|_unknown| format!("`{text}` is not while-on, on-entry or never"))
}

/// Reads a label: `KEY=TEXT`.
fn parse_label(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(key, label)| (key.trim().to_owned(), label.trim().to_owned()))
        .filter(|(key, _)| !key.is_empty())
        .ok_or_else(|| format!("`{text}` is not KEY=TEXT"))
}
