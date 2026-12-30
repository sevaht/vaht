//! How often what shows changed, and what may still have to follow it.
//!
//! Most frames are drawn because a program drew in its window, which changes
//! nothing vaht itself paints or tells of windows. [`SceneChanges`] counts
//! those apart from every other change, and a [`Follower`] keeps which of the
//! others it has followed, so that work for them is not done at each frame.

/// How many times something that shows changed since vaht started.
#[derive(Debug, Default)]
pub(crate) struct SceneChanges {
    /// Every change.
    all: u64,
    /// The changes to more than what programs drew in windows that show.
    beyond_drawing: u64,
}

impl SceneChanges {
    /// Returns how many changes there were, of any kind.
    ///
    /// A picture of the screen taken before is still right while this is the
    /// same.
    pub(crate) const fn count(&self) -> u64 {
        self.all
    }

    /// Notes that a program drew in a window that shows, and nothing else.
    pub(crate) const fn note_drawing(&mut self) {
        self.all = self.all.wrapping_add(1);
    }

    /// Notes any other change, or one that may be more than a drawing.
    pub(crate) const fn note_change(&mut self) {
        self.all = self.all.wrapping_add(1);
        self.beyond_drawing = self.beyond_drawing.wrapping_add(1);
    }
}

/// Which changes something has followed, drawings aside; none at first.
#[derive(Debug, Default)]
pub(crate) struct Follower {
    /// How many there had been when it last followed them.
    followed: Option<u64>,
}

impl Follower {
    /// Follows `changes`; returns whether any but drawings came since it last
    /// did, or it never did.
    pub(crate) fn catch_up(&mut self, changes: &SceneChanges) -> bool {
        self.followed.replace(changes.beyond_drawing) != Some(changes.beyond_drawing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_never_followed_is_followed_once() {
        let changes = SceneChanges::default();
        let mut follower = Follower::default();
        assert!(follower.catch_up(&changes));
        assert!(!follower.catch_up(&changes));
    }

    #[test]
    fn a_drawing_is_counted_but_not_followed() {
        let mut changes = SceneChanges::default();
        let mut follower = Follower::default();
        follower.catch_up(&changes);
        changes.note_drawing();
        assert_eq!(changes.count(), 1);
        assert!(!follower.catch_up(&changes));
    }

    #[test]
    fn each_follower_follows_every_other_change() {
        let mut changes = SceneChanges::default();
        let mut followers = [Follower::default(), Follower::default()];
        for follower in &mut followers {
            follower.catch_up(&changes);
        }
        changes.note_change();
        changes.note_drawing();
        for follower in &mut followers {
            assert!(follower.catch_up(&changes));
            assert!(!follower.catch_up(&changes));
        }
    }
}
