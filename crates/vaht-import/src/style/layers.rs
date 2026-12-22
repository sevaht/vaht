//! A vaht style as layers of values.

use super::{
    Array, BTreeMap, Cell, DocumentMut, HashMap, Item, Property, StyleElement, Table, Value,
    WidgetState, Written,
};

/// A vaht style as layers: each property's value in each layer.
///
/// The layers are chosen so they give every element in every state exactly its
/// value.
#[derive(Debug, Default)]
pub(super) struct Layers {
    /// Properties for every element in every state, from `[default]`.
    pub(super) default: BTreeMap<Property, Written>,
    /// Properties for every element in one state, from `[state.<state>]`.
    pub(super) by_state: Vec<(WidgetState, BTreeMap<Property, Written>)>,
    /// Properties for one element in every state, from `[<element>]`.
    pub(super) by_element: Vec<(StyleElement, BTreeMap<Property, Written>)>,
    /// Properties for one element in one state, from `[<element>.<state>]`.
    pub(super) by_element_state: Vec<((StyleElement, WidgetState), BTreeMap<Property, Written>)>,
}

impl Layers {
    /// Returns the fewest layers that give each of `cells` its values.
    ///
    /// Property by property: the value most cells share is the default; a
    /// state, then an element, gets its own value where that spares more
    /// overrides than it costs; what is left differs per element and
    /// state.
    pub(super) fn fitting(cells: &[(StyleElement, WidgetState, Cell)]) -> Self {
        let mut layers = Self::default();
        let states: Vec<WidgetState> = <WidgetState as strum::IntoEnumIterator>::iter().collect();
        let elements: Vec<StyleElement> =
            <StyleElement as strum::IntoEnumIterator>::iter().collect();
        for property in <Property as strum::IntoEnumIterator>::iter() {
            let given: Vec<(StyleElement, WidgetState, &Written)> = cells
                .iter()
                .filter_map(|(element, state, cell)| Some((*element, *state, cell.get(&property)?)))
                .collect();
            let default = if property.is_own_geometry() {
                None
            } else {
                most_common(given.iter().map(|(.., value)| *value))
            };
            if let Some(default) = &default {
                layers.default.insert(property, default.clone());
            }
            let mut state_values: HashMap<WidgetState, Written> = HashMap::new();
            for state in default.iter().flat_map(|_| &states) {
                let in_state = || {
                    given
                        .iter()
                        .filter(|(_, given_state, _)| given_state == state)
                };
                if let Some(candidate) = most_common(in_state().map(|(.., value)| *value)) {
                    let spared = in_state()
                        .filter(|(.., value)| **value == candidate)
                        .count();
                    let kept = in_state()
                        .filter(|(.., value)| Some(*value) == default.as_ref())
                        .count();
                    if spared > kept + 1 {
                        layers
                            .layer(LayerKey::State(*state))
                            .insert(property, candidate.clone());
                        state_values.insert(*state, candidate);
                    }
                }
            }
            let inherited =
                |state: WidgetState| state_values.get(&state).or(default.as_ref()).cloned();
            for element in &elements {
                let of_element: Vec<&(StyleElement, WidgetState, &Written)> = given
                    .iter()
                    .filter(|(given_element, ..)| given_element == element)
                    .collect();
                let Some(candidate) = most_common(of_element.iter().map(|(.., value)| *value))
                else {
                    continue;
                };
                let without = of_element
                    .iter()
                    .filter(|(_, state, value)| Some(*value) != inherited(*state).as_ref())
                    .count();
                let with = of_element
                    .iter()
                    .filter(|(.., value)| **value != candidate)
                    .count();
                let element_value = (with + 1 < without).then_some(candidate);
                if let Some(value) = &element_value {
                    layers
                        .layer(LayerKey::Element(*element))
                        .insert(property, value.clone());
                }
                for (_, state, value) in of_element {
                    let resolved = element_value.clone().or_else(|| inherited(*state));
                    if Some(*value) != resolved.as_ref() {
                        layers
                            .layer(LayerKey::ElementState(*element, *state))
                            .insert(property, (*value).clone());
                    }
                }
            }
        }
        layers
    }

    /// Returns the layer `key` names, adding it if it is new.
    pub(super) fn layer(&mut self, key: LayerKey) -> &mut BTreeMap<Property, Written> {
        match key {
            LayerKey::State(state) => entry(&mut self.by_state, state),
            LayerKey::Element(element) => entry(&mut self.by_element, element),
            LayerKey::ElementState(element, state) => {
                entry(&mut self.by_element_state, (element, state))
            }
        }
    }

    /// Returns the layers as a vaht style file.
    pub(super) fn document(&self) -> DocumentMut {
        let mut document = DocumentMut::new();
        document.insert("default", Item::Table(Self::table(&self.default)));
        if !self.by_state.is_empty() {
            let mut states = Table::new();
            states.set_implicit(true);
            for (state, values) in &self.by_state {
                states.insert(state.name(), Item::Table(Self::table(values)));
            }
            document.insert("state", Item::Table(states));
        }
        for element in <StyleElement as strum::IntoEnumIterator>::iter() {
            let own = self.by_element.iter().find(|(known, _)| *known == element);
            let by_state: Vec<_> = self
                .by_element_state
                .iter()
                .filter(|((known, _), _)| *known == element)
                .collect();
            if own.is_none() && by_state.is_empty() {
                continue;
            }
            let table = Self::element_table(&mut document, element.path());
            if let Some((_, values)) = own {
                for (property, value) in values {
                    table.insert(property.key(), Item::Value(value.0.clone()));
                }
                table.set_implicit(false);
            }
            for ((_, state), values) in by_state {
                table.insert(state.name(), Item::Table(Self::table(values)));
            }
        }
        document
    }

    /// Returns the table at the dotted `path` of `document`, made implicit
    /// (shown only through its children) where it is new.
    pub(super) fn element_table<'document>(
        document: &'document mut DocumentMut,
        path: &str,
    ) -> &'document mut Table {
        let mut table = document.as_table_mut();
        for part in path.split('.') {
            let item = table.entry(part).or_insert_with(|| {
                let mut new = Table::new();
                new.set_implicit(true);
                Item::Table(new)
            });
            table = item.as_table_mut().expect("vaht style paths name tables");
        }
        table
    }

    /// Returns `values` as a table.
    pub(super) fn table(values: &BTreeMap<Property, Written>) -> Table {
        let mut table = Table::new();
        for (property, value) in values {
            table.insert(property.key(), Item::Value(value.0.clone()));
        }
        table
    }
}

/// Which layer.
#[derive(Debug, Clone, Copy)]
pub(super) enum LayerKey {
    /// `[state.<state>]`.
    State(WidgetState),
    /// `[<element>]`.
    Element(StyleElement),
    /// `[<element>.<state>]`.
    ElementState(StyleElement, WidgetState),
}

/// Returns the values kept for `key` in `layers`, adding them if new.
pub(super) fn entry<Key: PartialEq + Copy>(
    layers: &mut Vec<(Key, BTreeMap<Property, Written>)>,
    key: Key,
) -> &mut BTreeMap<Property, Written> {
    let position = layers
        .iter()
        .position(|(known, _)| *known == key)
        .unwrap_or_else(|| {
            layers.push((key, BTreeMap::new()));
            layers.len() - 1
        });
    &mut layers[position].1
}

/// Returns the value most of `values` share; the first of equals.
pub(super) fn most_common<'value>(
    values: impl Iterator<Item = &'value Written>,
) -> Option<Written> {
    let mut counts: Vec<(Written, usize)> = Vec::new();
    for value in values {
        match counts.iter_mut().find(|(known, _)| known == value) {
            Some((_, count)) => *count += 1,
            None => counts.push((value.clone(), 1)),
        }
    }
    let highest = counts.iter().map(|(_, count)| *count).max()?;
    counts
        .into_iter()
        .find(|(_, count)| *count == highest)
        .map(|(value, _)| value)
}

/// Returns `sides` (top, right, bottom, left) as a style writes padding.
///
/// It is one number when all four are the same, else the list.
pub(super) fn padding_value(sides: Array) -> Value {
    let first = sides.iter().next().and_then(Value::as_integer);
    let is_even = first.is_some() && sides.iter().all(|side| side.as_integer() == first);
    match first {
        Some(number) if is_even => Value::from(number),
        _ => Value::Array(sides),
    }
}
