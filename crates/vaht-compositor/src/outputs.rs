//! The outputs vaht shows on, and where each sits in global space.
//!
//! The backend finds the outputs and draws into them; [`Outputs`] knows
//! their layout: which are on, which one is primary, where each is, and
//! which one a point or an area belongs to. It sets them up as
//! `outputs.toml` says, profiles included ([`Outputs::configure`],
//! [`Outputs::apply_profile`]), asking the backend ([`OutputControl`]) for
//! what only it can do. An output's position lives in its own state,
//! which the backend reads when it draws, so the layout has one owner and
//! the backend never keeps a copy.

mod arrangement;
mod snapshot;

pub(crate) use self::snapshot::OutputsSnapshot;

use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use vaht_ipc::DisplayNames;

use self::arrangement::Arrangement;
use crate::config::{
    HdrRequest, LidClosed, LiveOutput, OutputEntry, OutputIdentity, OutputPlan, OutputProfile,
    OutputSettings, OutputTransform, SmithayTransform, Vrr, WantedMode,
};

/// What only the backend can do to an output.
pub(crate) trait OutputControl {
    /// Turns `output` on or off: clients see only outputs that are on, and
    /// only those are drawn.
    fn set_enabled(&mut self, output: &Output, is_enabled: bool);

    /// Sets `output`'s mode to the one nearest `mode`, or its preferred one
    /// without it.
    fn set_mode(&mut self, output: &Output, mode: Option<WantedMode>);

    /// Turns `output` as `transform` says.
    fn set_transform(&mut self, output: &Output, transform: Transform);
}

/// What changed when the outputs were set up again, for the hooks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct OutputChanges {
    /// The profile just applied, if one was.
    pub(crate) applied_profile: Option<String>,
    /// The new primary output's connector, if it changed.
    pub(crate) primary: Option<String>,
}

/// The outputs on, the primary one first, and those off.
#[derive(Debug, Clone)]
pub(crate) struct Outputs {
    /// Where windows open and the taskbar shows by default.
    primary: Output,
    /// The rest of those on, in the order the backend found them.
    others: Vec<Output>,
    /// Every output the backend has, on or off, in the order it found
    /// them.
    connected: Vec<Output>,
    /// The name of the profile applied, if one is.
    profile: Option<String>,
    /// Whether the outputs were since arranged otherwise than that profile
    /// says, which stays in use.
    is_rearranged: bool,
    /// The connector `cycle-primary-output` made primary, which stays so
    /// while it is on.
    chosen_primary: Option<String>,
    /// Whether the laptop's lid is closed.
    is_lid_closed: bool,
    /// The entry each output that is on was last set up by, if one was.
    ///
    /// What it asks of the output besides the layout (VRR, HDR) holds for an
    /// arrangement made by hand too, which no file says.
    followed: Vec<(Output, OutputEntry)>,
    /// Each connector's output as it was last on, by connector.
    ///
    /// It is what it returns to when it is turned on or plugged in again,
    /// whatever set it up last (a profile, the person, a program).
    remembered: Vec<(String, OutputEntry)>,
    /// The outputs a closed lid turned off, which opening it turns on.
    turned_off_by_lid: Vec<Output>,
    /// The outputs found while the layout was held, to set up once it is
    /// not.
    found_while_held: Vec<Output>,
}

impl Outputs {
    /// The size of the placeholder output, which no client sees.
    const PLACEHOLDER_SIZE: (i32, i32) = (1920, 1080);
    /// The placeholder's refresh rate in millihertz (60 Hz).
    const PLACEHOLDER_REFRESH_MILLIHERTZ: i32 = 60_000;

    /// The connector names, by prefix, of a laptop's own screen: embedded
    /// `DisplayPort`, LVDS and MIPI DSI.
    const INTERNAL_PANEL_PREFIXES: [&'static str; 3] = ["eDP", "LVDS", "DSI"];

    /// The outputs `first` and `rest`, the backend's, all on and laid out side
    /// by side.
    ///
    /// They go from the left in that order, their tops level.
    pub(crate) fn in_a_row(first: Output, rest: Vec<Output>) -> Self {
        let connected = std::iter::once(first.clone())
            .chain(rest.iter().cloned())
            .collect();
        let outputs = Self {
            primary: first,
            others: rest,
            connected,
            profile: None,
            is_rearranged: false,
            chosen_primary: None,
            is_lid_closed: false,
            followed: Vec::new(),
            remembered: Vec::new(),
            turned_off_by_lid: Vec::new(),
            found_while_held: Vec::new(),
        };
        Self::lay_out_in_a_row(0, outputs.iter());
        outputs
    }

    /// No output yet: a placeholder no client sees holds the layout until
    /// an output is plugged in.
    pub(crate) fn waiting() -> Self {
        let placeholder = Output::new(
            "NONE".to_owned(),
            smithay::output::PhysicalProperties {
                size: (0, 0).into(),
                subpixel: smithay::output::Subpixel::Unknown,
                make: "vaht".to_owned(),
                model: "placeholder".to_owned(),
                serial_number: String::new(),
            },
        );
        placeholder.change_current_state(
            Some(smithay::output::Mode {
                size: Self::PLACEHOLDER_SIZE.into(),
                refresh: Self::PLACEHOLDER_REFRESH_MILLIHERTZ,
            }),
            None,
            None,
            Some((0, 0).into()),
        );
        Self {
            primary: placeholder,
            others: Vec::new(),
            connected: Vec::new(),
            profile: None,
            is_rearranged: false,
            chosen_primary: None,
            is_lid_closed: false,
            followed: Vec::new(),
            remembered: Vec::new(),
            turned_off_by_lid: Vec::new(),
            found_while_held: Vec::new(),
        }
    }

    /// Returns whether `connector` is a laptop's own screen.
    fn is_internal_panel(connector: &str) -> bool {
        Self::INTERNAL_PANEL_PREFIXES
            .iter()
            .any(|prefix| connector.starts_with(prefix))
    }

    /// Returns the laptop's own screen, if it is on.
    pub(crate) fn internal_panel(&self) -> Option<&Output> {
        self.iter()
            .find(|output| Self::is_internal_panel(&output.name()))
    }

    /// Returns whether the laptop's lid is closed.
    pub(crate) const fn is_lid_closed(&self) -> bool {
        self.is_lid_closed
    }

    /// Returns the outputs a closed lid hides under `settings`: the
    /// laptop's own screens, unless nothing else is connected.
    fn hidden_by_lid(&self, settings: &OutputSettings) -> Vec<Output> {
        if !self.is_lid_closed || settings.lid_closed == LidClosed::Ignore {
            return Vec::new();
        }
        let (panels, others): (Vec<_>, Vec<_>) = self
            .connected
            .iter()
            .partition(|output| Self::is_internal_panel(&output.name()));
        if others.is_empty() {
            Vec::new()
        } else {
            panels.into_iter().cloned().collect()
        }
    }

    /// Notes that the lid is `is_closed` without setting anything up: for
    /// the start, before the first arrangement.
    pub(crate) const fn note_lid_closed(&mut self, is_closed: bool) {
        self.is_lid_closed = is_closed;
    }

    /// Notes that the lid is now `is_closed` and sets the outputs up again.
    ///
    /// Its display counts as unplugged while it is closed: it is turned off
    /// (unless it is the only one), and turned on again when the lid opens,
    /// as it was. No profile is applied or chosen.
    pub(crate) fn set_lid_closed(
        &mut self,
        is_closed: bool,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        if self.is_lid_closed == is_closed {
            return OutputChanges::default();
        }
        tracing::info!(is_closed, "lid changed");
        self.note_lid_closed(is_closed);
        let before = self.primary.name();
        if is_closed {
            self.hide_for_lid(settings, backend);
        } else {
            for panel in std::mem::take(&mut self.turned_off_by_lid) {
                if self.connected.contains(&panel) {
                    self.bring_on(&panel, settings, backend);
                }
            }
        }
        self.changes_since(&before)
    }

    /// Turns off the outputs a closed lid hides, once another is on to show in
    /// their place.
    ///
    /// One that is connected and was off is turned on first.
    fn hide_for_lid(&mut self, settings: &OutputSettings, backend: &mut impl OutputControl) {
        let hidden = self.hidden_by_lid(settings);
        if hidden.is_empty() {
            return;
        }
        if self.iter().all(|on| hidden.contains(on))
            && let Some(other) = self
                .connected
                .iter()
                .find(|output| !hidden.contains(output))
                .cloned()
        {
            self.bring_on(&other, settings, backend);
        }
        if self.iter().all(|on| hidden.contains(on)) {
            return;
        }
        for panel in hidden {
            if self.iter().any(|on| *on == panel) {
                self.take_off(&panel, backend);
                self.turned_off_by_lid.push(panel);
            }
        }
    }

    /// Returns the changes since the primary output was `before`.
    fn changes_since(&self, before: &str) -> OutputChanges {
        let primary = self.primary.name();
        OutputChanges {
            applied_profile: None,
            primary: (primary != before).then_some(primary),
        }
    }

    /// Follows `output` having changed (a new preferred mode, say).
    ///
    /// It takes the mode it follows, else its preferred one, and no output
    /// moves unless it now overlaps another, which goes to the right of it. No
    /// profile is chosen.
    pub(crate) fn changed(
        &mut self,
        output: &Output,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        if self.iter().any(|on| on == output) {
            let mode = self.followed(output).and_then(|entry| entry.mode);
            backend.set_mode(output, mode);
        }
        let mut placed = vec![Self::geometry(output)];
        let mut rest: Vec<&Output> = self.iter().filter(|other| *other != output).collect();
        rest.sort_by_key(|other| Self::head_order(other));
        for other in rest {
            while let Some(shared) = placed
                .iter()
                .find(|area| area.intersection(Self::geometry(other)).is_some())
            {
                let corner = (shared.loc.x + shared.size.w, other.current_location().y);
                other.change_current_state(None, None, None, Some(corner.into()));
            }
            placed.push(Self::geometry(other));
        }
        self.remember(settings);
        OutputChanges::default()
    }

    /// Turns `output` off, which is on: the primary one is replaced by the
    /// next one on. At least one stays on, so this is for a caller that
    /// makes sure of it ([`Self::ensure_one_on`]).
    fn take_off(&mut self, output: &Output, backend: &mut impl OutputControl) {
        backend.set_enabled(output, false);
        self.others.retain(|other| other != output);
        self.followed.retain(|(followed, _)| followed != output);
        if self.primary == *output && !self.others.is_empty() {
            self.primary = self.others.remove(0);
        }
    }

    /// Turns on the first output connected that no closed lid hides, if none
    /// is on.
    fn ensure_one_on(&mut self, settings: &OutputSettings, backend: &mut impl OutputControl) {
        if self.connected.contains(&self.primary) {
            return;
        }
        let hidden = self.hidden_by_lid(settings);
        let Some(first) = self
            .connected
            .iter()
            .find(|output| !hidden.contains(output))
            .cloned()
        else {
            return;
        };
        tracing::warn!(output = first.name(), "no output is on; one is turned on");
        self.turned_off_by_lid.retain(|off| *off != first);
        self.bring_on(&first, settings, backend);
        if self.others.is_empty() {
            // What it follows says it is off, but one has to be on.
            Arrangement::set_up(backend, &first, None);
            first.change_current_state(None, None, None, Some((0, 0).into()));
            self.others.push(first);
        }
        self.primary = self.others.remove(0);
    }

    /// Turns `output` on, as it was last on, else as the profile applied sets
    /// it up.
    ///
    /// Failing both, it is as it is found.
    ///
    /// The others stay where they are.
    ///
    /// Its place is where it was, unless that overlaps an output on, then to
    /// the right of them. It is left off if what it follows says it is off.
    fn bring_on(
        &mut self,
        output: &Output,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) {
        let identity = Self::identity(output);
        let identities = self.connected_identities(settings);
        let connected: Vec<_> = identities.iter().map(OwnedIdentity::as_identity).collect();
        let profile = self
            .profile
            .as_deref()
            .and_then(|name| settings.profile(name));
        let entry = self
            .remembered
            .iter()
            .find(|(connector, _)| *connector == identity.connector)
            .map(|(_, entry)| entry.clone())
            .or_else(
                || match settings.plan(profile, identity.as_identity(), &connected) {
                    OutputPlan::Follows(entry) => Some(entry.clone()),
                    OutputPlan::Unlisted | OutputPlan::Off => None,
                },
            );
        if entry.as_ref().is_some_and(|entry| !entry.enabled) {
            backend.set_enabled(output, false);
            return;
        }
        Arrangement::set_up(backend, output, entry.as_ref());
        let others = self.iter().map(Self::geometry).collect::<Vec<_>>();
        let right = others
            .iter()
            .map(|area| area.loc.x + area.size.w)
            .max()
            .unwrap_or(0);
        let wanted = entry
            .as_ref()
            .and_then(|entry| entry.position)
            .map(|[x, y]| Point::from((x, y)));
        let fits = |corner: Point<i32, Logical>| {
            let area = Rectangle::new(corner, Self::geometry(output).size);
            others
                .iter()
                .all(|other| other.intersection(area).is_none())
        };
        let corner = wanted
            .filter(|corner| fits(*corner))
            .unwrap_or_else(|| (right, 0).into());
        output.change_current_state(None, None, None, Some(corner));
        if let Some(entry) = entry {
            self.followed.retain(|(followed, _)| followed != output);
            self.followed.push((output.clone(), entry));
        }
        self.others.push(output.clone());
        self.remember(settings);
        tracing::info!(
            output = output.name(),
            area = ?Self::geometry(output),
            "output turned on"
        );
    }

    /// Notes each output on as it is, to be as it was when it is turned on
    /// again.
    fn remember(&mut self, settings: &OutputSettings) {
        for live in self.live(settings) {
            if !live.is_enabled {
                continue;
            }
            let mut entry = live.to_entry();
            entry.primary = false;
            match self
                .remembered
                .iter_mut()
                .find(|(connector, _)| *connector == live.connector)
            {
                Some((_, remembered)) => *remembered = entry,
                None => self.remembered.push((live.connector, entry)),
            }
        }
    }

    /// Returns the entry `output` was last set up by, if one was for it.
    pub(crate) fn followed(&self, output: &Output) -> Option<&OutputEntry> {
        self.followed
            .iter()
            .find(|(followed, _)| followed == output)
            .map(|(_, entry)| entry)
    }

    /// Returns the `vrr` setting `output` follows now.
    pub(crate) fn vrr_of(&self, output: &Output) -> Vrr {
        self.followed(output)
            .map_or_else(Vrr::default, |entry| entry.vrr)
    }

    /// Returns what `output`'s HDR settings ask for: none unless it is to
    /// be in HDR.
    pub(crate) fn hdr_of(&self, output: &Output) -> Option<HdrRequest> {
        self.followed(output).and_then(OutputEntry::hdr_request)
    }

    /// Returns the name of the profile applied, if one is.
    pub(crate) fn profile(&self) -> Option<&str> {
        self.profile.as_deref()
    }

    /// Sets the outputs up as `settings` say, with `backend` doing what
    /// only it can. The profile applied stays while its outputs are all
    /// connected; otherwise the one the connected outputs call for applies
    /// itself, if any does.
    pub(crate) fn configure(
        &mut self,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        self.configure_choosing(settings, backend, false)
    }

    /// [`Self::configure`], with `is_automatic_preferred` making the profile
    /// the connected outputs call for win.
    ///
    /// The profile applied only serves if none does.
    fn configure_choosing(
        &mut self,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
        is_automatic_preferred: bool,
    ) -> OutputChanges {
        let identities = self.connected_identities(settings);
        let connected: Vec<_> = identities.iter().map(OwnedIdentity::as_identity).collect();
        let kept = self
            .profile
            .as_deref()
            .and_then(|name| {
                settings
                    .profiles_here()
                    .find(|profile| profile.name() == name)
            })
            .filter(|profile| profile.fits(&connected));
        let automatic = settings.automatic_profile(&connected);
        let profile = if is_automatic_preferred {
            automatic.or(kept)
        } else {
            kept.or(automatic)
        };
        let is_new = profile.map(OutputProfile::name) != self.profile.as_deref();
        self.arrange(settings, profile, backend, is_new)
    }

    /// Adds `output`, which the backend just found (an output plugged in or
    /// turned on), and turns it on.
    ///
    /// It is on as it was last on, else as the profile applied sets it up,
    /// else to the right of the others.
    ///
    /// The others stay as they are, and no profile is chosen. Only when no
    /// output was on is everything set up as at the start.
    pub(crate) fn connect(
        &mut self,
        output: Output,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        if !self.connected.contains(&output) {
            tracing::info!(output = output.name(), "output connected");
            self.connected.push(output.clone());
        }
        if !self.connected.contains(&self.primary) {
            return self.configure(settings, backend);
        }
        let before = self.primary.name();
        if self.iter().all(|on| *on != output) {
            if self.hidden_by_lid(settings).contains(&output) {
                backend.set_enabled(&output, false);
                self.turned_off_by_lid.push(output);
            } else {
                self.bring_on(&output, settings, backend);
            }
        }
        self.hide_for_lid(settings, backend);
        self.changes_since(&before)
    }

    /// Adds `output`, which the backend just found, without setting
    /// anything up: the layout is held (the session is locked). It stays
    /// off until the outputs are set up again ([`Self::configure`]).
    pub(crate) fn connect_held(&mut self, output: Output, backend: &mut impl OutputControl) {
        tracing::info!(
            output = output.name(),
            "output connected; left off while locked"
        );
        backend.set_enabled(&output, false);
        if !self.connected.contains(&output) {
            self.connected.push(output.clone());
            self.found_while_held.push(output);
        }
    }

    /// Turns on the outputs found while the layout was held, as they were last
    /// on.
    ///
    /// It also turns one on if none is on.
    ///
    /// The layout is no longer held. The others stay where they are, and no
    /// profile is chosen.
    pub(crate) fn set_up_again(
        &mut self,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        let before = self.primary.name();
        let found = std::mem::take(&mut self.found_while_held);
        let had_none = !self.connected.contains(&self.primary);
        for output in found {
            if !self.connected.contains(&output) || self.iter().any(|on| *on == output) {
                continue;
            }
            if self.hidden_by_lid(settings).contains(&output) {
                self.turned_off_by_lid.push(output);
            } else {
                self.bring_on(&output, settings, backend);
            }
        }
        if had_none && !self.others.is_empty() {
            self.primary = self.others.remove(0);
        }
        self.ensure_one_on(settings, backend);
        self.changes_since(&before)
    }

    /// Removes `output`, which the backend lost, without setting the rest
    /// up again: the layout is held (the session is locked). No output
    /// that was off comes on; if the primary output went, the next one on
    /// is primary, and if none is left on, nothing shows until the
    /// outputs are set up again ([`Self::configure`]).
    pub(crate) fn disconnect_held(&mut self, output: &Output) {
        tracing::info!(
            output = output.name(),
            "output disconnected; others left as they are while locked"
        );
        self.connected.retain(|connected| connected != output);
        self.found_while_held.retain(|found| found != output);
        self.turned_off_by_lid.retain(|off| off != output);
        self.followed.retain(|(followed, _)| followed != output);
        self.others.retain(|other| other != output);
        if self.primary == *output && !self.others.is_empty() {
            self.primary = self.others.remove(0);
        }
    }

    /// Removes `output`, which the backend lost (an output unplugged or
    /// turned off).
    ///
    /// The others stay as they are: the profile is not applied again, no
    /// mode changes and no output that was off comes on. If the primary
    /// output went, the next one on is primary. Only when none is left on
    /// does one that was off come on, as it was last on. While no output is
    /// connected the layout stays as it was, showing nothing, so windows
    /// keep their places until one comes.
    pub(crate) fn disconnect(
        &mut self,
        output: &Output,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        tracing::info!(output = output.name(), "output disconnected");
        self.connected.retain(|connected| connected != output);
        self.turned_off_by_lid.retain(|off| off != output);
        self.followed.retain(|(followed, _)| followed != output);
        if self.connected.is_empty() {
            tracing::warn!("no output is connected; nothing shows until one is");
            self.others.clear();
            return OutputChanges::default();
        }
        let before = self.primary.name();
        self.others.retain(|other| other != output);
        if self.primary == *output {
            if self.others.is_empty() {
                tracing::warn!("no output is left on; one is turned on");
                self.primary = output.clone();
                self.ensure_one_on(settings, backend);
                return self.changes_since(&before);
            }
            self.primary = self.others.remove(0);
        }
        let primary = self.primary.name();
        OutputChanges {
            applied_profile: None,
            primary: (primary != before).then_some(primary),
        }
    }

    /// Sets the outputs up exactly as `settings` say, no profile applying:
    /// as a program configuring outputs asked.
    pub(crate) fn arrange_exactly(
        &mut self,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        self.arrange(settings, None, backend, false)
    }

    /// Applies the profile called `name`.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person: there is no such profile, it is for other
    /// computers, or an output it lists is not connected.
    pub(crate) fn apply_profile(
        &mut self,
        name: &str,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> Result<OutputChanges, String> {
        let profile = settings
            .profile(name)
            .ok_or_else(|| format!("outputs.toml has no profile called {name}"))?;
        if let Some(computers) = profile.computers()
            && !settings.computer().is_among(computers)
        {
            let this = settings
                .computer()
                .name()
                .map_or_else(|| "has no name".to_owned(), |own| format!("is {own}"));
            return Err(format!(
                "the profile {name} is for {computers}, and this computer {this}"
            ));
        }
        let identities = self.connected_identities(settings);
        let connected: Vec<_> = identities.iter().map(OwnedIdentity::as_identity).collect();
        if !profile.fits(&connected) {
            return Err(format!(
                "the profile {name} lists an output that is not connected"
            ));
        }
        Ok(self.arrange(settings, Some(profile), backend, true))
    }

    /// Applies the next profile after the one applied whose outputs are
    /// all connected, if there is one.
    pub(crate) fn cycle_profile(
        &mut self,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> Option<OutputChanges> {
        let identities = self.connected_identities(settings);
        let connected: Vec<_> = identities.iter().map(OwnedIdentity::as_identity).collect();
        let next = settings.profile_after(self.profile.as_deref(), &connected)?;
        Some(self.arrange(settings, Some(next), backend, true))
    }

    /// Makes the next output primary.
    ///
    /// It goes among the applied profile's primary candidates if it names any,
    /// else among the outputs on, left to right. None if no other output can
    /// be.
    pub(crate) fn cycle_primary(&mut self, settings: &OutputSettings) -> Option<OutputChanges> {
        let mut on: Vec<&Output> = self.iter().collect();
        on.sort_by_key(|output| Self::head_order(output));
        let identities: Vec<_> = on.iter().map(|output| Self::identity(output)).collect();
        let borrowed: Vec<_> = identities.iter().map(OwnedIdentity::as_identity).collect();
        let named: Vec<String> = self
            .profile
            .as_deref()
            .and_then(|name| settings.profile(name))
            .map(|profile| {
                profile
                    .primary_candidates(&borrowed)
                    .iter()
                    .map(|identity| identity.connector.to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let candidates = if named.is_empty() {
            on.iter().map(|output| output.name()).collect()
        } else {
            named
        };
        let current = self.primary.name();
        let next = candidates
            .iter()
            .position(|name| *name == current)
            .map_or(0, |index| index + 1);
        let chosen = candidates.get(next % candidates.len().max(1))?.clone();
        self.choose_primary(&chosen)
    }

    /// Makes the output on `connector` primary, if it is on and is not
    /// already.
    ///
    /// It stays so while it is on.
    pub(crate) fn choose_primary(&mut self, connector: &str) -> Option<OutputChanges> {
        if self.primary.name() == connector {
            return None;
        }
        let mut on: Vec<Output> = self.iter().cloned().collect();
        on.sort_by_key(|output| self.found_index(output));
        let index = on.iter().position(|output| output.name() == connector)?;
        self.primary = on.remove(index);
        self.others = on;
        self.chosen_primary = Some(connector.to_owned());
        tracing::info!(output = connector, "primary output chosen");
        Some(OutputChanges {
            applied_profile: None,
            primary: Some(connector.to_owned()),
        })
    }

    /// Sets the outputs up as `settings` say with `profile` applied, or
    /// none; `is_announced` says the profile counts as just applied.
    fn arrange(
        &mut self,
        settings: &OutputSettings,
        profile: Option<&OutputProfile>,
        backend: &mut impl OutputControl,
        is_announced: bool,
    ) -> OutputChanges {
        let before = self.primary.name();
        let hidden = self.hidden_by_lid(settings);
        let arrangement = Arrangement::plan(&self.connected, settings, profile, &hidden);
        arrangement.apply(backend);
        self.followed = arrangement.followed();
        let (primary, others) = arrangement.into_layout(self.chosen_primary.as_deref(), profile);
        self.primary = primary;
        self.others = others;
        self.profile = profile.map(|profile| profile.name().to_owned());
        self.is_rearranged = false;
        self.turned_off_by_lid = hidden;
        self.remember(settings);
        for output in self.iter() {
            tracing::info!(
                output = output.name(),
                area = ?Self::geometry(output),
                is_primary = (*output == self.primary),
                profile = self.profile.as_deref(),
                "output arranged"
            );
        }
        let primary = self.primary.name();
        OutputChanges {
            applied_profile: self.profile.clone().filter(|_| is_announced),
            primary: (primary != before).then_some(primary),
        }
    }

    /// Returns what identifies each connected output that counts as
    /// connected: those a closed lid hides do not.
    pub(crate) fn connected_identities(&self, settings: &OutputSettings) -> Vec<OwnedIdentity> {
        let hidden = self.hidden_by_lid(settings);
        self.connected
            .iter()
            .filter(|output| !hidden.contains(output))
            .map(Self::identity)
            .collect()
    }

    /// Returns where `output` is in the order the backend found them.
    fn found_index(&self, output: &Output) -> usize {
        self.connected
            .iter()
            .position(|found| found == output)
            .unwrap_or(usize::MAX)
    }

    /// Returns what orders `output` among Fluxbox's heads: left to right,
    /// then top to bottom, then by connector.
    fn head_order(output: &Output) -> (i32, i32, String) {
        let corner = output.current_location();
        (corner.x, corner.y, output.name())
    }

    /// Lays `outputs` out side by side from `left`, their tops at 0.
    fn lay_out_in_a_row<'output>(left: i32, outputs: impl Iterator<Item = &'output Output>) {
        let mut left = left;
        for output in outputs {
            output.change_current_state(None, None, None, Some((left, 0).into()));
            left += Self::geometry(output).size.w;
        }
    }

    /// Returns what identifies `output`, owned.
    pub(crate) fn identity(output: &Output) -> OwnedIdentity {
        let properties = output.physical_properties();
        OwnedIdentity {
            connector: output.name(),
            make: properties.make,
            model: properties.model,
            serial: properties.serial_number,
        }
    }

    /// Returns the mode `settings` ask each of `identities` to be in, for
    /// those that have one.
    ///
    /// `identities` are the outputs a backend found, and [`Self::configure`]
    /// asks the same once they are connected. A backend that knows it when it
    /// sets an output up puts it in that mode at once, and not in its
    /// preferred one first. It is a hint: the outputs are arranged as usual
    /// afterwards, which corrects anything it got wrong (a closed lid, say).
    pub(crate) fn planned_modes(
        settings: &OutputSettings,
        identities: &[OwnedIdentity],
    ) -> Vec<(String, WantedMode)> {
        let connected: Vec<OutputIdentity<'_>> =
            identities.iter().map(OwnedIdentity::as_identity).collect();
        let profile = settings.automatic_profile(&connected);
        identities
            .iter()
            .filter_map(|identity| {
                match settings.plan(profile, identity.as_identity(), &connected) {
                    OutputPlan::Follows(entry) if entry.enabled => entry.mode,
                    OutputPlan::Follows(_) | OutputPlan::Unlisted | OutputPlan::Off => None,
                }
                .map(|mode| (identity.connector.clone(), mode))
            })
            .collect()
    }

    /// Returns the names of the profiles of `settings` that can be applied
    /// with the outputs connected now.
    ///
    /// It also returns those that cannot.
    ///
    /// A profile cannot when an output it sets up is not connected. Each list
    /// is in the order written. One for other computers is in neither.
    pub(crate) fn profile_availability(
        &self,
        settings: &OutputSettings,
    ) -> (Vec<String>, Vec<String>) {
        let owned = self.connected_identities(settings);
        let connected: Vec<OutputIdentity<'_>> =
            owned.iter().map(OwnedIdentity::as_identity).collect();
        let (mut available, mut unavailable) = (Vec::new(), Vec::new());
        for profile in settings.profiles_here() {
            if profile.fits(&connected) {
                &mut available
            } else {
                &mut unavailable
            }
            .push(profile.name().to_owned());
        }
        (available, unavailable)
    }

    /// Returns every connected output as it is now, for `settings` to say
    /// which entry each follows.
    ///
    /// It is what a saved profile is made of.
    pub(crate) fn live(&self, settings: &OutputSettings) -> Vec<LiveOutput> {
        self.connected()
            .map(|output| {
                let identity = Self::identity(output);
                let is_enabled = self.iter().any(|on| on == output);
                let mode = output
                    .current_mode()
                    .filter(|_| is_enabled)
                    .map(|mode| WantedMode {
                        width: mode.size.w,
                        height: mode.size.h,
                        refresh_millihertz: Some(mode.refresh),
                    });
                let location = output.current_location();
                LiveOutput {
                    entry: self
                        .followed(output)
                        .or_else(|| settings.entry_for(identity.as_identity()))
                        .cloned(),
                    connector: identity.connector,
                    is_enabled,
                    is_primary: output == self.primary(),
                    mode,
                    position: [location.x, location.y],
                    scale: output.current_scale().fractional_scale(),
                    transform: OutputTransform::from_smithay(output.current_transform()),
                }
            })
            .collect()
    }

    /// Returns what the displays connected are called.
    pub(crate) fn display_names(&self) -> DisplayNames {
        let mut names = DisplayNames::default();
        for output in self.connected() {
            let OwnedIdentity {
                connector,
                make,
                model,
                ..
            } = Self::identity(output);
            if let Some(display) = DisplayNames::name_of(&make, &model) {
                names.insert(&connector, display);
            }
        }
        names
    }

    /// Returns every output the backend has, on or off.
    pub(crate) fn connected(&self) -> impl Iterator<Item = &Output> {
        self.connected.iter()
    }

    /// Returns the primary output.
    pub(crate) const fn primary(&self) -> &Output {
        &self.primary
    }

    /// Returns the primary output's area in global coordinates.
    pub(crate) fn primary_geometry(&self) -> Rectangle<i32, Logical> {
        Self::geometry(&self.primary)
    }

    /// Returns the area, in global coordinates, of the output at `point`, or
    /// the primary output's if none is.
    pub(crate) fn geometry_at(&self, point: Point<f64, Logical>) -> Rectangle<i32, Logical> {
        self.at(point)
            .map_or_else(|| self.primary_geometry(), Self::geometry)
    }

    /// Returns the area, in global coordinates, of the output named `name`,
    /// or the primary output's if there is none.
    pub(crate) fn geometry_named(&self, name: &str) -> Rectangle<i32, Logical> {
        self.named(name)
            .map_or_else(|| self.primary_geometry(), Self::geometry)
    }

    /// Returns the output named `name`, such as `HDMI-A-1`, if there is
    /// one.
    pub(crate) fn named(&self, name: &str) -> Option<&Output> {
        self.iter().find(|output| output.name() == name)
    }

    /// Returns every output but the primary one.
    pub(crate) fn others(&self) -> impl Iterator<Item = &Output> {
        self.others.iter()
    }

    /// Returns every output, the primary one first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Output> {
        std::iter::once(&self.primary).chain(&self.others)
    }

    /// Returns the smallest area holding every output.
    pub(crate) fn bounds(&self) -> Rectangle<i32, Logical> {
        self.iter()
            .map(Self::geometry)
            .fold(self.primary_geometry(), Rectangle::merge)
    }

    /// Returns the scale of the output most of `area` is on.
    ///
    /// It is the one at its top left corner, or the primary one's, if none is.
    ///
    /// What vaht paints a panel shown at `area` at, so it is sharp there and
    /// costs no more.
    pub(crate) fn scale_over(&self, area: Rectangle<i32, Logical>) -> f64 {
        let covered = |output: &&Output| {
            Self::geometry(output)
                .intersection(area)
                .map_or(0, |shared| {
                    i64::from(shared.size.w) * i64::from(shared.size.h)
                })
        };
        self.iter()
            .filter(|output| covered(output) > 0)
            .max_by_key(covered)
            .or_else(|| self.at(area.loc.to_f64()))
            .unwrap_or_else(|| self.primary())
            .current_scale()
            .fractional_scale()
    }

    /// Returns `output`'s area in global coordinates.
    ///
    /// That is its position, and its mode's size as its transform turns it and
    /// its scale shrinks it.
    pub(crate) fn geometry(output: &Output) -> Rectangle<i32, Logical> {
        let size = output.current_mode().map_or_else(Default::default, |mode| {
            output
                .current_transform()
                .transform_size(mode.size)
                .to_f64()
                .to_logical(output.current_scale().fractional_scale())
                .to_i32_round()
        });
        Rectangle::new(output.current_location(), size)
    }

    /// Returns the output that shows the most of `area`, if any shows it.
    pub(crate) fn most_overlapping(&self, area: Rectangle<i32, Logical>) -> Option<&Output> {
        self.iter()
            .filter_map(|output| {
                let overlap = Self::geometry(output).intersection(area)?;
                Some((output, overlap.size.w * overlap.size.h))
            })
            .max_by_key(|(_, shown)| *shown)
            .map(|(output, _)| output)
    }

    /// Returns the output that tells what covers `area` when to draw.
    ///
    /// It is the one showing the most of it; the primary one if none does.
    pub(crate) fn pacing(&self, area: Rectangle<i32, Logical>) -> &Output {
        self.most_overlapping(area).unwrap_or(&self.primary)
    }

    /// Returns the output `point` is on, if it is on one.
    pub(crate) fn at(&self, point: Point<f64, Logical>) -> Option<&Output> {
        self.iter()
            .find(|output| Self::geometry(output).to_f64().contains(point))
    }

    /// Returns where the pointer goes when moved from `from` toward `to`.
    ///
    /// It is `to` itself on an output, else the nearest point of the output it
    /// leaves (or the primary one), so it stops at an edge with nothing past
    /// it.
    pub(crate) fn clamp(
        &self,
        from: Point<f64, Logical>,
        to: Point<f64, Logical>,
    ) -> Point<f64, Logical> {
        if self.at(to).is_some() {
            return to;
        }
        Self::nearest_on(self.at(from).unwrap_or(&self.primary), to)
    }

    /// Returns `point` itself on an output, else the nearest point to it that
    /// is on one.
    pub(crate) fn nearest_point(&self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        if self.at(point).is_some() {
            return point;
        }
        let distance_to = |place: &Point<f64, Logical>| {
            let way = *place - point;
            way.x.hypot(way.y)
        };
        self.iter()
            .map(|output| Self::nearest_on(output, point))
            .min_by(|one, other| distance_to(one).total_cmp(&distance_to(other)))
            .unwrap_or(point)
    }

    /// Returns the point of `output` nearest to `to`.
    fn nearest_on(output: &Output, to: Point<f64, Logical>) -> Point<f64, Logical> {
        let area = Self::geometry(output).to_f64();
        // The far edges are outside the output, so stop just short.
        let right = (area.loc.x + area.size.w - 1.0).max(area.loc.x);
        let bottom = (area.loc.y + area.size.h - 1.0).max(area.loc.y);
        Point::from((
            to.x.clamp(area.loc.x, right),
            to.y.clamp(area.loc.y, bottom),
        ))
    }
}

/// What identifies an output, owned: see [`OutputIdentity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedIdentity {
    /// The connector's name.
    pub(crate) connector: String,
    /// The display's manufacturer.
    pub(crate) make: String,
    /// The display's model.
    pub(crate) model: String,
    /// The display's serial number.
    pub(crate) serial: String,
}

impl OwnedIdentity {
    /// Returns it borrowed, as a matcher takes it.
    pub(crate) fn as_identity(&self) -> OutputIdentity<'_> {
        OutputIdentity {
            connector: &self.connector,
            make: &self.make,
            model: &self.model,
            serial: &self.serial,
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::output::{Mode, PhysicalProperties, Subpixel};

    use super::*;

    /// An output of `width` by `height` pixels named `name`.
    fn output(name: &str, width: i32, height: i32) -> Output {
        let output = Output::new(
            name.to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "test".to_owned(),
                model: "test".to_owned(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (width, height).into(),
                refresh: 60_000,
            }),
            None,
            None,
            None,
        );
        output
    }

    /// Records what [`Outputs::configure`] asks of the backend, and sets
    /// modes as asked.
    #[derive(Default)]
    struct FakeBackend {
        /// Each output turned off, by name.
        off: Vec<String>,
    }

    impl OutputControl for FakeBackend {
        fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
            self.off.retain(|name| *name != output.name());
            if !is_enabled {
                self.off.push(output.name());
            }
        }

        fn set_transform(&mut self, output: &Output, transform: Transform) {
            output.change_current_state(None, Some(transform), None, None);
        }

        fn set_mode(&mut self, output: &Output, mode: Option<WantedMode>) {
            if let Some(mode) = mode {
                output.change_current_state(
                    Some(Mode {
                        size: (mode.width, mode.height).into(),
                        refresh: 60_000,
                    }),
                    None,
                    None,
                    None,
                );
            }
        }
    }

    /// Three outputs, set up by `settings`; what the backend was asked.
    fn configured(settings: &str) -> (Outputs, FakeBackend) {
        let mut outputs = Outputs::in_a_row(
            output("ONE", 1920, 1080),
            vec![output("TWO", 1280, 720), output("THREE", 800, 600)],
        );
        let mut backend = FakeBackend::default();
        let settings: OutputSettings =
            toml::from_str(settings).expect("the test's TOML is well-formed");
        outputs.configure(&settings, &mut backend);
        (outputs, backend)
    }

    /// A laptop's screen and a television, set up by `settings`.
    fn laptop_with_television(settings: &str) -> (Outputs, OutputSettings, FakeBackend) {
        let mut outputs = Outputs::in_a_row(
            output("eDP-1", 1920, 1080),
            vec![output("HDMI-A-1", 1920, 1080)],
        );
        let settings: OutputSettings =
            toml::from_str(settings).expect("the test's TOML is well-formed");
        let mut backend = FakeBackend::default();
        outputs.configure(&settings, &mut backend);
        (outputs, settings, backend)
    }

    #[test]
    fn a_closed_lid_turns_the_laptops_screen_off_and_opening_it_turns_it_on() {
        let (mut outputs, settings, mut backend) = laptop_with_television("");
        outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(backend.off, ["eDP-1"]);
        assert_eq!(outputs.primary().name(), "HDMI-A-1");
        outputs.set_lid_closed(false, &settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new());
    }

    #[test]
    fn a_closed_lid_leaves_the_only_screen_on() {
        let mut outputs = Outputs::in_a_row(output("eDP-1", 1920, 1080), Vec::new());
        let settings = OutputSettings::default();
        let mut backend = FakeBackend::default();
        outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new());
        assert_eq!(outputs.primary().name(), "eDP-1");
    }

    #[test]
    fn a_closed_lid_changes_nothing_when_settings_ignore_it() {
        let (mut outputs, settings, mut backend) =
            laptop_with_television("lid_closed = \"ignore\"");
        outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new());
    }

    #[test]
    fn a_closed_lid_applies_no_profile_and_opening_it_brings_the_screen_back_as_it_was() {
        let (mut outputs, settings, mut backend) = laptop_with_television(
            r#"
[[profile]]
name = "both"
when_connected = [{ connector = "eDP-1" }, { connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "eDP-1" } }, { match = { connector = "HDMI-A-1" } }]
[[profile]]
name = "television"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" } }]
"#,
        );
        assert_eq!(outputs.profile(), Some("both"));
        let panel = outputs
            .named("eDP-1")
            .map(Outputs::geometry)
            .expect("the test's outputs include it");
        let changes = outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(outputs.profile(), Some("both"), "no profile is chosen");
        assert_eq!(changes.applied_profile, None);
        assert_eq!(backend.off, ["eDP-1"]);
        outputs.set_lid_closed(false, &settings, &mut backend);
        assert_eq!(outputs.profile(), Some("both"));
        assert_eq!(backend.off, Vec::<String>::new());
        let back = outputs
            .named("eDP-1")
            .map(Outputs::geometry)
            .expect("the test's outputs include it");
        assert_eq!(back, panel, "where it was");
    }

    #[test]
    fn opening_the_lid_leaves_off_a_screen_a_profile_had_turned_off() {
        let (mut outputs, settings, mut backend) = laptop_with_television(
            r#"
[[profile]]
name = "television"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" } }]
"#,
        );
        assert_eq!(backend.off, ["eDP-1"]);
        outputs.set_lid_closed(true, &settings, &mut backend);
        outputs.set_lid_closed(false, &settings, &mut backend);
        assert_eq!(backend.off, ["eDP-1"], "the lid did not turn it off");
    }

    #[test]
    fn a_profile_listing_the_laptops_screen_cannot_be_applied_while_the_lid_is_closed() {
        let (mut outputs, settings, mut backend) = laptop_with_television(
            r#"
[[profile]]
name = "both"
outputs = [{ match = { connector = "eDP-1" } }, { match = { connector = "HDMI-A-1" } }]
"#,
        );
        outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(
            outputs.profile_availability(&settings),
            (Vec::new(), vec!["both".to_owned()])
        );
        assert!(
            outputs
                .apply_profile("both", &settings, &mut backend)
                .is_err()
        );
    }

    #[test]
    fn while_held_a_gone_output_lights_no_other_until_the_outputs_are_set_up_again() {
        // The laptop's screen is off: the profile has the television alone.
        let (mut outputs, settings, mut backend) = laptop_with_television(
            r#"
[[profile]]
name = "television"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" } }]
"#,
        );
        assert_eq!(backend.off, ["eDP-1"]);
        let television = outputs.primary().clone();
        outputs.disconnect_held(&television);
        assert_eq!(backend.off, ["eDP-1"], "the laptop's screen stays off");
        assert_eq!(outputs.iter().count(), 1, "nothing else is on");
        // Set up again (the first input, or the unlock), one comes on.
        outputs.set_up_again(&settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new());
        assert_eq!(outputs.primary().name(), "eDP-1");
    }

    #[test]
    fn while_held_an_output_connected_stays_off_until_the_outputs_are_set_up_again() {
        let mut outputs = Outputs::in_a_row(output("eDP-1", 1920, 1080), Vec::new());
        let settings = OutputSettings::default();
        let mut backend = FakeBackend::default();
        outputs.connect_held(output("HDMI-A-1", 1920, 1080), &mut backend);
        assert_eq!(backend.off, ["HDMI-A-1"]);
        assert_eq!(outputs.iter().count(), 1);
        outputs.set_up_again(&settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new(), "on once set up again");
        assert_eq!(outputs.iter().count(), 2);
    }

    #[test]
    fn an_output_gone_while_held_no_longer_follows_its_entry() {
        let (mut outputs, _, _) = laptop_with_television(
            r#"
[[profile]]
name = "television"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" }, vrr = "on" }]
"#,
        );
        let television = outputs.primary().clone();
        assert_eq!(outputs.vrr_of(&television), Vrr::On);
        outputs.disconnect_held(&television);
        assert!(outputs.followed(&television).is_none());
    }

    #[test]
    fn while_held_the_primary_output_going_makes_the_next_one_on_primary() {
        let (mut outputs, _, _) = laptop_with_television("");
        let primary = outputs.primary().clone();
        outputs.disconnect_held(&primary);
        assert_ne!(*outputs.primary(), primary);
        assert_eq!(outputs.iter().count(), 1);
    }

    #[test]
    fn the_modes_a_profile_wants_are_known_before_the_outputs_are_arranged() {
        let settings: OutputSettings = toml::from_str(
            r#"
[[profile]]
name = "office"
when_connected = [{ connector = "HDMI-A-1" }, { connector = "DP-2" }]
outputs = [
    { match = { connector = "HDMI-A-1" }, mode = "1920x1080@60" },
    { match = { connector = "DP-2" } },
]
[[profile]]
name = "tv alone"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" }, mode = "1280x720" }]
"#,
        )
        .expect("the test's TOML is well-formed");
        let identity = |connector: &str| OwnedIdentity {
            connector: connector.to_owned(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
        };
        let mode = |width, height, refresh_millihertz| WantedMode {
            width,
            height,
            refresh_millihertz,
        };
        assert_eq!(
            Outputs::planned_modes(&settings, &[identity("HDMI-A-1"), identity("DP-2")]),
            [("HDMI-A-1".to_owned(), mode(1920, 1080, Some(60_000)))],
            "the profile for both says one mode; DP-2 has none, so its preferred"
        );
        assert_eq!(
            Outputs::planned_modes(&settings, &[identity("HDMI-A-1")]),
            [("HDMI-A-1".to_owned(), mode(1280, 720, None))],
            "the profile for the television alone applies without the other"
        );
        assert_eq!(
            Outputs::planned_modes(&settings, &[identity("DP-2")]),
            [],
            "no profile fits, and nothing is listed"
        );
    }

    #[test]
    fn profiles_whose_outputs_are_all_connected_can_be_applied_and_the_rest_cannot() {
        let (outputs, _) = configured("");
        let settings: OutputSettings = toml::from_str(
            r#"
[[profile]]
name = "all"
outputs = [{ match = { connector = "ONE" } }, { match = { connector = "THREE" } }]
[[profile]]
name = "gone"
outputs = [{ match = { connector = "ONE" } }, { match = { connector = "FOUR" } }]
[[profile]]
name = "one"
outputs = [{ match = { connector = "ONE" } }]
"#,
        )
        .expect("the test's TOML is well-formed");
        assert_eq!(
            outputs.profile_availability(&settings),
            (
                vec!["all".to_owned(), "one".to_owned()],
                vec!["gone".to_owned()]
            )
        );
    }

    #[test]
    fn outputs_go_where_placed_and_the_rest_to_their_right() {
        let (outputs, backend) = configured(
            r#"
[[output]]
match = { connector = "TWO" }
position = [0, 0]
primary = true

[[output]]
match = { connector = "THREE" }
enabled = false
"#,
        );
        assert_eq!(backend.off, ["THREE"]);
        assert_eq!(outputs.primary().name(), "TWO");
        let areas: Vec<_> = outputs
            .iter()
            .map(|output| (output.name(), Outputs::geometry(output)))
            .collect();
        assert_eq!(
            areas,
            [
                (
                    "TWO".to_owned(),
                    Rectangle::new((0, 0).into(), (1280, 720).into())
                ),
                (
                    "ONE".to_owned(),
                    Rectangle::new((1280, 0).into(), (1920, 1080).into())
                ),
            ]
        );
    }

    #[test]
    fn modes_and_scales_change_the_layout() {
        let (outputs, _) = configured(
            r#"
[[output]]
match = { connector = "ONE" }
mode = "2560x1440"
scale = 2.0
"#,
        );
        let areas: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        assert_eq!(areas[0], Rectangle::new((0, 0).into(), (1280, 720).into()));
        assert_eq!(areas[1].loc, Point::from((1280, 0)));
    }

    #[test]
    fn a_turned_output_is_as_tall_as_it_was_wide() {
        let (outputs, _) = configured(
            r#"
[[output]]
match = { connector = "TWO" }
transform = "90"
"#,
        );
        let areas: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        assert_eq!(
            areas[1],
            Rectangle::new((1920, 0).into(), (720, 1280).into())
        );
    }

    #[test]
    fn the_leftmost_output_is_primary_unless_one_is_named() {
        let (outputs, _) = configured(
            r#"
[[output]]
match = { connector = "THREE" }
position = [0, 0]
"#,
        );
        assert_eq!(outputs.primary().name(), "THREE");
    }

    #[test]
    fn an_output_plugged_in_goes_to_the_right() {
        let (mut outputs, mut backend) = configured("");
        let changes = outputs.connect(
            output("FOUR", 640, 480),
            &OutputSettings::default(),
            &mut backend,
        );
        assert_eq!(changes, OutputChanges::default());
        let fourth = outputs.named("FOUR").expect("connected and on");
        assert_eq!(
            Outputs::geometry(fourth),
            Rectangle::new((4000, 0).into(), (640, 480).into())
        );
    }

    #[test]
    fn unplugging_the_primary_output_makes_the_next_primary() {
        let (mut outputs, mut backend) = configured("");
        let one = outputs
            .named("ONE")
            .cloned()
            .expect("the test's outputs include it");
        let changes = outputs.disconnect(&one, &OutputSettings::default(), &mut backend);
        assert_eq!(changes.primary.as_deref(), Some("TWO"));
        assert!(outputs.connected().all(|connected| *connected != one));
        let areas: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        assert_eq!(
            areas,
            [
                Rectangle::new((1920, 0).into(), (1280, 720).into()),
                Rectangle::new((3200, 0).into(), (800, 600).into()),
            ],
            "the rest stay where they were"
        );
    }

    #[test]
    fn turning_off_an_output_applies_no_profile_and_lights_no_other() {
        let mut outputs = Outputs::in_a_row(
            output("eDP-1", 1920, 1080),
            vec![output("HDMI-A-1", 1920, 1080), output("DP-2", 1920, 1080)],
        );
        let settings: OutputSettings = toml::from_str(
            r#"
[[profile]]
name = "both"
when_connected = [{ connector = "HDMI-A-1" }, { connector = "DP-2" }]
outputs = [{ match = { connector = "HDMI-A-1" } }, { match = { connector = "DP-2" } }]
"#,
        )
        .expect("the test's TOML is well-formed");
        let mut backend = FakeBackend::default();
        outputs.configure(&settings, &mut backend);
        assert_eq!(backend.off, ["eDP-1"]);
        assert_eq!(outputs.profile(), Some("both"));
        let gone = outputs
            .named("DP-2")
            .cloned()
            .expect("the test's outputs include it");
        let changes = outputs.disconnect(&gone, &settings, &mut backend);
        assert_eq!(changes.applied_profile, None);
        assert_eq!(backend.off, ["eDP-1"], "the laptop's screen stays off");
        assert_eq!(outputs.profile(), Some("both"), "the profile is kept");
        assert_eq!(outputs.primary().name(), "HDMI-A-1");
    }

    #[test]
    fn when_the_last_output_on_goes_one_that_was_off_is_turned_on() {
        let (mut outputs, settings, mut backend) = laptop_with_television(
            r#"
[[profile]]
name = "television"
when_connected = [{ connector = "HDMI-A-1" }]
outputs = [{ match = { connector = "HDMI-A-1" } }]
"#,
        );
        assert_eq!(backend.off, ["eDP-1"]);
        let television = outputs.primary().clone();
        let _ = outputs.disconnect(&television, &settings, &mut backend);
        assert_eq!(
            backend.off,
            Vec::<String>::new(),
            "the laptop's screen is on"
        );
        assert_eq!(outputs.primary().name(), "eDP-1");
    }

    #[test]
    fn with_every_output_unplugged_the_layout_waits() {
        let (mut outputs, mut backend) = configured("");
        let settings = OutputSettings::default();
        for name in ["TWO", "THREE", "ONE"] {
            let output = outputs
                .connected()
                .find(|output| output.name() == name)
                .cloned()
                .expect("the test's outputs include it");
            let _ = outputs.disconnect(&output, &settings, &mut backend);
        }
        assert_eq!(outputs.primary().name(), "ONE", "kept until another comes");
        assert_eq!(outputs.others().count(), 0);
        let changes = outputs.connect(output("NEW", 1024, 768), &settings, &mut backend);
        assert_eq!(changes.primary.as_deref(), Some("NEW"));
    }

    #[test]
    fn starting_without_an_output_waits_for_one() {
        let mut outputs = Outputs::waiting();
        assert_eq!(outputs.connected().count(), 0);
        let mut backend = FakeBackend::default();
        let changes = outputs.connect(
            output("FIRST", 1280, 720),
            &OutputSettings::default(),
            &mut backend,
        );
        assert_eq!(changes.primary.as_deref(), Some("FIRST"));
        assert_eq!(outputs.iter().count(), 1, "the placeholder is gone");
    }

    #[test]
    fn an_output_plugged_in_moves_none_of_the_others() {
        let (mut outputs, mut backend) = configured(
            r#"
[[output]]
match = { connector = "ONE" }
position = [500, 0]
[[output]]
match = { connector = "TWO" }
position = [0, 2000]
[[output]]
match = { connector = "THREE" }
position = [5000, 0]
"#,
        );
        let before: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        let _ = outputs.connect(
            output("FOUR", 640, 480),
            &OutputSettings::default(),
            &mut backend,
        );
        let after: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        assert_eq!(after[..3], before[..], "the others are where they were");
        assert_eq!(after[3].loc, Point::from((5800, 0)), "right of them all");
    }

    #[test]
    fn an_output_plugged_in_again_is_as_it_was_last_set_up() {
        let (mut outputs, mut backend) = configured("");
        let settings = OutputSettings::default();
        let two = outputs
            .named("TWO")
            .cloned()
            .expect("the test's outputs include it");
        let before = Outputs::geometry(&two);
        let _ = outputs.disconnect(&two, &settings, &mut backend);
        let _ = outputs.connect(two.clone(), &settings, &mut backend);
        assert_eq!(Outputs::geometry(&two), before, "the same place");
        assert_eq!(outputs.iter().count(), 3);
    }

    #[test]
    fn a_returning_output_goes_right_of_the_others_if_its_place_is_taken() {
        let (mut outputs, mut backend) = configured("");
        let settings = OutputSettings::default();
        let two = outputs
            .named("TWO")
            .cloned()
            .expect("the test's outputs include it");
        let _ = outputs.disconnect(&two, &settings, &mut backend);
        let one = outputs
            .named("ONE")
            .cloned()
            .expect("the test's outputs include it");
        // Another output is now where TWO was.
        let three = outputs
            .named("THREE")
            .cloned()
            .expect("the test's outputs include it");
        three.change_current_state(None, None, None, Some((1920, 0).into()));
        let _ = outputs.connect(two.clone(), &settings, &mut backend);
        assert_eq!(Outputs::geometry(&one).loc, Point::from((0, 0)));
        assert_eq!(Outputs::geometry(&two).loc, Point::from((2720, 0)));
    }

    #[test]
    fn a_profile_applies_at_the_start_and_by_command_but_not_when_an_output_is_plugged_in() {
        let mut outputs = Outputs::in_a_row(output("ONE", 1920, 1080), Vec::new());
        let settings: OutputSettings = toml::from_str(
            r#"
[[profile]]
name = "pair"
when_connected = [{ connector = "ONE" }, { connector = "TWO" }]
outputs = [
    { match = { connector = "ONE" }, position = [0, 0] },
    { match = { connector = "TWO" }, position = [0, 1080] },
]
"#,
        )
        .expect("the test's TOML is well-formed");
        let mut backend = FakeBackend::default();
        outputs.configure(&settings, &mut backend);
        assert_eq!(outputs.profile(), None, "it needs TWO");
        let two = output("TWO", 1280, 720);
        let changes = outputs.connect(two.clone(), &settings, &mut backend);
        assert_eq!(outputs.profile(), None, "not on plugging in");
        assert_eq!(changes.applied_profile, None);
        assert_eq!(Outputs::geometry(&two).loc, Point::from((1920, 0)));
        outputs
            .apply_profile("pair", &settings, &mut backend)
            .expect("both are connected");
        assert_eq!(Outputs::geometry(&two).loc, Point::from((0, 1080)));
        let mut again = Outputs::in_a_row(output("ONE", 1920, 1080), vec![output("TWO", 1, 1)]);
        again.configure(&settings, &mut backend);
        assert_eq!(again.profile(), Some("pair"), "at the start");
    }

    #[test]
    fn an_output_plugged_in_follows_the_profile_applied_if_it_lists_it() {
        let mut outputs = Outputs::in_a_row(output("ONE", 1920, 1080), Vec::new());
        let settings: OutputSettings = toml::from_str(
            r#"
[[profile]]
name = "wide"
outputs = [
    { match = { connector = "ONE" }, position = [0, 0] },
    { match = { connector = "TWO" }, position = [0, 1080], scale = 2.0 },
]
"#,
        )
        .expect("the test's TOML is well-formed");
        let mut backend = FakeBackend::default();
        outputs.name_profile("wide");
        let two = output("TWO", 1280, 720);
        let _ = outputs.connect(two.clone(), &settings, &mut backend);
        assert_eq!(
            Outputs::geometry(&two),
            Rectangle::new((0, 1080).into(), (640, 360).into())
        );
    }

    #[test]
    fn an_output_off_by_its_entry_stays_off_when_plugged_in_again() {
        let mut outputs = Outputs::in_a_row(
            output("ONE", 1920, 1080),
            vec![output("TWO", 1280, 720), output("THREE", 800, 600)],
        );
        let settings: OutputSettings = toml::from_str(
            r#"
[[output]]
match = { connector = "TWO" }
enabled = false
"#,
        )
        .expect("the test's TOML is well-formed");
        let mut backend = FakeBackend::default();
        outputs.configure(&settings, &mut backend);
        assert_eq!(backend.off, ["TWO"]);
        let two = outputs
            .connected()
            .nth(1)
            .cloned()
            .expect("the test's outputs include it");
        let _ = outputs.disconnect(&two, &settings, &mut backend);
        let _ = outputs.connect(two, &settings, &mut backend);
        assert_eq!(backend.off, ["TWO"]);
        assert_eq!(outputs.iter().count(), 2, "ONE and THREE");
    }

    #[test]
    fn turning_every_output_off_keeps_the_first() {
        let (outputs, backend) = configured(
            r#"
[[output]]
match = { make = "test" }
enabled = false
"#,
        );
        assert_eq!(outputs.primary().name(), "ONE");
        assert_eq!(outputs.others().count(), 0);
        assert_eq!(backend.off, ["TWO", "THREE"]);
    }

    /// Two outputs side by side, the second shorter.
    fn two() -> Outputs {
        Outputs::in_a_row(output("ONE", 1920, 1080), vec![output("TWO", 1280, 720)])
    }

    #[test]
    fn outputs_sit_side_by_side() {
        let outputs = two();
        let areas: Vec<_> = outputs.iter().map(Outputs::geometry).collect();
        assert_eq!(
            areas,
            [
                Rectangle::new((0, 0).into(), (1920, 1080).into()),
                Rectangle::new((1920, 0).into(), (1280, 720).into()),
            ]
        );
    }

    #[test]
    fn the_bounds_hold_every_output() {
        assert_eq!(
            two().bounds(),
            Rectangle::new((0, 0).into(), (3200, 1080).into())
        );
    }

    #[test]
    fn an_area_belongs_to_the_output_showing_most_of_it() {
        let outputs = two();
        let mostly_second = Rectangle::new((1800, 0).into(), (400, 100).into());
        assert_eq!(
            outputs.most_overlapping(mostly_second).map(Output::name),
            Some("TWO".to_owned())
        );
        let nowhere = Rectangle::new((5000, 0).into(), (10, 10).into());
        assert!(outputs.most_overlapping(nowhere).is_none());
    }

    #[test]
    fn the_pointer_crosses_to_a_neighbor_but_stops_where_nothing_is() {
        let outputs = two();
        let crossed = outputs.clamp((1910.0, 10.0).into(), (1930.0, 10.0).into());
        assert_eq!(crossed, Point::from((1930.0, 10.0)));
        // Below the shorter output there is nothing: it stops at its edge.
        let stopped = outputs.clamp((2000.0, 700.0).into(), (2000.0, 900.0).into());
        assert_eq!(stopped, Point::from((2000.0, 719.0)));
        let left = outputs.clamp((5.0, 5.0).into(), (-20.0, 5.0).into());
        assert_eq!(left, Point::from((0.0, 5.0)));
    }

    #[test]
    fn a_place_on_no_output_is_the_nearest_that_is() {
        let outputs = two();
        let nearest = |x: f64, y: f64| outputs.nearest_point((x, y).into());
        assert_eq!(nearest(1930.0, 10.0), Point::from((1930.0, 10.0)));
        assert_eq!(nearest(5000.0, -7.0), Point::from((3199.0, 0.0)));
        // Below the shorter output, but close to the taller one beside it.
        assert_eq!(nearest(1925.0, 900.0), Point::from((1919.0, 900.0)));
    }
}
