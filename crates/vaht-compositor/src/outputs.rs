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

use self::arrangement::Arrangement;
use crate::config::{
    HdrRequest, LidClosed, LiveOutput, OutputEntry, OutputIdentity, OutputMode, OutputPlan,
    OutputProfile, OutputSettings, OutputTransform, SmithayTransform, Vrr,
};

/// What only the backend can do to an output.
pub(crate) trait OutputControl {
    /// Turns `output` on or off: clients see only outputs that are on, and
    /// only those are drawn.
    fn set_enabled(&mut self, output: &Output, is_enabled: bool);

    /// Sets `output`'s mode to the one nearest `mode`, or its preferred one
    /// without it.
    fn set_mode(&mut self, output: &Output, mode: Option<OutputMode>);

    /// Turns `output` as `transform` says.
    fn set_transform(&mut self, output: &Output, transform: Transform);
}

/// An [`OutputControl`] that changes nothing: the layout is made again with
/// the outputs as they are.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayoutOnly;

impl OutputControl for LayoutOnly {
    fn set_enabled(&mut self, _output: &Output, _is_enabled: bool) {}

    fn set_mode(&mut self, _output: &Output, _mode: Option<OutputMode>) {}

    fn set_transform(&mut self, _output: &Output, _transform: Transform) {}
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
}

impl Outputs {
    /// The size of the placeholder output, which no client sees.
    const PLACEHOLDER_SIZE: (i32, i32) = (1920, 1080);
    /// The placeholder's refresh rate in millihertz (60 Hz).
    const PLACEHOLDER_REFRESH_MILLIHERTZ: i32 = 60_000;

    /// The connector names, by prefix, of a laptop's own screen: embedded
    /// `DisplayPort`, LVDS and MIPI DSI.
    const INTERNAL_PANEL_PREFIXES: [&'static str; 3] = ["eDP", "LVDS", "DSI"];

    /// The outputs `first` and `rest`, the backend's, all on and laid out
    /// side by side from the left in that order, their tops level.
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
    /// Its display counts as unplugged while it is closed, and the profile the
    /// other outputs call for applies, as it would had they just been
    /// connected.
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
        self.configure_choosing(settings, backend, true)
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
    /// the connected outputs call for win over the one applied, which only
    /// serves if none does.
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
            .and_then(|name| settings.profile(name))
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

    /// Adds `output`, which the backend just found (an output plugged in
    /// or turned on), and sets every output up again.
    pub(crate) fn connect(
        &mut self,
        output: Output,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        if !self.connected.contains(&output) {
            tracing::info!(output = output.name(), "output connected");
            self.connected.push(output);
        }
        self.configure(settings, backend)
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
            self.connected.push(output);
        }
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
    /// is the rest set up again, which turns one on. While no output is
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
                return self.configure(settings, backend);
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
    /// Returns why not, for a person: there is no such profile, or an
    /// output it lists is not connected.
    pub(crate) fn apply_profile(
        &mut self,
        name: &str,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> Result<OutputChanges, String> {
        let profile = settings
            .profile(name)
            .ok_or_else(|| format!("outputs.toml has no profile called {name}"))?;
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

    /// Makes the next output primary: among the applied profile's primary
    /// candidates if it names any, else among the outputs on, left to
    /// right. None if no other output can be.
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
    /// already; it stays so while it is on.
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
    ) -> Vec<(String, OutputMode)> {
        let connected: Vec<OutputIdentity<'_>> =
            identities.iter().map(OwnedIdentity::as_identity).collect();
        let profile = settings.automatic_profile(&connected);
        identities
            .iter()
            .filter_map(|identity| {
                match settings.plan(profile, identity.as_identity()) {
                    OutputPlan::Follows(entry) if entry.enabled => entry.mode,
                    OutputPlan::Follows(_) | OutputPlan::Unlisted | OutputPlan::Off => None,
                }
                .map(|mode| (identity.connector.clone(), mode))
            })
            .collect()
    }

    /// Returns the names of the profiles of `settings` that can be applied with
    /// the outputs connected now, and of those that cannot.
    ///
    /// A profile cannot when an output it sets up is not connected. Each list
    /// is in the order written.
    pub(crate) fn profile_availability(
        &self,
        settings: &OutputSettings,
    ) -> (Vec<String>, Vec<String>) {
        let owned = self.connected_identities(settings);
        let connected: Vec<OutputIdentity<'_>> =
            owned.iter().map(OwnedIdentity::as_identity).collect();
        let (mut available, mut unavailable) = (Vec::new(), Vec::new());
        for name in settings.profile_names() {
            let fits = settings
                .profile(name)
                .is_some_and(|profile| profile.fits(&connected));
            if fits {
                &mut available
            } else {
                &mut unavailable
            }
            .push(name.to_owned());
        }
        (available, unavailable)
    }

    /// Returns every connected output as it is now, for `settings` to say
    /// which entry each follows: what a saved profile is made of.
    pub(crate) fn live(&self, settings: &OutputSettings) -> Vec<LiveOutput> {
        self.connected()
            .map(|output| {
                let identity = Self::identity(output);
                let is_enabled = self.iter().any(|on| on == output);
                let mode = output
                    .current_mode()
                    .filter(|_| is_enabled)
                    .map(|mode| OutputMode {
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

    /// Returns the scale of the output most of `area` is on, or the one at its
    /// top left corner, or the primary one's.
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

    /// Returns `output`'s area in global coordinates: its position, and its
    /// mode's size as its transform turns it and its scale shrinks it.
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
        let area = Self::geometry(self.at(from).unwrap_or(&self.primary)).to_f64();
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

        fn set_mode(&mut self, output: &Output, mode: Option<OutputMode>) {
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
        let settings: OutputSettings = toml::from_str(settings).expect("valid");
        outputs.configure(&settings, &mut backend);
        (outputs, backend)
    }

    /// A laptop's screen and a television, set up by `settings`.
    fn laptop_with_television(settings: &str) -> (Outputs, OutputSettings, FakeBackend) {
        let mut outputs = Outputs::in_a_row(
            output("eDP-1", 1920, 1080),
            vec![output("HDMI-A-1", 1920, 1080)],
        );
        let settings: OutputSettings = toml::from_str(settings).expect("valid");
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
    fn a_closed_lid_applies_the_other_screens_profile_and_opening_brings_back_the_first() {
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
        let changes = outputs.set_lid_closed(true, &settings, &mut backend);
        assert_eq!(outputs.profile(), Some("television"));
        assert_eq!(changes.applied_profile.as_deref(), Some("television"));
        outputs.set_lid_closed(false, &settings, &mut backend);
        assert_eq!(outputs.profile(), Some("both"));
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
        outputs.configure(&settings, &mut backend);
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
        outputs.configure(&settings, &mut backend);
        assert_eq!(backend.off, Vec::<String>::new(), "on once set up again");
        assert_eq!(outputs.iter().count(), 2);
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
        .expect("valid");
        let identity = |connector: &str| OwnedIdentity {
            connector: connector.to_owned(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
        };
        let mode = |width, height, refresh_millihertz| OutputMode {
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
        .expect("valid");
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
        let one = outputs.named("ONE").cloned().expect("on");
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
        .expect("valid");
        let mut backend = FakeBackend::default();
        outputs.configure(&settings, &mut backend);
        assert_eq!(backend.off, ["eDP-1"]);
        assert_eq!(outputs.profile(), Some("both"));
        let gone = outputs.named("DP-2").cloned().expect("on");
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
                .expect("connected");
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
}
