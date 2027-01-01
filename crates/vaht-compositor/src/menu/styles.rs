//! The `styles` and `style-options` lists.
//!
//! [`StyleChoices`] is what one scope can choose: the style variants there are,
//! and the options of the one it has. Every output's holds the lists of the
//! output and the workspace the menu is on.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use vaht_ipc::{
    LookWithVariants, Scope, Scoped as _, StyleOptionKind, StyleVariantName, StyleVariantTitles,
    VariantFamily as _,
};
use vaht_ui::Style;

use super::model::{MenuBuilder, MenuChoice, MenuItem};
use super::scopes::{MenuPlace, OfferedScope};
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
    /// The variants there are: each style as it comes, its others after it.
    pub(crate) variants: Vec<StyleVariantName>,
    /// The variant assigned to the scope itself; none where it shows the next
    /// wider scope's.
    pub(crate) assigned: Option<StyleVariantName>,
    /// What to call showing what the next wider scope does; none for every
    /// output's, which has none wider.
    pub(crate) wider_title: Option<&'static str>,
    /// The scope.
    pub(crate) scope: Scope,
    /// The options of the variant assigned.
    pub(crate) options: VariantOptions,
    /// The lists of narrower scopes, each a submenu before the variants.
    pub(crate) narrower: Vec<NarrowerStyles>,
}

/// The options of a style variant, and what choosing one changes.
#[derive(Debug, Clone, Default)]
pub(crate) struct VariantOptions {
    /// The options, as the variant has them.
    pub(crate) listed: Vec<ListedOption>,
    /// The variant.
    pub(crate) variant: StyleVariantName,
    /// The variant a choice makes, and where it is then shown, in place of one
    /// that is built in and cannot be changed.
    pub(crate) made_instead: Option<MadeVariant>,
    /// What the variant's parent is called, whose choice an option can be left
    /// as; none where that is the style as it comes.
    pub(crate) parent_title: Option<String>,
    /// The options the variant says itself.
    pub(crate) own: BTreeSet<String>,
}

/// A style variant that is there once an option is chosen.
#[derive(Debug, Clone)]
pub(crate) struct MadeVariant {
    /// Its name.
    pub(crate) name: StyleVariantName,
    /// The scope it is assigned to.
    pub(crate) scope: Scope,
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
    /// The variants there are.
    variants: Vec<StyleVariantName>,
    /// The options of the looks listed so far.
    id_to_options: HashMap<LookId, Vec<ListedOption>>,
}

impl<'state> StyleLister<'state> {
    /// What a variant is called that a menu makes, menus having nowhere to type
    /// a name.
    const MADE_NAME: &'static str = "custom";

    /// Returns one for the configuration `config`, read from `directory`.
    pub(crate) fn new(directory: &'state Path, config: &'state Config) -> Self {
        let variants = StyleFile::available(directory)
            .iter()
            .flat_map(|style| {
                std::iter::once(StyleVariantName::built_in(style))
                    .chain(config.settings.style_variants.of_style(style))
            })
            .collect();
        Self {
            looks: &config.looks,
            library: OptionLibrary::new(directory),
            variants,
            id_to_options: HashMap::new(),
        }
    }

    /// Returns the lists of a menu at `place`, of `look`, the configuration's.
    ///
    /// The options alone are of the look in effect there.
    pub(crate) fn lists(&mut self, look: &LookWithVariants, place: &MenuPlace) -> StyleLists {
        let shown = look
            .look
            .shown_on(&place.connector, Some(place.workspace), &look.displays);
        StyleLists {
            styles: self.choices_within(look, &place.offered(&look.look, &look.displays)),
            in_effect: self.choices(look, shown.scope),
        }
    }

    /// Returns what `offered` can choose, and each narrower scope in it.
    fn choices_within(&mut self, look: &LookWithVariants, offered: &OfferedScope) -> StyleChoices {
        let mut choices = self.choices(look, offered.scope.clone());
        choices.narrower = offered
            .narrower
            .iter()
            .map(|(label, narrower)| NarrowerStyles {
                label: label.clone(),
                choices: self.choices_within(look, narrower),
            })
            .collect();
        choices
    }

    /// Returns what `scope` of `look` can choose, without any narrower scope's.
    fn choices(&mut self, look: &LookWithVariants, scope: Scope) -> StyleChoices {
        let assigned = look.assigned_to(&scope);
        let options = match &assigned {
            Some(variant) => self.options(look, &scope, variant),
            None => VariantOptions::default(),
        };
        StyleChoices {
            variants: self.variants.clone(),
            assigned,
            wider_title: look.look.wider_title(&scope, &look.displays),
            scope,
            options,
            narrower: Vec::new(),
        }
    }

    /// Returns the options of `variant`, which `look` assigns to `scope`.
    fn options(
        &mut self,
        look: &LookWithVariants,
        scope: &Scope,
        variant: &StyleVariantName,
    ) -> VariantOptions {
        let id = self.looks.id_of(scope);
        let listed = self
            .id_to_options
            .entry(id)
            .or_insert_with(|| self.library.listed(self.looks.style(id)))
            .clone();
        let made_instead = variant.is_built_in().then(|| MadeVariant {
            name: look.variants.unused_name(&variant.style, Self::MADE_NAME),
            scope: scope.clone(),
        });
        VariantOptions {
            listed,
            made_instead,
            parent_title: look
                .variants
                .parent_of(variant)
                .filter(|parent| !parent.is_built_in())
                .map(|parent| parent.title_in_style().to_owned()),
            own: look
                .variants
                .get(variant)
                .map(|said| said.style_options.keys().cloned().collect())
                .unwrap_or_default(),
            variant: variant.clone(),
        }
    }
}

impl StyleChoices {
    /// Returns the `styles` list.
    ///
    /// An item for showing what a wider scope does, a submenu for each narrower
    /// scope, then an item for each style variant. The one assigned is checked,
    /// or, if it has options, opens a submenu of them in place of the check.
    pub(super) fn styles(&self) -> Vec<MenuItem> {
        let styles: BTreeSet<&str> = self.variants.iter().map(|name| &*name.style).collect();
        let titles = StyleVariantTitles::of_styles(styles.len());
        let mut items = Vec::new();
        if let Some(title) = self.wider_title {
            items.push(self.assigning_item(title.to_owned(), None));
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
            .variants
            .iter()
            .take_while(|variant| variant.style == Style::DEFAULT_NAME)
            .count();
        for (at, variant) in self.variants.iter().enumerate() {
            // vaht's own style and its variants, then a line.
            if at == default && default > 0 {
                items.push(MenuItem::Separator);
            }
            let is_assigned = self.assigned.as_ref() == Some(variant);
            items.push(if is_assigned && !self.options.listed.is_empty() {
                MenuBuilder::submenu_of(&titles.of(variant), self.options.items())
            } else {
                self.assigning_item(titles.of(variant), Some(variant))
            });
        }
        items
    }

    /// Returns the item `label` that has the scope show `variant`, or what the
    /// next wider scope does.
    fn assigning_item(&self, label: String, variant: Option<&StyleVariantName>) -> MenuItem {
        let assignment = StyleAssignment::new(self.scope.clone(), variant.cloned());
        MenuItem::Choice {
            label,
            choice: MenuChoice::Run {
                command: Command::Run(Action::SetStyle(assignment)),
                window: None,
            },
            mark: Some(self.assigned.as_ref() == variant),
            icon: None,
        }
    }
}

impl VariantOptions {
    /// Returns the choice that has the variant say `choice` of `option`, or
    /// without one nothing.
    ///
    /// Of a built-in variant, which cannot, another is made that does and shown
    /// in its place, unless it is so already.
    fn option_choice(&self, option: &ListedOption, choice: Option<&str>) -> MenuChoice {
        let saying = |variant: &StyleVariantName| {
            Command::Run(Action::SetSetting(
                SettingChange::of_style_option(variant, &option.name, choice)
                    .expect("the options listed are named, and the variant is not built in"),
            ))
        };
        let assigning = |scope: &Scope, variant: &StyleVariantName| {
            Command::Run(Action::SetStyle(StyleAssignment::new(
                scope.clone(),
                Some(variant.clone()),
            )))
        };
        let command = match &self.made_instead {
            None => saying(&self.variant),
            Some(made) if choice == Some(option.chosen.as_str()) => {
                assigning(&made.scope, &self.variant)
            }
            Some(made) => {
                Command::Sequence(vec![saying(&made.name), assigning(&made.scope, &made.name)])
            }
        };
        MenuChoice::Run {
            command,
            window: None,
        }
    }

    /// Returns the item leaving `option` as the variant's parent has it, checked
    /// while it is; none where that is the style as it comes.
    fn matching_item(&self, option: &ListedOption) -> Option<MenuItem> {
        Some(MenuItem::Choice {
            label: format!("Same as {}", self.parent_title.as_ref()?),
            choice: self.option_choice(option, None),
            mark: Some(self.is_matching(option)),
            icon: None,
        })
    }

    /// Returns whether `option` is left as the variant's parent has it.
    fn is_matching(&self, option: &ListedOption) -> bool {
        self.parent_title.is_some() && !self.own.contains(&option.name)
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
            choice: self.option_choice(option, Some(if is_checked { unchecked } else { checked })),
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
            choice: self.option_choice(option, Some(family)),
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
    /// What leaves it as the variant's parent has it is first, then the default, a line under
    /// it, then the choices in no group, then a submenu for each group.
    fn option_submenu(&self, option: &ListedOption) -> MenuItem {
        if option.kind == StyleOptionKind::Font {
            return self.font_submenu(option);
        }
        let is_matching = self.is_matching(option);
        let item_of = |choice: &String| MenuItem::Choice {
            label: vaht_ipc::choice_title(choice),
            choice: self.option_choice(option, Some(choice)),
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
    /// which holds its options (checkboxes among them), then, unless the variant
    /// is built in, an item leaving every option as its parent has it.
    pub(super) fn items(&self) -> Vec<MenuItem> {
        if self.listed.is_empty() {
            return vec![MenuItem::Inert {
                label: "(this style has no options)".to_owned(),
            }];
        }
        let mut items = Vec::new();
        let mut plain: Vec<MenuItem> = Vec::new();
        // The groups in the order their first options come in.
        let mut grouped: Vec<(&str, Vec<MenuItem>)> = Vec::new();
        // An option with no name has no key to set it by.
        for option in self.listed.iter().filter(|option| !option.name.is_empty()) {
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
        if self.made_instead.is_none()
            && let Some(resetting) = SettingChange::resetting_options(&self.variant)
        {
            items.push(MenuItem::Separator);
            items.push(MenuItem::Choice {
                label: self.parent_title.as_ref().map_or_else(
                    || "Reset options to the style's own".to_owned(),
                    |parent| format!("Reset options to those of {parent}"),
                ),
                choice: MenuChoice::Run {
                    command: Command::Run(Action::SetSetting(resetting)),
                    window: None,
                },
                mark: None,
                icon: None,
            });
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The options `listed` of a variant `mine`, whose parent is the style as it comes.
    fn mine(listed: Vec<ListedOption>) -> VariantOptions {
        VariantOptions {
            listed,
            variant: StyleVariantName::named("classic", "mine"),
            ..VariantOptions::default()
        }
    }

    /// Returns what `choice` runs, as commands are written.
    fn command_of(choice: &MenuChoice) -> String {
        let MenuChoice::Run { command, .. } = choice else {
            panic!("it runs nothing: {choice:?}");
        };
        command
            .actions()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", then ")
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
        let items = mine(vec![option]).items();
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
            matches!(&items[2], MenuItem::Choice { choice, .. } if choice.keeps_menus_open()),
            "the menu stays open"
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
            let items = mine(vec![font]).items();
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
        let items = mine(vec![option]).items();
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
        let items = mine(vec![
            option("faces", Some("Flat faces"), None, "b"),
            option("marks", Some("Classic marks"), None, "a"),
            option("menu", None, None, "a"),
            option("titlebar", None, Some("Sizes"), "a"),
            option("taskbar", None, Some("Sizes"), "a"),
        ])
        .items();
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
        assert_eq!(
            command_of(choice),
            "set-setting style_variants.classic.mine.style_options.marks \"b\""
        );
        // Unchecking one asks for the default.
        let MenuItem::Choice { choice, .. } = &items[0] else {
            panic!("a checkbox");
        };
        assert_eq!(
            command_of(choice),
            "set-setting style_variants.classic.mine.style_options.faces \"a\""
        );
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
        let items = mine(listed).items();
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
    fn each_option_of_a_variant_can_be_left_as_its_parent_has_it() {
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
        let items = VariantOptions {
            parent_title: Some("main".to_owned()),
            own: ["palette".to_owned()].into(),
            ..mine(vec![
                option("font", StyleOptionKind::Font),
                option("palette", StyleOptionKind::Listed),
            ])
        }
        .items();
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
        assert_eq!(checked(&items[0]), ["Same as main"], "the font");
        assert_eq!(checked(&items[1]), ["fancy"], "the palette");
        let Some(MenuItem::Choice { label, .. }) = items.last() else {
            panic!("the last resets every option: {items:?}");
        };
        assert_eq!(label, "Reset options to those of main");
    }

    #[test]
    fn an_option_of_a_built_in_variant_makes_one_that_is_shown_in_its_place() {
        let shading = ListedOption {
            name: "shading".to_owned(),
            kind: StyleOptionKind::Listed,
            label: None,
            checkbox: None,
            checked: None,
            group: None,
            default: "deep".to_owned(),
            chosen: "deep".to_owned(),
            choices: vec!["deep".to_owned(), "soft".to_owned()],
            groups: BTreeMap::new(),
        };
        let items = VariantOptions {
            listed: vec![shading],
            variant: StyleVariantName::default(),
            made_instead: Some(MadeVariant {
                name: StyleVariantName::named("classic", "custom"),
                scope: Scope::output("DP-2"),
            }),
            ..VariantOptions::default()
        }
        .items();
        let [MenuItem::Submenu { menu, .. }] = items.as_slice() else {
            panic!("the option, and nothing to reset: {items:?}");
        };
        let commands: Vec<String> = menu
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Choice { choice, .. } => {
                    assert!(choice.keeps_menus_open(), "{choice:?}");
                    Some(command_of(choice))
                }
                MenuItem::Submenu { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            commands,
            [
                "set-style --output DP-2 classic",
                "set-setting style_variants.classic.custom.style_options.shading \"soft\", then \
                 set-style --output DP-2 --style-variant custom classic",
            ],
            "what it has already makes none"
        );
    }

    /// Returns `items` as text: what each does, or the items of its submenu.
    fn written(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .flat_map(|item| match item {
                MenuItem::Choice {
                    label,
                    choice: choice @ MenuChoice::Run { .. },
                    mark,
                    ..
                } => {
                    let check = if *mark == Some(true) { "*" } else { "" };
                    vec![format!("{check}{label}: {}", command_of(choice))]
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
        let red = StyleVariantName::named("classic", "red tint");
        let variants = vec![
            StyleVariantName::built_in("classic"),
            red.clone(),
            StyleVariantName::built_in("nord"),
        ];
        let of_output = StyleChoices {
            variants: variants.clone(),
            wider_title: Some("Same as Default"),
            scope: Scope::output("DP-1"),
            ..StyleChoices::default()
        };
        let styles = StyleChoices {
            variants,
            assigned: Some(red),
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
                "  *Same as Default: set-style --output DP-1 --match-wider",
                "  -",
                "  Classic: set-style --output DP-1 classic",
                "  red tint (Classic): set-style --output DP-1 --style-variant \"red tint\" classic",
                "  -",
                "  nord: set-style --output DP-1 nord",
                "-",
                "Classic: set-style classic",
                "*red tint (Classic): set-style --style-variant \"red tint\" classic",
                "-",
                "nord: set-style nord",
            ]
        );
    }
}
