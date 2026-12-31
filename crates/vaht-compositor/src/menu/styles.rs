//! The `styles` and `style-options` lists.
//!
//! [`StyleChoices`] is what one scope can choose: the styles and variants there
//! are to start from, and the options of the one it has. Every output's holds
//! the lists of the output and the workspace the menu is on.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use vaht_ipc::{LookWithVariants, MatchedLook, Scope, Scoped as _, StyleBase, StyleOptionKind};
use vaht_ui::Style;

use super::model::{MenuBuilder, MenuChoice, MenuItem};
use crate::config::options::{ListedOption, OptionLibrary};
use crate::config::{
    Action, Command, Config, LookId, Looks, SettingChange, StyleAssignment, StyleFile,
};

/// The lists of styles and options a menu can show.
#[derive(Debug, Clone, Default)]
pub(crate) struct StyleLists {
    /// The `styles` list: every output's look, narrower ones within it.
    pub(crate) styles: StyleChoices,
    /// The look in effect where the menu is, whose options the `style-options`
    /// list has.
    pub(crate) in_effect: StyleChoices,
}

/// What one scope can choose of styles.
#[derive(Debug, Clone, Default)]
pub(crate) struct StyleChoices {
    /// What a look can start from: every style, its variants after it.
    pub(crate) bases: Vec<StyleBase>,
    /// What the scope starts from itself; none for what the next wider choice
    /// has.
    pub(crate) starts_from: Option<StyleBase>,
    /// What to call having what the next wider choice has; none for every
    /// output's, which has none wider.
    pub(crate) wider_title: Option<String>,
    /// The options of the scope's style.
    pub(crate) options: Vec<ListedOption>,
    /// What a choice changes.
    pub(crate) scope: Scope,
    /// What the options match where the scope says nothing; none where that is
    /// the style as it is.
    pub(crate) matched: Option<MatchedLook>,
    /// The lists of narrower scopes, each a submenu before the styles.
    pub(crate) narrower: Vec<NarrowerStyles>,
}

/// A narrower scope's own list.
#[derive(Debug, Clone)]
pub(crate) struct NarrowerStyles {
    /// What its submenu is called.
    pub(crate) label: String,
    /// What it can choose.
    pub(crate) choices: StyleChoices,
}

/// Reads what each scope can choose of styles: the options of each distinct
/// look once.
#[derive(Debug)]
pub(crate) struct StyleLister<'state> {
    /// The styles as read.
    looks: &'state Looks,
    /// Where choices of options are read from.
    library: OptionLibrary<'state>,
    /// What a look can start from.
    bases: Vec<StyleBase>,
    /// The options of the looks listed so far.
    id_to_options: HashMap<LookId, Vec<ListedOption>>,
}

impl<'state> StyleLister<'state> {
    /// Returns one for the configuration `config`, read from `directory`.
    pub(crate) fn new(directory: &'state Path, config: &'state Config) -> Self {
        let bases = StyleFile::available(directory)
            .iter()
            .flat_map(|style| {
                std::iter::once(StyleBase::plain(style))
                    .chain(config.settings.style_variants.of_style(style))
            })
            .collect();
        Self {
            looks: &config.looks,
            library: OptionLibrary::new(directory),
            bases,
            id_to_options: HashMap::new(),
        }
    }

    /// Returns what `scope` of `look`, the configuration's, can choose, without
    /// any narrower scope's.
    pub(crate) fn choices(&mut self, look: &LookWithVariants, scope: Scope) -> StyleChoices {
        let own = look.look.choice_of(&scope).unwrap_or_default();
        let id = self.looks.id_of(&scope);
        let options = self
            .id_to_options
            .entry(id)
            .or_insert_with(|| self.library.listed(self.looks.style(id)))
            .clone();
        StyleChoices {
            bases: self.bases.clone(),
            starts_from: (own.names_base() || scope.is_everywhere()).then(|| look.base_of(&scope)),
            wider_title: look.wider_title(&scope),
            options,
            matched: look.matched_by(&scope),
            scope,
            narrower: Vec::new(),
        }
    }
}

impl StyleChoices {
    /// Returns the `styles` list.
    ///
    /// An item for matching a wider choice, a submenu for each narrower scope,
    /// then an item choosing each style and variant. The one in use is
    /// checked, or, if it has options, opens a submenu of them in place of the
    /// check.
    pub(super) fn styles(&self) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if let Some(title) = &self.wider_title {
            items.push(self.base_item(title.clone(), None));
            items.push(MenuItem::Separator);
        }
        items.extend(
            self.narrower.iter().map(|narrower| {
                MenuBuilder::submenu_of(&narrower.label, narrower.choices.styles())
            }),
        );
        if !self.narrower.is_empty() {
            items.push(MenuItem::Separator);
        }
        let default = self
            .bases
            .iter()
            .take_while(|base| base.style == Style::DEFAULT_NAME)
            .count();
        for (at, base) in self.bases.iter().enumerate() {
            // vaht's own style and its variants, then a line.
            if at == default && default > 0 {
                items.push(MenuItem::Separator);
            }
            items.push(self.base_item(base.to_string(), Some(base)));
        }
        items
    }

    /// Returns the item `label` that has the scope start from `base`, or from
    /// the next wider choice.
    fn base_item(&self, label: String, base: Option<&StyleBase>) -> MenuItem {
        let is_in_use = self.starts_from.as_ref() == base;
        if is_in_use && !self.options.is_empty() {
            return MenuBuilder::submenu_of(&label, self.options());
        }
        let assignment = StyleAssignment::new(self.scope.clone(), base.cloned());
        MenuItem::Choice {
            label,
            choice: MenuChoice::Run {
                command: Command::Run(Action::SetStyle(assignment)),
                window: None,
            },
            mark: Some(is_in_use),
            icon: None,
        }
    }

    /// Returns the choice of `option` that setting it to `choice` makes.
    fn option_choice(&self, option: &ListedOption, choice: &str) -> MenuChoice {
        Self::change(
            SettingChange::of_style_option(&self.scope, &option.name, choice)
                .expect("the options listed are named"),
        )
    }

    /// Returns the choice that makes `change`.
    fn change(change: SettingChange) -> MenuChoice {
        MenuChoice::Run {
            command: Command::Run(Action::SetSetting(change)),
            window: None,
        }
    }

    /// Returns the item leaving `option` to match a wider choice, checked while
    /// it does; none for every output's.
    fn matching_item(&self, option: &ListedOption) -> Option<MenuItem> {
        let matched = self.matched.as_ref()?;
        Some(MenuItem::Choice {
            label: matched.source.title(),
            choice: Self::change(
                SettingChange::matching_style_option(&self.scope, &option.name)
                    .expect("the options listed are named"),
            ),
            mark: Some(self.is_matching(option)),
            icon: None,
        })
    }

    /// Returns whether `option` is left to match a wider choice.
    fn is_matching(&self, option: &ListedOption) -> bool {
        self.matched
            .as_ref()
            .is_some_and(|matched| matched.is_matching(&option.name))
    }

    /// Returns `option` as a checkbox, if it says what to call one and has two
    /// choices.
    ///
    /// Checked when the one that is not the default is chosen.
    fn option_checkbox(&self, option: &ListedOption) -> Option<MenuItem> {
        let label = option.checkbox.clone()?;
        let [first, second] = option.choices.as_slice() else {
            return None;
        };
        // Checked is the choice the style names, else the one that is not the
        // default.
        let checked = option.checked.as_ref().unwrap_or_else(|| {
            if *first == option.default {
                second
            } else {
                first
            }
        });
        let unchecked = if checked == first { second } else { first };
        let is_checked = option.chosen == *checked;
        Some(MenuItem::Choice {
            label,
            choice: self.option_choice(option, if is_checked { unchecked } else { checked }),
            mark: Some(is_checked),
            icon: None,
        })
    }

    /// Returns `option`, a font, as a submenu: the style's own, the one chosen
    /// if it is another, and the window that picks any there is.
    fn font_submenu(&self, option: &ListedOption) -> MenuItem {
        let is_matching = self.is_matching(option);
        let item_of = |family: &String| MenuItem::Choice {
            label: family.clone(),
            choice: self.option_choice(option, family),
            mark: Some(!is_matching && *family == option.chosen),
            icon: None,
        };
        let mut items: Vec<MenuItem> = self.matching_item(option).into_iter().collect();
        items.extend([item_of(&option.default), MenuItem::Separator]);
        if option.chosen != option.default {
            items.push(item_of(&option.chosen));
        }
        items.push(MenuItem::Choice {
            label: "Output Settings...".to_owned(),
            choice: MenuChoice::Run {
                command: Command::Run(Action::OutputSettings),
                window: None,
            },
            mark: None,
            icon: None,
        });
        MenuBuilder::submenu_of(option.title(), items)
    }

    /// Returns `option` as a submenu of its choices, the one in effect checked.
    ///
    /// What matches a wider choice is first, then the default, a line under
    /// it, then the choices in no group, then a submenu for each group.
    fn option_submenu(&self, option: &ListedOption) -> MenuItem {
        if option.kind == StyleOptionKind::Font {
            return self.font_submenu(option);
        }
        let is_matching = self.is_matching(option);
        let item_of = |choice: &String| MenuItem::Choice {
            label: vaht_ipc::choice_title(choice),
            choice: self.option_choice(option, choice),
            mark: Some(!is_matching && *choice == option.chosen),
            icon: None,
        };
        let mut choices: Vec<MenuItem> = Vec::new();
        let mut grouped: BTreeMap<&str, Vec<MenuItem>> = BTreeMap::new();
        for choice in &option.choices {
            match option.groups.get(choice) {
                Some(group) if *choice != option.default => {
                    grouped.entry(group).or_default().push(item_of(choice));
                }
                _ => choices.push(item_of(choice)),
            }
        }
        choices.extend(
            grouped
                .into_iter()
                .map(|(group, items)| MenuBuilder::submenu_of(group, items)),
        );
        if choices.len() > 1 {
            choices.insert(1, MenuItem::Separator);
        }
        choices.splice(0..0, self.matching_item(option));
        MenuBuilder::submenu_of(option.title(), choices)
    }

    /// Puts `item` in the group called `group`, which is made last if new.
    fn add_to_group<'name>(
        grouped: &mut Vec<(&'name str, Vec<MenuItem>)>,
        group: &'name str,
        item: MenuItem,
    ) {
        if let Some((_, items)) = grouped.iter_mut().find(|(known, _)| *known == group) {
            items.push(item);
        } else {
            grouped.push((group, vec![item]));
        }
    }

    /// Returns the `style-options` list.
    ///
    /// It has a checkbox for each option that has two choices and a label for
    /// it and no group (each its own, so checking one never changes another),
    /// then a submenu for each of the other options, and one for each group,
    /// which holds its options (checkboxes among them), then an item putting
    /// every option back to its default, or to match a wider choice.
    pub(super) fn options(&self) -> Vec<MenuItem> {
        if self.options.is_empty() {
            return vec![MenuItem::Inert {
                label: "(this style has no options)".to_owned(),
            }];
        }
        let mut items = Vec::new();
        let mut plain: Vec<MenuItem> = Vec::new();
        // The groups in the order their first options come in.
        let mut grouped: Vec<(&str, Vec<MenuItem>)> = Vec::new();
        // An option with no name has no key to set it by.
        for option in self.options.iter().filter(|option| !option.name.is_empty()) {
            // A checkbox is in its group's submenu, if it has a group, else
            // loose at the top.
            match (self.option_checkbox(option), &option.group) {
                (Some(item), None) => items.push(item),
                (Some(item), Some(group)) => Self::add_to_group(&mut grouped, group, item),
                (None, Some(group)) => {
                    Self::add_to_group(&mut grouped, group, self.option_submenu(option));
                }
                (None, None) => plain.push(self.option_submenu(option)),
            }
        }
        plain.extend(
            grouped
                .into_iter()
                .map(|(group, submenus)| MenuBuilder::submenu_of(group, submenus)),
        );
        if !items.is_empty() && !plain.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend(plain);
        items.push(MenuItem::Separator);
        items.push(MenuItem::Choice {
            label: self.matched.as_ref().map_or_else(
                || "Reset options to the style's own".to_owned(),
                |matched| format!("{} in every option", matched.source.title()),
            ),
            choice: Self::change(SettingChange::resetting_options(&self.scope)),
            mark: None,
            icon: None,
        });
        items
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{LookChoice, MatchedSource};

    use super::*;

    /// The choices of a style with `options`, for every output.
    fn choices(options: Vec<ListedOption>) -> StyleChoices {
        StyleChoices {
            options,
            ..StyleChoices::default()
        }
    }

    #[test]
    fn the_style_options_list_has_a_submenu_for_each_option_with_the_choice_checked() {
        let option = ListedOption {
            name: "scheme".to_owned(),
            kind: StyleOptionKind::Listed,
            label: Some("Color scheme".to_owned()),
            checkbox: None,
            checked: None,
            group: None,
            default: "graphite".to_owned(),
            chosen: "blue".to_owned(),
            choices: vec!["graphite".to_owned(), "blue".to_owned()],
            groups: BTreeMap::new(),
        };
        let items = choices(vec![option]).options();
        let [
            MenuItem::Submenu { label, menu, .. },
            MenuItem::Separator,
            MenuItem::Choice { label: reset, .. },
        ] = items.as_slice()
        else {
            panic!("one submenu, a line, a reset: {items:?}");
        };
        assert_eq!(reset, "Reset options to the style's own");
        assert!(
            matches!(items[2], MenuItem::Choice {
                choice: MenuChoice::Run {
                    command: Command::Run(Action::SetSetting(ref change)),
                    ..
                },
                ..
            } if change.is_of_look()),
            "the reset changes the options, so the menu stays open"
        );
        assert!(
            matches!(menu.items[1], MenuItem::Separator),
            "a line under the default choice"
        );
        assert_eq!(label, "Color scheme");
        let marks: Vec<(String, Option<bool>)> = menu
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Choice { label, mark, .. } => Some((label.clone(), *mark)),
                MenuItem::Submenu { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            marks,
            [
                ("graphite".to_owned(), Some(false)),
                ("blue".to_owned(), Some(true))
            ]
        );
    }

    #[test]
    fn a_font_is_the_styles_own_or_the_one_chosen_and_a_window_picks_others() {
        let labels = |chosen: &str| -> Vec<String> {
            let font = ListedOption {
                name: "font".to_owned(),
                kind: StyleOptionKind::Font,
                label: None,
                checkbox: None,
                checked: None,
                group: None,
                default: "DejaVu Sans".to_owned(),
                chosen: chosen.to_owned(),
                choices: vec!["DejaVu Sans".to_owned()],
                groups: BTreeMap::new(),
            };
            let items = choices(vec![font]).options();
            let MenuItem::Submenu { menu, .. } = &items[0] else {
                panic!("the option: {items:?}");
            };
            menu.items
                .iter()
                .map(|item| match item {
                    MenuItem::Choice { label, mark, .. } => {
                        format!("{}{label}", if *mark == Some(true) { "*" } else { "" })
                    }
                    MenuItem::Separator => "-".to_owned(),
                    MenuItem::Submenu { .. } | MenuItem::Inert { .. } => "?".to_owned(),
                })
                .collect()
        };
        assert_eq!(
            labels("DejaVu Sans"),
            ["*DejaVu Sans", "-", "Output Settings..."]
        );
        assert_eq!(
            labels("Adwaita Sans"),
            ["DejaVu Sans", "-", "*Adwaita Sans", "Output Settings..."]
        );
    }

    #[test]
    fn choices_that_say_their_group_are_listed_in_submenus_after_the_default() {
        let names = ["graphite", "blue", "teal", "red", "plain"];
        let option = ListedOption {
            name: "palette".to_owned(),
            kind: StyleOptionKind::Listed,
            label: None,
            checkbox: None,
            checked: None,
            group: None,
            default: "graphite".to_owned(),
            chosen: "teal".to_owned(),
            choices: names.iter().map(|name| (*name).to_owned()).collect(),
            groups: [
                ("graphite", "Neutral"),
                ("blue", "Blues"),
                ("teal", "Blues"),
                ("red", "Reds"),
            ]
            .into_iter()
            .map(|(choice, group)| (choice.to_owned(), group.to_owned()))
            .collect(),
        };
        let items = choices(vec![option]).options();
        let MenuItem::Submenu { menu, .. } = &items[0] else {
            panic!("the option: {items:?}");
        };
        let labels: Vec<String> = menu
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Choice { label, .. } | MenuItem::Submenu { label, .. } => label.clone(),
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Inert { .. } => "?".to_owned(),
            })
            .collect();
        assert_eq!(
            labels,
            ["graphite", "-", "plain", "Blues", "Reds"],
            "the default, a line, what has no group, then the groups; the default stays first \
             though it names a group"
        );
        let MenuItem::Submenu { menu: blues, .. } = &menu.items[3] else {
            panic!("a group");
        };
        assert!(
            matches!(
                &blues.items[1],
                MenuItem::Choice { label, mark: Some(true), .. } if label == "teal"
            ),
            "the chosen choice is checked inside its group: {:?}",
            blues.items
        );
    }

    #[test]
    fn two_choice_options_with_a_label_are_independent_checkboxes_and_the_rest_are_grouped() {
        let option =
            |name: &str, checkbox: Option<&str>, group: Option<&str>, chosen: &str| ListedOption {
                name: name.to_owned(),
                kind: StyleOptionKind::Listed,
                label: None,
                checkbox: checkbox.map(str::to_owned),
                checked: None,
                group: group.map(str::to_owned),
                default: "a".to_owned(),
                chosen: chosen.to_owned(),
                choices: vec!["a".to_owned(), "b".to_owned()],
                groups: BTreeMap::new(),
            };
        let items = choices(vec![
            option("faces", Some("Flat faces"), None, "b"),
            option("marks", Some("Classic marks"), None, "a"),
            option("menu", None, None, "a"),
            option("titlebar", None, Some("Sizes"), "a"),
            option("taskbar", None, Some("Sizes"), "a"),
        ])
        .options();
        let shape: Vec<String> = items
            .iter()
            .map(|item| match item {
                MenuItem::Choice { label, mark, .. } => format!(
                    "[{}] {label}",
                    match mark {
                        Some(true) => "x",
                        Some(false) => " ",
                        None => "-",
                    }
                ),
                MenuItem::Submenu { label, .. } => format!("{label} >"),
                MenuItem::Separator => "----".to_owned(),
                MenuItem::Inert { label } => label.clone(),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "[x] Flat faces",
                "[ ] Classic marks",
                "----",
                "menu >",
                "Sizes >",
                "----",
                "[-] Reset options to the style's own"
            ],
            "each checkbox has its own state; the sizes share a submenu"
        );
        // Checking one asks for its own option's other choice and no other.
        let MenuItem::Choice { choice, .. } = &items[1] else {
            panic!("a checkbox");
        };
        let MenuChoice::Run {
            command: Command::Run(Action::SetSetting(change)),
            ..
        } = choice
        else {
            panic!("a setting");
        };
        assert_eq!(change.to_string(), "style_options.marks \"b\"");
        // Unchecking one asks for the default.
        let MenuItem::Choice { choice, .. } = &items[0] else {
            panic!("a checkbox");
        };
        let MenuChoice::Run {
            command: Command::Run(Action::SetSetting(change)),
            ..
        } = choice
        else {
            panic!("a setting");
        };
        assert_eq!(change.to_string(), "style_options.faces \"a\"");
    }

    #[test]
    fn the_default_styles_options_make_a_short_organized_list() {
        let style = Style::built_in();
        let listed: Vec<ListedOption> = style
            .options()
            .options
            .iter()
            .map(|option| ListedOption {
                name: option.name.clone(),
                kind: option.kind,
                label: option.label.clone(),
                checkbox: option.checkbox.clone(),
                checked: option.checked.clone(),
                group: option.group.clone(),
                default: option.default.clone(),
                chosen: option.chosen.clone(),
                choices: option.choices.clone(),
                groups: option.groups.clone(),
            })
            .collect();
        // The two global checkboxes are loose at the top; the parts are submenus.
        let styles = choices(listed);
        let items = styles.options();
        let checkboxes_in = |group: &str| -> Vec<(String, Option<bool>)> {
            let menu = items
                .iter()
                .find_map(|item| match item {
                    MenuItem::Submenu { label, menu, .. } if label == group => Some(menu),
                    MenuItem::Submenu { .. }
                    | MenuItem::Choice { .. }
                    | MenuItem::Inert { .. }
                    | MenuItem::Separator => None,
                })
                .expect("the submenu");
            menu.items
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Choice { label, mark, .. } => Some((label.clone(), *mark)),
                    MenuItem::Submenu { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
                })
                .collect()
        };
        assert_eq!(checkboxes_in("Menus"), []);
        let labels: Vec<String> = items
            .iter()
            .map(|item| match item {
                MenuItem::Choice { label, .. }
                | MenuItem::Submenu { label, .. }
                | MenuItem::Inert { label } => label.clone(),
                MenuItem::Separator => "-".to_owned(),
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Text Outlines",
                "Softer Gradient Shading",
                "-",
                "Font",
                "Taskbar",
                "Focused windows",
                "Unfocused windows",
                "Menus",
                "Attention windows",
                "Sizes",
                "-",
                "Reset options to the style's own"
            ]
        );
    }

    #[test]
    fn an_output_of_its_own_look_can_match_every_outputs_in_each_option() {
        let option = |name: &str, kind| ListedOption {
            name: name.to_owned(),
            kind,
            label: None,
            checkbox: None,
            checked: None,
            group: None,
            default: "plain".to_owned(),
            chosen: "fancy".to_owned(),
            choices: vec!["plain".to_owned(), "fancy".to_owned()],
            groups: BTreeMap::new(),
        };
        let items = StyleChoices {
            options: vec![
                option("font", StyleOptionKind::Font),
                option("palette", StyleOptionKind::Listed),
            ],
            scope: Scope::output("DP-1"),
            matched: Some(MatchedLook {
                source: MatchedSource::Scope(Scope::default()),
                choice: LookChoice::default(),
                own_options: ["palette".to_owned()].into(),
            }),
            ..StyleChoices::default()
        }
        .options();
        let checked = |item: &MenuItem| -> Vec<String> {
            let MenuItem::Submenu { menu, .. } = item else {
                panic!("an option: {item:?}");
            };
            menu.items
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Choice {
                        label,
                        mark: Some(true),
                        ..
                    } => Some(label.clone()),
                    MenuItem::Choice { .. }
                    | MenuItem::Submenu { .. }
                    | MenuItem::Inert { .. }
                    | MenuItem::Separator => None,
                })
                .collect()
        };
        assert_eq!(checked(&items[0]), ["Match default"], "the font");
        assert_eq!(checked(&items[1]), ["fancy"], "the palette");
        let Some(MenuItem::Choice { label, .. }) = items.last() else {
            panic!("the last matches in every option: {items:?}");
        };
        assert_eq!(label, "Match default in every option");
    }

    /// Returns `items` as text: what each does, or the items of its submenu.
    fn written(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .flat_map(|item| match item {
                MenuItem::Choice {
                    label,
                    choice:
                        MenuChoice::Run {
                            command: Command::Run(action),
                            ..
                        },
                    mark,
                    ..
                } => {
                    let check = if *mark == Some(true) { "*" } else { "" };
                    vec![format!("{check}{label}: {action}")]
                }
                MenuItem::Submenu { label, menu, .. } => std::iter::once(format!("{label} >"))
                    .chain(
                        written(&menu.items)
                            .into_iter()
                            .map(|line| format!("  {line}")),
                    )
                    .collect(),
                MenuItem::Separator => vec!["-".to_owned()],
                MenuItem::Choice { label, .. } | MenuItem::Inert { label } => {
                    vec![format!("({label})")]
                }
            })
            .collect()
    }

    #[test]
    fn variants_follow_their_style_and_an_output_has_a_list_of_its_own() {
        let red = StyleBase::variant("default", "red tint");
        let bases = vec![
            StyleBase::plain("default"),
            red.clone(),
            StyleBase::plain("nord"),
        ];
        let of_output = StyleChoices {
            bases: bases.clone(),
            wider_title: Some("Match default".to_owned()),
            scope: Scope::output("DP-1"),
            ..StyleChoices::default()
        };
        let styles = StyleChoices {
            bases,
            starts_from: Some(red),
            narrower: vec![NarrowerStyles {
                label: "Only this output (DP-1)".to_owned(),
                choices: of_output,
            }],
            ..StyleChoices::default()
        };
        assert_eq!(
            written(&styles.styles()),
            [
                "Only this output (DP-1) >",
                "  *Match default: set-style --output DP-1 --match-wider",
                "  -",
                "  default: set-style --output DP-1 default",
                "  default (red tint): set-style --output DP-1 --style-variant \"red tint\" default",
                "  -",
                "  nord: set-style --output DP-1 nord",
                "-",
                "default: set-style default",
                "*default (red tint): set-style --style-variant \"red tint\" default",
                "-",
                "nord: set-style nord",
            ]
        );
    }
}
