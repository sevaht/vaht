//! What the Style and Interface tabs decide alike: the variant each scope
//! shows, and the one being edited, with its name, its parent and what uses it.
//!
//! Each function is for the kind of variant its `Name` names.

use vaht_ipc::{Scope, Scoped as _, VariantFamily as _};
use vaht_settings_model::outputs::variants::{
    self, NewVariant, Variant, VariantUses, parent_once_absorbed,
};

use super::columns::Offered;
use super::{Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// What a new variant is called until the person types another name.
const NEW_NAME: &str = "custom";

/// What a scope can be given to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VariantChoice<Name> {
    /// What the next wider scope shows.
    Wider,
    /// This variant.
    Variant(Name),
    /// A new one, which is to be given a name.
    New,
}

/// What the name being typed for a variant is for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum VariantNaming<Name: Variant> {
    /// A new one.
    New(NewVariant<Name>),
    /// This one, which has another now.
    Rename(Name),
}

/// The variant chosen to edit, in place of the one the selected output shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChosenVariant<Name> {
    /// The variant.
    variant: Name,
    /// The scope that was selected: selecting another edits what that shows.
    selected: Scope,
}

/// What a person is asked before a variant takes an irreversible step or one
/// whose effect shows nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// The question.
    pub(crate) headline: String,
    /// What comes of it.
    pub(crate) consequence: String,
}

/// A name of a kind of variant a tab shows and edits.
pub(crate) trait TabVariant: Variant {
    /// Returns the variant chosen to edit in `state`, if one is.
    fn chosen<L: Link>(state: &Outputs<L>) -> Option<&ChosenVariant<Self>>;

    /// Has `chosen` be the variant chosen to edit in `state`.
    fn choose<L: Link>(state: &mut Outputs<L>, chosen: Option<ChosenVariant<Self>>);

    /// Returns every variant there is, in the order listed.
    fn all<L: Link>(state: &Outputs<L>) -> Vec<Self>;

    /// Returns what it is called among them all.
    fn title<L: Link>(&self, state: &Outputs<L>) -> String;

    /// Returns what it is called among those it could be the parent of.
    fn title_beside(&self) -> &str;

    /// Returns the naming of `naming`, `typed` so far.
    fn naming(naming: VariantNaming<Self>, typed: String) -> Naming;

    /// Returns what has vaht call it `name`; none for a built-in one.
    fn renaming(&self, name: &str) -> Option<Command>;

    /// Returns what has vaht remove it, all that uses it using its parent; none
    /// for a built-in one.
    fn removing(&self) -> Option<Command>;

    /// Returns what it takes on when it absorbs its parent, each as the tab
    /// calls it.
    fn taken_on<L: Link>(&self, state: &Outputs<L>) -> Vec<String>;
}

impl<L: Link> Outputs<L> {
    /// Does what `choice` says of what `scope` shows; for a new variant, its
    /// name is asked for first.
    pub(crate) fn choose_variant<Name: TabVariant>(
        &mut self,
        scope: &Scope,
        choice: &VariantChoice<Name>,
    ) {
        match choice {
            VariantChoice::Wider => self.assign_variant::<Name>(scope, None),
            VariantChoice::Variant(variant) => self.assign_variant(scope, Some(variant)),
            VariantChoice::New => {
                let parent = Name::shown_at(&Name::shown_in(&self.model), scope);
                self.start_naming_variant(NewVariant {
                    parent,
                    change: None,
                    scope: Some(scope.clone()),
                });
            }
        }
    }

    /// Has `scope` show `variant`, or without one what the next wider scope
    /// does: into the profile not in use, which the window keeps, or by vaht.
    pub(crate) fn assign_variant<Name: TabVariant>(
        &mut self,
        scope: &Scope,
        variant: Option<&Name>,
    ) {
        let edits = Name::assigning(&Name::shown_in(&self.model), scope, variant);
        match Name::edit_shown(&mut self.model, edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
        // What was just chosen is what is looked at.
        self.edit_variant(Name::shown_at(&Name::shown_in(&self.model), scope));
    }

    /// Returns what `scope` can show: what the next wider scope does, where there
    /// is one, each variant, and a new one.
    ///
    /// One it is assigned that is not there any more is after the others.
    pub(crate) fn variants_offered<Name: TabVariant>(
        &self,
        scope: &Scope,
    ) -> Vec<Offered<VariantChoice<Name>>> {
        let shown = Name::shown_in(&self.model);
        let wider = Name::choices(&shown)
            .wider_title(scope, &self.model.displays())
            .map(|title| Offered {
                value: VariantChoice::Wider,
                title: title.to_owned(),
            });
        let known = Name::all(self);
        let missing = Name::assigned_to(&shown, scope)
            .filter(|assigned| !known.contains(assigned))
            .map(|assigned| Offered {
                title: format!("{}, which is not there", assigned.title(self)),
                value: VariantChoice::Variant(assigned),
            });
        wider
            .into_iter()
            .chain(known.into_iter().map(|variant| Offered {
                title: variant.title(self),
                value: VariantChoice::Variant(variant),
            }))
            .chain(missing)
            .chain([Offered {
                value: VariantChoice::New,
                title: "New variant…".to_owned(),
            }])
            .collect()
    }

    /// Returns what `scope` is given to show.
    pub(crate) fn variant_choice<Name: TabVariant>(&self, scope: &Scope) -> VariantChoice<Name> {
        Name::assigned_to(&Name::shown_in(&self.model), scope)
            .map_or(VariantChoice::Wider, VariantChoice::Variant)
    }

    /// Returns the variant being edited: the one chosen, or the one the selected
    /// output shows.
    pub(crate) fn edited_variant<Name: TabVariant>(&self) -> Name {
        let shown = Name::shown_in(&self.model);
        let selected = self.selected_scope();
        Name::chosen(self)
            .filter(|chosen| {
                chosen.selected == selected && Name::family(&shown).contains(&chosen.variant)
            })
            .map_or_else(
                || self.shown_variant(&selected),
                |chosen| chosen.variant.clone(),
            )
    }

    /// Returns the variant `scope` shows: the built-in one where the one named
    /// is not there.
    fn shown_variant<Name: TabVariant>(&self, scope: &Scope) -> Name {
        let shown = Name::shown_in(&self.model);
        let named = Name::shown_at(&shown, scope);
        let family = Name::family(&shown);
        if family.contains(&named) {
            named
        } else {
            family.built_in_for(&named)
        }
    }

    /// Edits the variant `variant`, until another output or workspace is
    /// selected.
    pub(crate) fn edit_variant<Name: TabVariant>(&mut self, variant: Name) {
        let selected = self.selected_scope();
        Name::choose(self, Some(ChosenVariant { variant, selected }));
    }

    /// Edits the variant `scope` shows, and selects its output.
    pub(crate) fn edit_variant_of<Name: TabVariant>(&mut self, scope: &Scope) {
        self.select_scope(scope);
        self.edit_variant(self.shown_variant::<Name>(scope));
    }

    /// Returns what uses the variant edited, as people are told.
    pub(crate) fn uses_of_edited<Name: TabVariant>(&self) -> VariantUses {
        self.uses_of(&self.edited_variant::<Name>())
    }

    /// Returns what uses `variant`, as people are told.
    fn uses_of<Name: TabVariant>(&self, variant: &Name) -> VariantUses {
        self.model
            .variant_uses(variant, |variant| variant.title(self))
    }

    /// Makes `change` to the variant edited.
    ///
    /// A built-in one cannot be changed, so a name is asked for, of a new one
    /// whose parent it is and that is then shown in its place.
    pub(crate) fn change_variant<Name: TabVariant>(&mut self, change: Name::Change) {
        let edited: Name = self.edited_variant();
        let shown = Name::shown_in(&self.model);
        if edited.given_name().is_none() {
            let selected = self.selected_scope();
            let scope = (self.shown_variant::<Name>(&selected) == edited).then(|| {
                selected
                    .widening(&self.model.displays())
                    .into_iter()
                    .find(|scope| Name::assigned_to(&shown, scope).is_some())
                    .unwrap_or_default()
            });
            self.start_naming_variant(NewVariant {
                parent: edited,
                change: Some(change),
                scope,
            });
            return;
        }
        let edits = edited.edits(Name::family(&shown), &change);
        if !edits.is_empty() {
            self.send_settings(edits);
        }
    }

    /// Starts typing the name of the variant `new`.
    fn start_naming_variant<Name: TabVariant>(&mut self, new: NewVariant<Name>) {
        let shown = Name::shown_in(&self.model);
        let name = variants::unused_name(Name::family(&shown), &new.parent, NEW_NAME);
        self.naming = Some(Name::naming(VariantNaming::New(new), name));
    }

    /// Starts typing the name of a new variant, whose parent is the one edited,
    /// and which nothing shows yet.
    pub(crate) fn start_child_of_edited<Name: TabVariant>(&mut self) {
        self.start_naming_variant(NewVariant {
            parent: self.edited_variant::<Name>(),
            change: None,
            scope: None,
        });
    }

    /// Starts typing a new name for the variant edited, if it has one.
    pub(crate) fn start_rename_variant<Name: TabVariant>(&mut self) {
        let edited: Name = self.edited_variant();
        self.naming = edited
            .given_name()
            .map(str::to_owned)
            .map(|name| Name::naming(VariantNaming::Rename(edited), name));
    }

    /// Returns whether `naming` can be given `name`: no variant has it.
    pub(super) fn can_name_variant<Name: TabVariant>(
        &self,
        naming: &VariantNaming<Name>,
        name: &str,
    ) -> bool {
        let beside = match naming {
            VariantNaming::New(new) => &new.parent,
            VariantNaming::Rename(variant) => variant,
        };
        let shown = Name::shown_in(&self.model);
        variants::name_problem(Name::family(&shown), &beside.beside(name.trim())).is_none()
    }

    /// Gives `naming` the name `name`: makes the new variant, or calls the one
    /// there is that, wherever it is named. It is then edited.
    pub(super) fn name_variant<Name: TabVariant>(
        &mut self,
        naming: VariantNaming<Name>,
        name: &str,
    ) {
        let name = name.trim();
        match naming {
            VariantNaming::New(new) => {
                let Some(edits) = new.edits(&Name::shown_in(&self.model), name) else {
                    return;
                };
                match self.model.add_variant::<Name>(edits) {
                    Ok(edits) => self.send_settings(edits),
                    Err(why) => self.problem = Some(why),
                }
                self.edit_variant(new.parent.beside(name));
            }
            VariantNaming::Rename(variant) => {
                let renamed = variant.beside(name);
                if self.uses_of(&variant).is_empty() {
                    let shown = Name::shown_in(&self.model);
                    let edits = variants::renaming_unused(Name::family(&shown), &variant, &renamed);
                    if let Some(edits) = edits.filter(|_| renamed != variant) {
                        self.send_settings(edits);
                    }
                } else if let Some(command) = variant.renaming(name) {
                    self.send(command);
                }
                self.edit_variant(renamed);
            }
        }
    }

    /// Returns whether the variant edited, which `uses` use, can be renamed or
    /// deleted now.
    ///
    /// One that nothing uses can be: that waits to be saved as any change does.
    /// What uses it may be in files the window does not show, which are written
    /// at once, so nothing may wait to be saved then.
    pub(crate) fn can_rewrite_variant(&self, uses: &VariantUses) -> bool {
        uses.is_empty() || self.model.unsaved().is_empty()
    }

    /// Returns what to ask before the variant edited is deleted, `uses` using
    /// it.
    pub(crate) fn deletion_asked<Name: TabVariant>(&self, uses: &VariantUses) -> Asked {
        let edited: Name = self.edited_variant();
        let parent = self
            .parent_of_edited::<Name>()
            .map(|parent| parent.title_beside().to_owned())
            .unwrap_or_default();
        let consequence = if uses.is_empty() {
            "Nothing uses it. If it was ever saved, Revert brings it back until you save."
                .to_owned()
        } else {
            format!(
                "{} It is taken out of the files now; there is no undoing it.",
                uses.once_removed(&parent)
            )
        };
        Asked {
            headline: format!("Delete the {} {}?", Name::KIND, edited.title(self)),
            consequence,
        }
    }

    /// Deletes the variant `variant`, which `uses` are known to use: they are to
    /// use its parent.
    ///
    /// With none, it goes as any change does, once saved.
    pub(crate) fn delete_variant<Name: TabVariant>(&mut self, variant: &Name, uses: &VariantUses) {
        if !uses.is_empty() {
            if let Some(command) = variant.removing() {
                self.send(command);
            }
        } else if let Some(edit) = variants::removing_unused(variant) {
            self.send_settings(vec![edit]);
        }
    }

    /// Returns what can be the parent of the variant edited, one that is and
    /// cannot be last.
    pub(crate) fn parents_offered<Name: TabVariant>(&self) -> Vec<Offered<Name>> {
        let shown = Name::shown_in(&self.model);
        let known = Name::family(&shown).parents_for(&self.edited_variant());
        let other = self
            .parent_of_edited::<Name>()
            .filter(|parent| !known.contains(parent))
            .map(|parent| Offered {
                title: format!("{}, which it cannot be", parent.title_beside()),
                value: parent,
            });
        known
            .into_iter()
            .map(|parent| Offered {
                title: parent.title_beside().to_owned(),
                value: parent,
            })
            .chain(other)
            .collect()
    }

    /// Returns the parent of the variant edited; none for a built-in one.
    pub(crate) fn parent_of_edited<Name: TabVariant>(&self) -> Option<Name> {
        Name::family(&Name::shown_in(&self.model)).parent_of(&self.edited_variant())
    }

    /// Returns what to ask before the variant edited absorbs its parent; none
    /// where it has none but the built-in one.
    pub(crate) fn absorbing_asked<Name: TabVariant>(&self) -> Option<Asked> {
        let edited: Name = self.edited_variant();
        let shown = Name::shown_in(&self.model);
        let next = parent_once_absorbed(Name::family(&shown), &edited)?;
        let parent = self.parent_of_edited::<Name>()?;
        let [name, parent, next] = [&edited, &parent, &next].map(Name::title_beside);
        let taken_on = edited.taken_on(self);
        let taken_on = if taken_on.is_empty() {
            format!("Nothing in it comes from {parent} now.")
        } else {
            format!(
                "What it has from {parent} becomes its own: {}.",
                taken_on.join(", ")
            )
        };
        Some(Asked {
            headline: format!("Have {name} absorb its parent, {parent}?"),
            consequence: format!(
                "{name} stays the same. {taken_on} Its parent is then {next}, so later changes \
                 to {parent} no longer reach it. {parent} is not changed. Revert undoes this \
                 until it is saved."
            ),
        })
    }

    /// Has the variant edited say itself all it has from its parent, whose
    /// parent then is its own.
    pub(crate) fn absorb_parent<Name: TabVariant>(&mut self) {
        self.change_variant::<Name>(Name::absorbing_parent());
    }
}
