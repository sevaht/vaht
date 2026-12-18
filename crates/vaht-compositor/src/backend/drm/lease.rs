//! Leasing headsets to the programs that drive them (`wp_drm_lease_device_v1`).
//!
//! `SteamVR` and Monado take a VR headset's connector, a CRTC and its planes,
//! and show frames on it themselves, without vaht in between.
//!
//! vaht leaves non-desktop outputs (headsets) dark ([`super::device`]);
//! each GPU offers the ones on its connectors here. A lease ends when its
//! program lets go or quits, when the headset is unplugged, or when vaht
//! gives the GPUs up for another terminal (the program asks again once
//! vaht is back).
//!
//! Smithay looks a GPU's lease state up whenever a client speaks of it, so
//! each GPU's [`Leasing`] stays for as long as vaht runs, emptied and its
//! global hidden once the GPU is gone.

use std::collections::{HashMap, HashSet};

use smithay::backend::drm::{DrmDevice, DrmNode};
use smithay::reexports::drm::control::{connector, crtc};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::drm_lease::{
    DrmLease, DrmLeaseBuilder, DrmLeaseHandler, DrmLeaseRequest, DrmLeaseState, LeaseRejected,
};

use super::DrmBackend;
use crate::Compositor;
use crate::backend::Backend;
use crate::render::RenderRequest;

/// A headset plugged into a GPU, which vaht does not show the desktop on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Headset {
    /// The DRM connector the headset's display is on, leased with it.
    pub(crate) connector: connector::Handle,
    /// The CRTC that would drive it.
    pub(crate) crtc: crtc::Handle,
    /// The connector's name, such as `DP-2`.
    pub(crate) name: String,
    /// What the headset says it is.
    pub(crate) description: String,
}

/// What one GPU offers for lease, and the leases it has given.
#[derive(Debug)]
pub(super) struct Leasing {
    /// The protocol's state for the GPU.
    state: DrmLeaseState,
    /// The headsets offered.
    offered: Vec<Headset>,
    /// The leases given, revoked when dropped.
    active: Vec<DrmLease>,
    /// What a lease of each headset takes, claimed ahead by the render thread,
    /// which owns the device.
    ///
    /// A program's request is answered at once, with no wait on the driver.
    prepared: HashMap<connector::Handle, DrmLeaseBuilder>,
    /// The headsets whose claim was asked for and has not come.
    asked: HashSet<connector::Handle>,
}

/// Every GPU's leasing, by the GPU's node; none is ever removed.
pub(super) type Leases = HashMap<DrmNode, Leasing>;

impl Leasing {
    /// Starts offering leases on the GPU `node`, nothing yet; none if the
    /// GPU's node cannot be named to clients.
    pub(super) fn new(display: &DisplayHandle, node: DrmNode) -> Option<Self> {
        match DrmLeaseState::new::<Compositor>(display, &node) {
            Ok(state) => Some(Self {
                state,
                offered: Vec::new(),
                active: Vec::new(),
                prepared: HashMap::new(),
                asked: HashSet::new(),
            }),
            Err(error) => {
                tracing::warn!(%error, gpu = %node, "no headset can be leased from the GPU");
                None
            }
        }
    }

    /// Offers `headsets`, the GPU's now: those new are offered, those gone
    /// withdrawn, ending their leases.
    pub(super) fn follow(&mut self, headsets: &[Headset]) {
        let gone: Vec<Headset> = self
            .offered
            .iter()
            .filter(|offered| !headsets.contains(offered))
            .cloned()
            .collect();
        for headset in gone {
            self.withdraw(&headset);
        }
        for headset in headsets {
            if !self.offered.contains(headset) {
                tracing::info!(connector = headset.name, "a headset can be leased");
                self.state.add_connector::<Compositor>(
                    headset.connector,
                    headset.name.clone(),
                    headset.description.clone(),
                );
                self.offered.push(headset.clone());
            }
        }
    }

    /// Withdraws everything and hides the global: the GPU is gone.
    pub(super) fn retire(&mut self) {
        for headset in std::mem::take(&mut self.offered) {
            self.withdraw(&headset);
        }
        self.active.clear();
        self.state.disable_global::<Compositor>();
    }

    /// Ends every lease and offers nothing until [`Self::resume`]: vaht
    /// gives the GPU up for another terminal.
    pub(super) fn suspend(&mut self) {
        self.active.clear();
        self.state.suspend();
    }

    /// Offers the headsets again.
    pub(super) fn resume(&mut self) {
        self.state.resume::<Compositor>();
    }

    /// Stops offering `headset`, ending its lease.
    fn withdraw(&mut self, headset: &Headset) {
        tracing::info!(
            connector = headset.name,
            "a headset can no longer be leased"
        );
        self.state.withdraw_connector(headset.connector);
        self.prepared.remove(&headset.connector);
        self.offered.retain(|offered| offered != headset);
        self.active.retain(|lease| {
            !lease
                .connectors()
                .any(|leased| *leased == headset.connector)
        });
    }

    /// Returns the connectors of offered headsets whose claim has not been
    /// asked for, and notes that it is.
    pub(super) fn unclaimed(&mut self) -> Vec<connector::Handle> {
        let unclaimed: Vec<connector::Handle> = self
            .offered
            .iter()
            .map(|headset| headset.connector)
            .filter(|connector| {
                !self.prepared.contains_key(connector) && !self.asked.contains(connector)
            })
            .collect();
        self.asked.extend(unclaimed.iter().copied());
        unclaimed
    }

    /// Keeps the claim the render thread made for `connector`'s headset.
    pub(super) fn claimed(
        &mut self,
        connector: connector::Handle,
        builder: Option<DrmLeaseBuilder>,
    ) {
        self.asked.remove(&connector);
        if let Some(builder) = builder
            && self
                .offered
                .iter()
                .any(|headset| headset.connector == connector)
        {
            self.prepared.insert(connector, builder);
        }
    }

    /// Returns what to lease for `request`.
    ///
    /// The claim made ahead for the headset it names; rejected if it names
    /// anything else, or the claim is not ready.
    fn lease_for(&mut self, request: &DrmLeaseRequest) -> Result<DrmLeaseBuilder, LeaseRejected> {
        let [wanted] = request.connectors.as_slice() else {
            tracing::warn!(
                "a lease asked for other than one headset; only one is offered at a time"
            );
            return Err(LeaseRejected::default());
        };
        if !self
            .offered
            .iter()
            .any(|headset| headset.connector == *wanted)
        {
            tracing::warn!(?wanted, "a lease asked for an output that is no headset");
            return Err(LeaseRejected::default());
        }
        self.prepared.remove(wanted).ok_or_else(|| {
            tracing::warn!(
                ?wanted,
                "a lease asked for a headset whose claim is not ready"
            );
            LeaseRejected::default()
        })
    }
}

/// Claims what a lease of `headset` takes on `device`: its connector, its
/// CRTC and planes; fails if a plane cannot be had. Runs on the render
/// thread, which owns the device.
///
/// # Errors
///
/// Returns why the claim failed.
pub(super) fn prepare(
    device: &DrmDevice,
    headset: &Headset,
) -> Result<DrmLeaseBuilder, LeaseRejected> {
    let mut builder = DrmLeaseBuilder::new(device);
    builder.add_connector(headset.connector);
    builder.add_crtc(headset.crtc);
    let planes = device
        .planes(&headset.crtc)
        .map_err(LeaseRejected::with_cause)?;
    let (primary, claim) = planes
        .primary
        .iter()
        .find_map(|plane| {
            device
                .claim_plane(plane.handle, headset.crtc)
                .map(|claim| (plane.handle, claim))
        })
        .ok_or_else(LeaseRejected::default)?;
    builder.add_plane(primary, claim);
    if let Some((cursor, claim)) = planes.cursor.iter().find_map(|plane| {
        device
            .claim_plane(plane.handle, headset.crtc)
            .map(|claim| (plane.handle, claim))
    }) {
        builder.add_plane(cursor, claim);
    }
    Ok(builder)
}

impl DrmBackend {
    /// Follows the render thread's news of GPU `node`'s headsets, and asks
    /// it to claim what a lease of each takes.
    pub(super) fn follow_headsets(&mut self, node: DrmNode, headsets: &[Headset]) {
        if let Some(leasing) = self.leases.get_mut(&node) {
            leasing.follow(headsets);
        }
        self.ask_for_claims(node);
    }

    /// Asks the render thread to claim what a lease of each of GPU `node`'s
    /// headsets takes, for those not claimed.
    pub(super) fn ask_for_claims(&mut self, node: DrmNode) {
        let Some(connectors) = self.leases.get_mut(&node).map(Leasing::unclaimed) else {
            return;
        };
        if !connectors.is_empty() {
            self.thread
                .send(RenderRequest::PrepareLeases { node, connectors });
        }
    }

    /// Keeps the claim the render thread made for a headset of GPU `node`.
    pub(crate) fn lease_ready(
        &mut self,
        node: DrmNode,
        connector: connector::Handle,
        builder: Option<DrmLeaseBuilder>,
    ) {
        if let Some(leasing) = self.leases.get_mut(&node) {
            leasing.claimed(connector, builder);
        }
    }

    /// Returns the GPU `node`'s lease state.
    fn lease_state(&mut self, node: DrmNode) -> Option<&mut DrmLeaseState> {
        self.leases.get_mut(&node).map(|leasing| &mut leasing.state)
    }
}

impl DrmLeaseHandler for Compositor {
    fn drm_lease_state(&mut self, node: DrmNode) -> &mut DrmLeaseState {
        let state = match &mut self.backend {
            Backend::Drm(backend) => backend.lease_state(node),
            Backend::Winit(_) | Backend::Headless(_) => None,
        };
        // Only a GPU with a leasing has a global for clients to speak of,
        // and a leasing is never removed.
        state.expect("a client speaks only of GPUs offering leases")
    }

    fn lease_request(
        &mut self,
        node: DrmNode,
        request: DrmLeaseRequest,
    ) -> Result<DrmLeaseBuilder, LeaseRejected> {
        let Backend::Drm(backend) = &mut self.backend else {
            return Err(LeaseRejected::default());
        };
        let Some(leasing) = backend.leases.get_mut(&node) else {
            return Err(LeaseRejected::default());
        };
        let builder = leasing.lease_for(&request);
        backend.ask_for_claims(node);
        builder
    }

    fn new_active_lease(&mut self, node: DrmNode, lease: DrmLease) {
        if let Backend::Drm(backend) = &mut self.backend
            && let Some(leasing) = backend.leases.get_mut(&node)
        {
            tracing::info!(gpu = %node, lease = lease.id(), "a headset is leased");
            leasing.active.push(lease);
        }
    }

    fn lease_destroyed(&mut self, node: DrmNode, lease_id: u32) {
        if let Backend::Drm(backend) = &mut self.backend
            && let Some(leasing) = backend.leases.get_mut(&node)
        {
            tracing::info!(gpu = %node, lease = lease_id, "a headset's lease ended");
            leasing.active.retain(|lease| lease.id() != lease_id);
            backend.ask_for_claims(node);
        }
    }
}
