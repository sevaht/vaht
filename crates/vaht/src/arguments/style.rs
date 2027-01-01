//! `vaht style`: styles, their options, and the files they are in.

use std::path::PathBuf;

use vaht_ipc::{
    ConfigEdit, ConfigPath, FramePreviewRequest, Request, StyleFileEdit, StyleFileName,
    StyleVariantEdit,
};

use super::interface::uses_of_removed;
use super::{parse_config_path, value_of};

/// What `vaht style` does.
#[derive(Debug, clap::Subcommand)]
pub enum StyleCommand {
    /// Prints a style with every option applied, a `key = value` line each
    /// (`--json` for one JSON reply).
    ///
    /// The colors vaht's windows take from it, and how each element looks.
    /// Without a name, the style in use.
    Show {
        /// The style, which need not be in use.
        name: Option<String>,
        /// A choice of one of its options, as `palette=blue`; may be given
        /// more than once.
        #[arg(long = "option", value_name = "NAME=CHOICE", value_parser = Self::choice)]
        options: Vec<(String, String)>,
        /// The output whose style is meant, by connector: not with a name.
        #[arg(long, conflicts_with = "name")]
        output: Option<String>,
    },
    /// Saves a picture of a window's frame in a style, as PNG: `vaht style
    /// preview frame.png mine --option palette=blue`.
    ///
    /// It is clear where the window's content goes. The titlebar's buttons and
    /// the handle are as the settings have them; the buttons are left out where
    /// they would take more than half of the titlebar, and the handle where
    /// the content would have less than half the height with it.
    Preview {
        /// The file to write; `-` for standard output.
        to: PathBuf,
        /// The style, which need not be in use; the one in use without it.
        name: Option<String>,
        /// A choice of one of its options, as `palette=blue`; may be given
        /// more than once.
        #[arg(long = "option", value_name = "NAME=CHOICE", value_parser = Self::choice)]
        options: Vec<(String, String)>,
        /// The output, by connector, whose titlebar buttons and handle the
        /// frame has, and whose style is meant without a name.
        #[arg(long)]
        output: Option<String>,
        /// The title on the titlebar.
        #[arg(long, default_value = "Window")]
        title: String,
        /// How large the frame is, its borders included, in logical pixels.
        #[arg(long, value_name = "WIDTHxHEIGHT", default_value = "320x200", value_parser = Self::size)]
        size: [u32; 2],
        /// How many pixels of the picture make a logical one.
        #[arg(long, default_value_t = 1.0)]
        scale: f64,
        /// As a window without the focus.
        #[arg(long)]
        unfocused: bool,
    },
    /// Lists the styles, and the choices of their options that have files of
    /// their own, as `palette/blue`: those in use marked `*`, and whether each
    /// is yours or came with vaht.
    List,
    /// Prints a style's file, or a choice's: `vaht style export classic`.
    ///
    /// With its comments; `--json` prints what it says as JSON.
    Export {
        /// The style, or the choice, as `palette/blue`.
        name: StyleFileName,
    },
    /// Writes a style's file, or a choice's, in place of one of yours:
    /// `vaht style export classic | vaht style put mine -`.
    ///
    /// It is checked first. One in use is drawn with at once.
    Put {
        /// The style, or the choice, as `palette/dusk`.
        name: StyleFileName,
        /// The file to read, TOML or JSON; `-` for standard input.
        from: PathBuf,
    },
    /// Changes a key of a style's file, or a choice's: `vaht style set mine
    /// window.titlebar.height 30`.
    ///
    /// One that came with vaht is copied to be yours first.
    Set {
        /// The style, or the choice, as `palette/blue`.
        name: StyleFileName,
        /// The key, such as `taskbar.text_color`.
        #[arg(value_parser = parse_config_path)]
        key: ConfigPath,
        /// Its new value: JSON, or a bare word taken as a string.
        value: String,
    },
    /// Takes a key out of a style's file, or a choice's.
    Unset {
        /// The style, or the choice, as `palette/blue`.
        name: StyleFileName,
        /// The key.
        #[arg(value_parser = parse_config_path)]
        key: ConfigPath,
    },
    /// Removes a style's file, or a choice's, that is yours. One of the name
    /// that came with vaht is used again.
    Remove {
        /// The style, or the choice, as `palette/dusk`.
        name: StyleFileName,
    },
    /// Gives a style variant another name, in the settings and in every output
    /// profile that names it: `vaht style rename-variant classic "red tint"
    /// crimson`.
    ///
    /// It is written at once, so save or revert what is changed first.
    RenameVariant {
        /// The style it is of.
        style: String,
        /// The variant.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes a style variant: `vaht style remove-variant classic "red tint"`.
    ///
    /// One in use is not removed, and what uses it is said, without
    /// `--use-parent`. It is written at once, so save or revert what is changed first.
    RemoveVariant {
        /// The style it is of.
        style: String,
        /// The variant.
        name: String,
        /// Parts it from all that uses it first: outputs, workspaces and output
        /// profiles show its parent, and the variants whose parent it is keep
        /// all they had from it as their own.
        #[arg(long)]
        use_parent: bool,
    },
    /// Has a style variant absorb its parent: `vaht style absorb-parent classic
    /// "red tint"`.
    ///
    /// It stays the same: what it has from its parent becomes its own, and its
    /// parent is then its parent's. Later changes to the old parent no longer
    /// reach it. It is written at once, so save or revert what is changed first.
    AbsorbParent {
        /// The style it is of.
        style: String,
        /// The variant.
        name: String,
    },
    /// Lists the options a style declares, each with its choices, the one
    /// chosen marked `*`.
    ///
    /// `vaht config set style_variants.classic.mine.style_options.palette blue`
    /// chooses one in the variant `mine` of the style `classic`.
    Options {
        /// The style, which need not be in use; the one in use without it.
        name: Option<String>,
        /// A choice of one of its options, as `palette=blue`; may be given
        /// more than once.
        #[arg(long = "option", value_name = "NAME=CHOICE", value_parser = Self::choice)]
        options: Vec<(String, String)>,
    },
}

impl StyleCommand {
    /// Reads `NAME=CHOICE`.
    fn choice(text: &str) -> Result<(String, String), String> {
        text.split_once('=')
            .map(|(name, choice)| (name.to_owned(), choice.to_owned()))
            .ok_or_else(|| "written as NAME=CHOICE".to_owned())
    }

    /// Reads `WIDTHxHEIGHT`.
    fn size(text: &str) -> Result<[u32; 2], String> {
        text.split_once('x')
            .and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]))
            .ok_or_else(|| "written as WIDTHxHEIGHT, such as 320x200".to_owned())
    }

    /// Returns the request that asks vaht for this; none for `put`, which reads
    /// a file too ([`crate::style_files`]).
    #[must_use]
    pub fn to_request(&self) -> Option<Request> {
        let edit = |name: &StyleFileName, edit| Request::StyleFileEdit {
            name: name.clone(),
            edit,
        };
        let change = |name, change| {
            let edits = vec![change];
            edit(name, StyleFileEdit::Change { edits })
        };
        Some(match self {
            Self::Put { .. } => return None,
            Self::List => Request::StyleFiles {},
            Self::Export { name } => Request::StyleFileRead { name: name.clone() },
            Self::Set { name, key, value } => change(
                name,
                ConfigEdit::Set {
                    path: key.clone(),
                    value: value_of(value),
                },
            ),
            Self::Unset { name, key } => change(name, ConfigEdit::Unset { path: key.clone() }),
            Self::Remove { name } => edit(name, StyleFileEdit::Remove {}),
            Self::RenameVariant { style, from, to } => Request::EditStyleVariant {
                edit: StyleVariantEdit::Rename {
                    style: style.clone(),
                    from: from.clone(),
                    to: to.clone(),
                },
            },
            Self::RemoveVariant {
                style,
                name,
                use_parent,
            } => Request::EditStyleVariant {
                edit: StyleVariantEdit::Remove {
                    style: style.clone(),
                    name: name.clone(),
                    uses: uses_of_removed(*use_parent),
                },
            },
            Self::AbsorbParent { style, name } => Request::EditStyleVariant {
                edit: StyleVariantEdit::AbsorbParent {
                    style: style.clone(),
                    name: name.clone(),
                },
            },
            Self::Show {
                name,
                options,
                output,
            } => Request::Style {
                style: name.clone(),
                style_options: options.iter().cloned().collect(),
                output: output.clone(),
            },
            Self::Preview {
                name,
                options,
                output,
                title,
                size,
                scale,
                unfocused,
                ..
            } => Request::FramePreview(FramePreviewRequest {
                style: name.clone(),
                style_options: options.iter().cloned().collect(),
                output: output.clone(),
                title: title.clone(),
                size: *size,
                scale: *scale,
                is_focused: !unfocused,
            }),
            Self::Options { name, options } => Request::StyleOptions {
                style: name.clone(),
                style_options: options.iter().cloned().collect(),
            },
        })
    }
}
