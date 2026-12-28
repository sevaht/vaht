//! The options of each style the window has asked vaht about, and those it has
//! read again since.
//!
//! A style's file can change while the window is open, and the newer options
//! wait until the person reloads them.

use std::collections::HashMap;

use vaht_ipc::StyleOptionChoice;

/// A style's options, or why its file cannot be read.
pub type OptionList = Result<Vec<StyleOptionChoice>, String>;

/// What is known of one style's options.
#[derive(Debug, Clone, PartialEq)]
enum Known {
    /// Asked about, not yet answered.
    Asked,
    /// Answered.
    Read {
        /// The options shown.
        shown: OptionList,
        /// Options read since that differ from those shown: the file
        /// changed.
        newer: Option<OptionList>,
    },
}

/// What is known of a style's options when they are wanted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wanted<'lists> {
    /// Nothing yet, and vaht is to be asked now: the first time.
    ToAsk,
    /// Nothing yet: vaht was asked.
    Asked,
    /// The options shown.
    Shown(&'lists OptionList),
}

impl<'lists> Wanted<'lists> {
    /// Returns the options shown, if vaht has said.
    #[must_use]
    pub const fn options(self) -> Option<&'lists OptionList> {
        match self {
            Self::ToAsk | Self::Asked => None,
            Self::Shown(options) => Some(options),
        }
    }
}

/// The options of each style asked about, by the style's name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleOptionLists {
    /// What is known of each.
    by_style: HashMap<String, Known>,
}

impl StyleOptionLists {
    /// Returns what is known of `style`'s options, noting it as asked about
    /// the first time.
    pub fn wanted(&mut self, style: &str) -> Wanted<'_> {
        let is_new = !self.by_style.contains_key(style);
        let known = self
            .by_style
            .entry(style.to_owned())
            .or_insert(Known::Asked);
        match known {
            Known::Asked if is_new => Wanted::ToAsk,
            Known::Asked => Wanted::Asked,
            Known::Read { shown, .. } => Wanted::Shown(shown),
        }
    }

    /// Returns the options of `style` shown, if vaht has said them.
    #[must_use]
    pub fn shown(&self, style: &str) -> Option<&OptionList> {
        match self.by_style.get(style)? {
            Known::Asked => None,
            Known::Read { shown, .. } => Some(shown),
        }
    }

    /// Takes what vaht said of `style`'s options.
    ///
    /// They are shown if they are the first, kept aside if they differ from
    /// those shown.
    pub fn read(&mut self, style: String, options: OptionList) {
        let known = self.by_style.entry(style).or_insert(Known::Asked);
        match known {
            Known::Asked => {
                *known = Known::Read {
                    shown: options,
                    newer: None,
                };
            }
            Known::Read { shown, newer } => {
                *newer = (*shown != options).then_some(options);
            }
        }
    }

    /// Returns the styles whose options have been read, to read again: the
    /// configuration changed, maybe their files.
    #[must_use]
    pub fn to_read_again(&self) -> Vec<String> {
        let mut styles: Vec<String> = self
            .by_style
            .iter()
            .filter(|(_, known)| matches!(known, Known::Read { .. }))
            .map(|(style, _)| style.clone())
            .collect();
        styles.sort_unstable();
        styles
    }

    /// Returns whether `style`'s file changed since its options were shown.
    #[must_use]
    pub fn has_newer(&self, style: &str) -> bool {
        matches!(
            self.by_style.get(style),
            Some(Known::Read { newer: Some(_), .. })
        )
    }

    /// Shows the newer options of `style`, if there are.
    pub fn show_newer(&mut self, style: &str) {
        if let Some(Known::Read { shown, newer }) = self.by_style.get_mut(style)
            && let Some(options) = newer.take()
        {
            *shown = options;
        }
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::StyleOptionKind;

    use super::*;

    /// Returns an option named `name`, with no choices.
    fn option(name: &str) -> StyleOptionChoice {
        StyleOptionChoice {
            name: name.to_owned(),
            kind: StyleOptionKind::Listed,
            label: None,
            checkbox: None,
            group: None,
            default: String::new(),
            chosen: String::new(),
            choices: Vec::new(),
            groups: [].into(),
        }
    }

    #[test]
    fn a_style_is_asked_about_once_and_its_first_options_are_shown() {
        let mut lists = StyleOptionLists::default();
        assert_eq!(lists.wanted("dark"), Wanted::ToAsk);
        assert_eq!(lists.wanted("dark"), Wanted::Asked, "asked already");
        assert_eq!(lists.to_read_again(), Vec::<String>::new(), "not yet read");
        lists.read("dark".to_owned(), Ok(vec![option("size")]));
        assert_eq!(
            lists.wanted("dark"),
            Wanted::Shown(&Ok(vec![option("size")]))
        );
        assert_eq!(lists.to_read_again(), ["dark"]);
    }

    #[test]
    fn the_options_shown_are_looked_up_without_asking() {
        let mut lists = StyleOptionLists::default();
        assert_eq!(lists.shown("dark"), None);
        assert_eq!(lists.wanted("dark"), Wanted::ToAsk, "not noted as asked");
        assert_eq!(lists.shown("dark"), None, "asked, not answered");
        lists.read("dark".to_owned(), Ok(vec![option("size")]));
        assert_eq!(lists.shown("dark"), Some(&Ok(vec![option("size")])));
    }

    #[test]
    fn options_read_again_wait_aside_until_shown_and_the_same_ones_clear_them() {
        let mut lists = StyleOptionLists::default();
        lists.read("dark".to_owned(), Ok(vec![option("size")]));
        lists.read("dark".to_owned(), Ok(vec![option("size")]));
        assert!(!lists.has_newer("dark"), "the same");
        lists.read("dark".to_owned(), Ok(vec![option("size"), option("gap")]));
        assert!(lists.has_newer("dark"));
        assert_eq!(
            lists.wanted("dark").options(),
            Some(&Ok(vec![option("size")])),
            "still"
        );
        lists.show_newer("dark");
        assert!(!lists.has_newer("dark"));
        assert_eq!(
            lists.wanted("dark").options(),
            Some(&Ok(vec![option("size"), option("gap")]))
        );
        lists.read("dark".to_owned(), Err("gone".to_owned()));
        lists.read("dark".to_owned(), Ok(vec![option("size"), option("gap")]));
        assert!(!lists.has_newer("dark"), "back as shown");
    }
}
