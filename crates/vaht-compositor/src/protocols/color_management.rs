//! `wp_color_manager_v1`: programs saying what their pixels mean (HDR
//! video and games: BT.2100 PQ) and learning what each output shows
//! ([`crate::color`]).
//!
//! vaht describes color parametrically: named or given primaries, a
//! named or power transfer function, luminances and mastering metadata; and
//! Windows-scRGB and Windows-BT.2100, which games' Vulkan drivers use. ICC
//! profiles of RGB colorants and curves are read (`color/icc.rs`), on a
//! thread of their own since a program's file may be slow to read; others are
//! refused. A
//! surface's description is double-buffered with its commits; the scene
//! converts its pixels into its output's. A surface's feedback
//! object is told the description of the output it shows on, the one it
//! should draw in, whenever that changes.
//!
//! Smithay has no color management yet (Smithay#1143 is a draft of these
//! protocols); `tools/smithay-watch` says when it does.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use smithay::output::Output;
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_output_v1::{self, WpColorManagementOutputV1},
    wp_color_management_surface_feedback_v1::{self, WpColorManagementSurfaceFeedbackV1},
    wp_color_management_surface_v1::{self, WpColorManagementSurfaceV1},
    wp_color_manager_v1::{self, WpColorManagerV1},
    wp_image_description_creator_icc_v1::{self, WpImageDescriptionCreatorIccV1},
    wp_image_description_creator_params_v1::{self, WpImageDescriptionCreatorParamsV1},
    wp_image_description_info_v1::WpImageDescriptionInfoV1,
    wp_image_description_v1::{self, WpImageDescriptionV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};
use smithay::wayland::compositor::{Cacheable, SurfaceData, with_states};

use crate::Compositor;
use crate::color::{
    Chromaticity, ImageDescription, Luminances, Primaries, TransferFunction, Unsupported,
};
use crate::mailbox::Mailbox;

/// The protocol version vaht speaks.
const VERSION: u32 = 3;

/// The version from which sRGB's own transfer function goes by the name
/// `compound_power_2_4`, `srgb` being deprecated as ambiguous.
const COMPOUND_POWER_SINCE: u32 = 2;

/// The transfer functions vaht converts, by name, besides sRGB's own
/// ([`srgb_transfer_name`]).
const TRANSFER_FUNCTIONS: [wp_color_manager_v1::TransferFunction; 5] = [
    wp_color_manager_v1::TransferFunction::Gamma22,
    wp_color_manager_v1::TransferFunction::Gamma28,
    wp_color_manager_v1::TransferFunction::Bt1886,
    wp_color_manager_v1::TransferFunction::ExtLinear,
    wp_color_manager_v1::TransferFunction::St2084Pq,
];

/// The primaries vaht knows by name.
const NAMED_PRIMARIES: [wp_color_manager_v1::Primaries; 9] = [
    wp_color_manager_v1::Primaries::Srgb,
    wp_color_manager_v1::Primaries::PalM,
    wp_color_manager_v1::Primaries::Pal,
    wp_color_manager_v1::Primaries::Ntsc,
    wp_color_manager_v1::Primaries::GenericFilm,
    wp_color_manager_v1::Primaries::Bt2020,
    wp_color_manager_v1::Primaries::DciP3,
    wp_color_manager_v1::Primaries::DisplayP3,
    wp_color_manager_v1::Primaries::AdobeRgb,
];

/// What vaht can do, told to each program that binds the manager.
///
/// Windows-BT.2100 is told besides, to those whose version has it.
const FEATURES: [wp_color_manager_v1::Feature; 7] = [
    wp_color_manager_v1::Feature::IccV2V4,
    wp_color_manager_v1::Feature::Parametric,
    wp_color_manager_v1::Feature::SetPrimaries,
    wp_color_manager_v1::Feature::SetTfPower,
    wp_color_manager_v1::Feature::SetLuminances,
    wp_color_manager_v1::Feature::SetMasteringDisplayPrimaries,
    wp_color_manager_v1::Feature::WindowsScrgb,
];

/// The color manager, and the outputs' color objects, told when an
/// output's description changes.
#[derive(Debug, Default)]
pub(crate) struct ColorManagement {
    /// Every `wp_color_management_output_v1`.
    outputs: Vec<WpColorManagementOutputV1>,
    /// Information objects asked for, and what to tell them, once the
    /// requests that made them are dispatched.
    undescribed: Vec<(WpImageDescriptionInfoV1, ImageDescription)>,
    /// Where profiles go to be read, once a program has given one.
    profile_reader: Option<std::sync::mpsc::Sender<ProfileJob>>,
}

/// An ICC profile to read, and the image description it is for.
type ProfileJob = (IccFile, WpImageDescriptionV1);

impl ColorManagement {
    /// Offers the manager on `display`.
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<Compositor, WpColorManagerV1, _>(VERSION, ());
        Self::default()
    }

    /// Tells each information object asked for what its description is:
    /// after the clients' requests are dispatched, since that destroys it.
    pub(crate) fn describe_asked(&mut self) {
        for (info_object, description) in self.undescribed.drain(..) {
            if info_object.is_alive() {
                describe(&info_object, &description);
            }
        }
    }

    /// Has the profile in `file` read off the compositor's thread, and
    /// `object` told what it describes once it is.
    ///
    /// A program's file may be slow to read, or never finish (one served by
    /// a FUSE file system): one thread reads every profile, in turn, so the
    /// compositor waits for none and a program's many files cost one at a
    /// time.
    fn read_profile(&mut self, mailbox: &Mailbox, file: IccFile, object: WpImageDescriptionV1) {
        let mut job = (file, object);
        // A reader that ended (it panicked) is started anew, once.
        for _ in 0..2 {
            if self.profile_reader.is_none() {
                self.profile_reader = Self::start_profile_reader(mailbox);
            }
            let Some(reader) = &self.profile_reader else {
                break;
            };
            match reader.send(job) {
                Ok(()) => return,
                Err(std::sync::mpsc::SendError(unsent)) => {
                    job = unsent;
                    self.profile_reader = None;
                }
            }
        }
        ProfileDescription::settle(
            &job.1,
            Err((
                wp_image_description_v1::Cause::OperatingSystem,
                "vaht has no thread to read the profile on",
            )),
        );
    }

    /// Starts the thread that reads profiles, posting what each describes
    /// to `mailbox`; none if it cannot start.
    fn start_profile_reader(mailbox: &Mailbox) -> Option<std::sync::mpsc::Sender<ProfileJob>> {
        let (reader, jobs) = std::sync::mpsc::channel::<ProfileJob>();
        let mailbox = mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("profiles".to_owned())
            .spawn(move || {
                for (file, object) in jobs {
                    let outcome = ProfileDescription::read(&file);
                    let is_posted = mailbox.post("an ICC profile's description", move |_| {
                        ProfileDescription::settle(&object, outcome);
                    });
                    if !is_posted {
                        // vaht is stopping: no one waits for the rest.
                        return;
                    }
                }
            });
        spawned
            .inspect_err(|error| {
                tracing::warn!(%error, "could not start the thread that reads ICC profiles");
            })
            .ok()
            .map(|_thread| reader)
    }

    /// Tells programs watching `output` that what it shows changed (it
    /// went into or out of HDR).
    pub(crate) fn output_changed(&self, output: &Output) {
        for object in &self.outputs {
            if object
                .data::<OutputColorWatch>()
                .and_then(|data| data.output.upgrade().ok())
                .is_some_and(|watched| Output::from_resource(&watched).as_ref() == Some(output))
            {
                object.image_description_changed();
            }
        }
    }
}

/// A surface's description, double-buffered: none is sRGB.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SurfaceColor {
    /// What its pixels mean, if it said.
    pub(crate) description: Option<ImageDescription>,
}

impl Cacheable for SurfaceColor {
    fn commit(&mut self, _dh: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Returns what the pixels of the surface whose `states` these are mean.
pub(crate) fn surface_description(states: &SurfaceData) -> ImageDescription {
    states
        .cached_state
        .get::<SurfaceColor>()
        .current()
        .description
        .unwrap_or(ImageDescription::SRGB)
}

/// Tells the feedback objects of the surface whose `states` these are, if it
/// has any, that it shows on `output`.
///
/// Whose description it should draw in, if that changed.
pub(crate) fn tell_preferred(states: &SurfaceData, output: &Output) {
    let Some(colors) = states.data_map.get::<SurfaceColorObjects>() else {
        return;
    };
    let description = ImageDescription::of_output(output);
    let Ok(feedbacks) = colors.feedbacks.lock() else {
        return;
    };
    for feedback in feedbacks.iter() {
        if let Some(data) = feedback.data::<SurfaceFeedbackState>()
            && data.prefer(description)
        {
            tell_preferred_changed(feedback, description);
        }
    }
}

/// Tells `feedback` that its surface should draw in `description`, by the
/// event its version has.
fn tell_preferred_changed(
    feedback: &WpColorManagementSurfaceFeedbackV1,
    description: ImageDescription,
) {
    let identity = WireIdentity::of(description);
    if feedback.version() >= wp_color_management_surface_feedback_v1::EVT_PREFERRED_CHANGED2_SINCE {
        feedback.preferred_changed2(identity.high, identity.low);
    } else {
        feedback.preferred_changed(identity.folded());
    }
}

/// Tells `object` that it is ready and stands for `description`, by the event
/// its version has.
fn tell_ready(object: &WpImageDescriptionV1, description: ImageDescription) {
    let identity = WireIdentity::of(description);
    if object.version() >= wp_image_description_v1::EVT_READY2_SINCE {
        object.ready2(identity.high, identity.low);
    } else {
        object.ready(identity.folded());
    }
}

/// An image description's identity ([`ImageDescription::identity`]) as the
/// protocol sends it: in halves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WireIdentity {
    /// The high 32 bits.
    high: u32,
    /// The low 32 bits.
    low: u32,
}

impl WireIdentity {
    /// Returns the identity of `description`.
    fn of(description: ImageDescription) -> Self {
        Self::from_number(description.identity())
    }

    /// Returns `identity` in halves.
    const fn from_number(identity: u64) -> Self {
        let [h0, h1, h2, h3, l0, l1, l2, l3] = identity.to_be_bytes();
        Self {
            high: u32::from_be_bytes([h0, h1, h2, h3]),
            low: u32::from_be_bytes([l0, l1, l2, l3]),
        }
    }

    /// Returns the one 32-bit number version 1 has room for; never 0, which
    /// stands for none.
    fn folded(self) -> u32 {
        (self.high ^ self.low).max(1)
    }
}

/// What a surface's color objects are, kept with it.
#[derive(Debug, Default)]
struct SurfaceColorObjects {
    /// Whether it has a `wp_color_management_surface_v1`: one at most.
    has_surface_object: AtomicBool,
    /// Its feedback objects.
    feedbacks: Mutex<Vec<WpColorManagementSurfaceFeedbackV1>>,
}

/// What an output color object watches.
#[derive(Debug)]
pub(crate) struct OutputColorWatch {
    /// The output the watch follows; weak, so a gone output ends it.
    output: Weak<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
}

/// What a surface color object belongs to.
#[derive(Debug)]
pub(crate) struct SurfaceColorTarget {
    /// The surface the object describes; weak, so a gone surface ends it.
    surface: Weak<WlSurface>,
}

/// What a feedback object belongs to, and what it last told.
#[derive(Debug)]
pub(crate) struct SurfaceFeedbackState {
    /// The surface the feedback is for; weak, so a gone surface ends it.
    surface: Weak<WlSurface>,
    /// The description it should draw in.
    preferred: Mutex<ImageDescription>,
    /// The identity last told, 0 for none.
    told: AtomicU64,
}

impl SurfaceFeedbackState {
    /// Makes `description` the preferred one; returns whether that changed
    /// what was last told.
    fn prefer(&self, description: ImageDescription) -> bool {
        if let Ok(mut preferred) = self.preferred.lock() {
            *preferred = description;
        }
        let identity = description.identity();
        self.told.swap(identity, Ordering::Relaxed) != identity
    }

    /// Returns the description the surface should draw in.
    fn preferred(&self) -> ImageDescription {
        self.preferred
            .lock()
            .map_or(ImageDescription::SRGB, |preferred| *preferred)
    }
}

/// What an image description object stands for.
#[derive(Debug)]
pub(crate) struct ImageDescriptionObject {
    /// What the object describes, once the client's parameters are complete.
    description: ImageDescription,
    /// Whether a program may ask what it is: vaht's own (an output's, a
    /// surface's preferred), not one the program made.
    is_informative: bool,
}

/// What a parametric creator has been given so far.
#[derive(Debug, Default)]
pub(crate) struct ParametricDraft {
    /// The parameters.
    given: Mutex<Parameters>,
}

/// The parameters of an image description being made.
#[derive(Debug, Default, Clone, Copy)]
struct Parameters {
    /// The transfer function.
    transfer: Option<TransferFunction>,
    /// The primaries the client set, if it has.
    primaries: Option<Primaries>,
    /// The luminances the client set, if it has.
    luminances: Option<Luminances>,
    /// Whether mastering display primaries were given (vaht keeps no
    /// more than that they were: it maps gamut by the primaries).
    has_mastering_primaries: bool,
    /// The mastering display's black and peak.
    mastering_luminance: Option<(f64, f64)>,
    /// The brightest pixel of the content.
    max_cll: Option<f64>,
    /// The brightest frame average of the content.
    max_fall: Option<f64>,
}

impl Parameters {
    /// Returns the description made of the parameters, or none if the
    /// transfer function or primaries are missing.
    fn description(&self) -> Option<ImageDescription> {
        let (transfer, primaries) = (self.transfer?, self.primaries?);
        let defaults = match transfer {
            TransferFunction::Pq => Luminances::PQ,
            TransferFunction::Power(exponent) if (exponent - 2.4).abs() < f64::EPSILON => {
                Luminances {
                    min: 0.01,
                    max: 100.0,
                    reference: 100.0,
                }
            }
            TransferFunction::Srgb | TransferFunction::Power(_) | TransferFunction::Linear => {
                Luminances::SDR
            }
        };
        let mut luminances = self.luminances.unwrap_or(defaults);
        if transfer.is_absolute() {
            // PQ's range is fixed: 10 000 above its black.
            luminances.max = luminances.min + TransferFunction::PQ_PEAK;
        }
        let target_peak = self
            .max_cll
            .or(self.mastering_luminance.map(|(_, peak)| peak));
        Some(ImageDescription {
            primaries,
            transfer,
            luminances,
            target_peak,
        })
    }

    /// Takes the parameter `request` gives, or says why not: the protocol
    /// error to raise.
    fn set(
        &mut self,
        request: &wp_image_description_creator_params_v1::Request,
    ) -> Result<(), (wp_image_description_creator_params_v1::Error, &'static str)> {
        use wp_image_description_creator_params_v1::{Error, Request};
        /// Fails with `already_set` if `slot` is.
        fn unset<T>(slot: Option<T>, what: &'static str) -> Result<(), (Error, &'static str)> {
            slot.map_or(Ok(()), |_| Err((Error::AlreadySet, what)))
        }
        match request {
            &Request::SetTfNamed { tf } => {
                unset(self.transfer, "the transfer function is set")?;
                let transfer = tf.into_result().ok().and_then(transfer_named);
                self.transfer = Some(
                    transfer.ok_or((Error::InvalidTf, "vaht does not convert that function"))?,
                );
            }
            &Request::SetTfPower { eexp } => {
                unset(self.transfer, "the transfer function is set")?;
                if !(10_000..=100_000).contains(&eexp) {
                    return Err((Error::InvalidTf, "the exponent is 1 to 10"));
                }
                self.transfer = Some(TransferFunction::Power(f64::from(eexp) / 10_000.0));
            }
            &Request::SetPrimariesNamed { primaries } => {
                unset(self.primaries, "the primaries are set")?;
                let named = primaries.into_result().ok().and_then(primaries_named);
                self.primaries =
                    Some(named.ok_or((Error::InvalidPrimariesNamed, "vaht does not know them"))?);
            }
            &Request::SetPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => {
                unset(self.primaries, "the primaries are set")?;
                self.primaries = Some(primaries_given([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]));
            }
            &Request::SetLuminances {
                min_lum,
                max_lum,
                reference_lum,
            } => {
                unset(self.luminances, "the luminances are set")?;
                let min = f64::from(min_lum) / 10_000.0;
                let (max, reference) = (f64::from(max_lum), f64::from(reference_lum));
                if max <= min || reference <= min {
                    return Err((
                        Error::InvalidLuminance,
                        "the peak and white must exceed black",
                    ));
                }
                self.luminances = Some(Luminances {
                    min,
                    max,
                    reference,
                });
            }
            Request::SetMasteringDisplayPrimaries { .. } => {
                if self.has_mastering_primaries {
                    return Err((Error::AlreadySet, "the mastering primaries are set"));
                }
                self.has_mastering_primaries = true;
            }
            &Request::SetMasteringLuminance { min_lum, max_lum } => {
                unset(self.mastering_luminance, "the mastering luminance is set")?;
                let (min, max) = (f64::from(min_lum) / 10_000.0, f64::from(max_lum));
                if max <= min {
                    return Err((Error::InvalidLuminance, "the peak must exceed black"));
                }
                self.mastering_luminance = Some((min, max));
            }
            &Request::SetMaxCll { max_cll } => {
                unset(self.max_cll, "max CLL is set")?;
                self.max_cll = Some(f64::from(max_cll));
            }
            &Request::SetMaxFall { max_fall } => {
                unset(self.max_fall, "max FALL is set")?;
                self.max_fall = Some(f64::from(max_fall));
            }
            Request::Create { .. } | _ => {}
        }
        Ok(())
    }
}

/// Returns the name sRGB's own transfer function has in `version` of the
/// protocol.
const fn srgb_transfer_name(version: u32) -> wp_color_manager_v1::TransferFunction {
    if version >= COMPOUND_POWER_SINCE {
        wp_color_manager_v1::TransferFunction::CompoundPower24
    } else {
        wp_color_manager_v1::TransferFunction::Srgb
    }
}

/// Returns the transfer function `named`, if vaht converts it.
fn transfer_named(named: wp_color_manager_v1::TransferFunction) -> Option<TransferFunction> {
    match named {
        wp_color_manager_v1::TransferFunction::Srgb
        | wp_color_manager_v1::TransferFunction::CompoundPower24 => Some(TransferFunction::Srgb),
        wp_color_manager_v1::TransferFunction::Gamma22 => Some(TransferFunction::Power(2.2)),
        wp_color_manager_v1::TransferFunction::Gamma28 => Some(TransferFunction::Power(2.8)),
        wp_color_manager_v1::TransferFunction::Bt1886 => Some(TransferFunction::Power(2.4)),
        wp_color_manager_v1::TransferFunction::ExtLinear => Some(TransferFunction::Linear),
        wp_color_manager_v1::TransferFunction::St2084Pq => Some(TransferFunction::Pq),
        wp_color_manager_v1::TransferFunction::St240
        | wp_color_manager_v1::TransferFunction::Log100
        | wp_color_manager_v1::TransferFunction::Log316
        | wp_color_manager_v1::TransferFunction::Xvycc
        | wp_color_manager_v1::TransferFunction::ExtSrgb
        | wp_color_manager_v1::TransferFunction::St428
        | wp_color_manager_v1::TransferFunction::Hlg
        | _ => None,
    }
}

/// Returns the primaries `named`, if vaht knows them.
fn primaries_named(named: wp_color_manager_v1::Primaries) -> Option<Primaries> {
    /// Illuminant C, the white of old television standards.
    const ILLUMINANT_C: Chromaticity = Chromaticity::new(0.310, 0.316);
    /// DCI's white, cinema projection's.
    const DCI: Chromaticity = Chromaticity::new(0.314, 0.351);
    /// D65.
    const D65: Chromaticity = Primaries::SRGB.white;
    let primaries = |red: (f64, f64), green: (f64, f64), blue: (f64, f64), white| Primaries {
        red: Chromaticity::new(red.0, red.1),
        green: Chromaticity::new(green.0, green.1),
        blue: Chromaticity::new(blue.0, blue.1),
        white,
    };
    match named {
        wp_color_manager_v1::Primaries::Srgb => Some(Primaries::SRGB),
        wp_color_manager_v1::Primaries::PalM => Some(primaries(
            (0.67, 0.33),
            (0.21, 0.71),
            (0.14, 0.08),
            ILLUMINANT_C,
        )),
        wp_color_manager_v1::Primaries::Pal => {
            Some(primaries((0.64, 0.33), (0.29, 0.60), (0.15, 0.06), D65))
        }
        wp_color_manager_v1::Primaries::Ntsc => Some(primaries(
            (0.630, 0.340),
            (0.310, 0.595),
            (0.155, 0.070),
            D65,
        )),
        wp_color_manager_v1::Primaries::GenericFilm => Some(primaries(
            (0.681, 0.319),
            (0.243, 0.692),
            (0.145, 0.049),
            ILLUMINANT_C,
        )),
        wp_color_manager_v1::Primaries::Bt2020 => Some(Primaries::BT2020),
        wp_color_manager_v1::Primaries::DciP3 => Some(primaries(
            (0.680, 0.320),
            (0.265, 0.690),
            (0.150, 0.060),
            DCI,
        )),
        wp_color_manager_v1::Primaries::DisplayP3 => Some(Primaries::DISPLAY_P3),
        wp_color_manager_v1::Primaries::AdobeRgb => {
            Some(primaries((0.64, 0.33), (0.21, 0.71), (0.15, 0.06), D65))
        }
        wp_color_manager_v1::Primaries::Cie1931Xyz | _ => None,
    }
}

/// Returns the primaries given as the protocol's millionths.
fn primaries_given(numbers: [i32; 8]) -> Primaries {
    let point = |index: usize| {
        Chromaticity::new(
            f64::from(numbers[index]) / 1_000_000.0,
            f64::from(numbers[index + 1]) / 1_000_000.0,
        )
    };
    Primaries {
        red: point(0),
        green: point(2),
        blue: point(4),
        white: point(6),
    }
}

/// Returns `primaries` as the protocol's millionths.
fn primaries_numbers(primaries: Primaries) -> [i32; 8] {
    let million = |value: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "chromaticities are between 0 and 1"
        )]
        let number = (value * 1_000_000.0).round() as i32;
        number
    };
    [
        primaries.red,
        primaries.green,
        primaries.blue,
        primaries.white,
    ]
    .iter()
    .flat_map(|point| [million(point.x), million(point.y)])
    .collect::<Vec<_>>()
    .try_into()
    .unwrap_or([0; 8])
}

/// Returns `nits` as a whole number for the protocol.
fn whole(nits: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "luminances are positive and far below u32::MAX"
    )]
    let number = nits.max(0.0).round() as u32;
    number
}

/// Makes `id` an image description of `description` and says it is ready.
fn ready_description(
    data_init: &mut DataInit<'_, Compositor>,
    id: New<WpImageDescriptionV1>,
    description: ImageDescription,
    is_informative: bool,
) {
    let object = data_init.init(
        id,
        ImageDescriptionObject {
            description,
            is_informative,
        },
    );
    tell_ready(&object, description);
}

/// Tells `info_object` what `description` is, then that that is all.
fn describe(info_object: &WpImageDescriptionInfoV1, description: &ImageDescription) {
    let [rx, ry, gx, gy, bx, by, wx, wy] = primaries_numbers(description.primaries);
    info_object.primaries(rx, ry, gx, gy, bx, by, wx, wy);
    if let Some(named) = NAMED_PRIMARIES
        .iter()
        .find(|named| primaries_named(**named) == Some(description.primaries))
    {
        info_object.primaries_named(*named);
    }
    match description.transfer {
        TransferFunction::Srgb => {
            info_object.tf_named(srgb_transfer_name(info_object.version()));
        }
        TransferFunction::Linear => {
            info_object.tf_named(wp_color_manager_v1::TransferFunction::ExtLinear);
        }
        TransferFunction::Pq => {
            info_object.tf_named(wp_color_manager_v1::TransferFunction::St2084Pq);
        }
        TransferFunction::Power(exponent) => info_object.tf_power(whole(exponent * 10_000.0)),
    }
    let luminances = description.luminances;
    let min = whole(luminances.min * 10_000.0);
    info_object.luminances(min, whole(luminances.max), whole(luminances.reference));
    info_object.target_primaries(rx, ry, gx, gy, bx, by, wx, wy);
    let peak = description.target_peak.unwrap_or(luminances.max);
    info_object.target_luminance(min, whole(peak));
    info_object.done();
}

impl GlobalDispatch<WpColorManagerV1, ()> for Compositor {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WpColorManagerV1>,
        (): &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        manager.supported_intent(wp_color_manager_v1::RenderIntent::Perceptual);
        for feature in FEATURES {
            manager.supported_feature(feature);
        }
        if manager.version() >= wp_color_manager_v1::REQ_CREATE_WINDOWS_BT2100_SINCE {
            manager.supported_feature(wp_color_manager_v1::Feature::WindowsBt2100);
        }
        manager.supported_tf_named(srgb_transfer_name(manager.version()));
        for transfer in TRANSFER_FUNCTIONS {
            manager.supported_tf_named(transfer);
        }
        for primaries in NAMED_PRIMARIES {
            manager.supported_primaries_named(primaries);
        }
        manager.done();
    }
}

impl Dispatch<WpColorManagerV1, ()> for Compositor {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WpColorManagerV1,
        request: wp_color_manager_v1::Request,
        (): &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wp_color_manager_v1::Request::GetOutput { id, output } => {
                let object = data_init.init(
                    id,
                    OutputColorWatch {
                        output: output.downgrade(),
                    },
                );
                state.protocols.color_management.outputs.push(object);
            }
            wp_color_manager_v1::Request::GetSurface { id, surface } => {
                let objects = with_states(&surface, |states| {
                    states
                        .data_map
                        .insert_if_missing_threadsafe(SurfaceColorObjects::default);
                    states
                        .data_map
                        .get::<SurfaceColorObjects>()
                        .is_some_and(|objects| {
                            objects.has_surface_object.swap(true, Ordering::Relaxed)
                        })
                });
                if objects {
                    resource.post_error(
                        wp_color_manager_v1::Error::SurfaceExists,
                        "the surface already has a color management object",
                    );
                    return;
                }
                data_init.init(
                    id,
                    SurfaceColorTarget {
                        surface: surface.downgrade(),
                    },
                );
            }
            wp_color_manager_v1::Request::GetSurfaceFeedback { id, surface } => {
                let description = ImageDescription::of_output(state.outputs.primary());
                let feedback = data_init.init(
                    id,
                    SurfaceFeedbackState {
                        surface: surface.downgrade(),
                        preferred: Mutex::new(description),
                        told: AtomicU64::new(description.identity()),
                    },
                );
                with_states(&surface, |states| {
                    states
                        .data_map
                        .insert_if_missing_threadsafe(SurfaceColorObjects::default);
                    if let Some(objects) = states.data_map.get::<SurfaceColorObjects>()
                        && let Ok(mut feedbacks) = objects.feedbacks.lock()
                    {
                        feedbacks.push(feedback);
                    }
                });
            }
            wp_color_manager_v1::Request::CreateIccCreator { obj } => {
                data_init.init(obj, IccDraft::default());
            }
            wp_color_manager_v1::Request::CreateParametricCreator { obj } => {
                data_init.init(obj, ParametricDraft::default());
            }
            wp_color_manager_v1::Request::CreateWindowsScrgb { image_description } => {
                // sRGB primaries, linear, 1.0 at 80 cd/m², reaching 10 000;
                // reference white assumed at 203 (BT.2408).
                let scrgb = ImageDescription {
                    primaries: Primaries::SRGB,
                    transfer: TransferFunction::Linear,
                    luminances: Luminances {
                        min: 0.0,
                        max: 80.0,
                        reference: Luminances::PQ.reference,
                    },
                    target_peak: Some(TransferFunction::PQ_PEAK),
                };
                ready_description(data_init, image_description, scrgb, false);
            }
            wp_color_manager_v1::Request::CreateWindowsBt2100 { image_description } => {
                // Its reference white is assumed at 203 too, and what the
                // content reaches is unknown.
                let bt2100 = ImageDescription {
                    primaries: Primaries::BT2020,
                    transfer: TransferFunction::Pq,
                    luminances: Luminances::PQ,
                    target_peak: None,
                };
                ready_description(data_init, image_description, bt2100, false);
            }
            wp_color_manager_v1::Request::GetImageDescription {
                image_description, ..
            } => {
                // References come from other protocols, and vaht has none that
                // gives one.
                let object = data_init.init(image_description, FailedDescription);
                object.failed(
                    wp_image_description_v1::Cause::Unsupported,
                    "vaht gives out no references to image descriptions".to_owned(),
                );
            }
            wp_color_manager_v1::Request::Destroy | _ => {}
        }
    }
}

impl Dispatch<WpColorManagementOutputV1, OutputColorWatch> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WpColorManagementOutputV1,
        request: wp_color_management_output_v1::Request,
        data: &OutputColorWatch,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_color_management_output_v1::Request::GetImageDescription { image_description } =
            request
        {
            let description = data
                .output
                .upgrade()
                .ok()
                .and_then(|output| Output::from_resource(&output))
                .map_or(ImageDescription::SRGB, |output| {
                    ImageDescription::of_output(&output)
                });
            ready_description(data_init, image_description, description, true);
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &WpColorManagementOutputV1,
        _data: &OutputColorWatch,
    ) {
        state
            .protocols
            .color_management
            .outputs
            .retain(|output| output != resource);
    }
}

impl Dispatch<WpColorManagementSurfaceV1, SurfaceColorTarget> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &WpColorManagementSurfaceV1,
        request: wp_color_management_surface_v1::Request,
        data: &SurfaceColorTarget,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let Ok(surface) = data.surface.upgrade() else {
            if !matches!(request, wp_color_management_surface_v1::Request::Destroy) {
                resource.post_error(
                    wp_color_management_surface_v1::Error::Inert,
                    "the surface was destroyed",
                );
            }
            return;
        };
        let description = match request {
            wp_color_management_surface_v1::Request::SetImageDescription {
                image_description,
                render_intent,
            } => {
                if render_intent.into_result().ok()
                    != Some(wp_color_manager_v1::RenderIntent::Perceptual)
                {
                    resource.post_error(
                        wp_color_management_surface_v1::Error::RenderIntent,
                        "vaht renders perceptually only",
                    );
                    return;
                }
                let given = image_description
                    .data::<ImageDescriptionObject>()
                    .map(|object| object.description)
                    .or_else(|| {
                        image_description
                            .data::<ProfileDescription>()
                            .and_then(|object| object.description.get().copied())
                    });
                let Some(given) = given else {
                    resource.post_error(
                        wp_color_management_surface_v1::Error::ImageDescription,
                        "the image description is not ready",
                    );
                    return;
                };
                Some(given)
            }
            wp_color_management_surface_v1::Request::UnsetImageDescription
            | wp_color_management_surface_v1::Request::Destroy => None,
            _ => return,
        };
        with_states(&surface, |states| {
            states
                .cached_state
                .get::<SurfaceColor>()
                .pending()
                .description = description;
        });
    }

    fn destroyed(
        _state: &mut Self,
        _client: ClientId,
        _resource: &WpColorManagementSurfaceV1,
        data: &SurfaceColorTarget,
    ) {
        if let Ok(surface) = data.surface.upgrade() {
            with_states(&surface, |states| {
                if let Some(objects) = states.data_map.get::<SurfaceColorObjects>() {
                    objects.has_surface_object.store(false, Ordering::Relaxed);
                }
            });
        }
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, SurfaceFeedbackState> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &WpColorManagementSurfaceFeedbackV1,
        request: wp_color_management_surface_feedback_v1::Request,
        data: &SurfaceFeedbackState,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let id = match request {
            wp_color_management_surface_feedback_v1::Request::GetPreferred {
                image_description,
            }
            | wp_color_management_surface_feedback_v1::Request::GetPreferredParametric {
                image_description,
            } => image_description,
            wp_color_management_surface_feedback_v1::Request::Destroy | _ => return,
        };
        if data.surface.upgrade().is_err() {
            data_init.init(
                id,
                ImageDescriptionObject {
                    description: ImageDescription::SRGB,
                    is_informative: false,
                },
            );
            resource.post_error(
                wp_color_management_surface_feedback_v1::Error::Inert,
                "the surface was destroyed",
            );
            return;
        }
        ready_description(data_init, id, data.preferred(), true);
    }

    fn destroyed(
        _state: &mut Self,
        _client: ClientId,
        resource: &WpColorManagementSurfaceFeedbackV1,
        data: &SurfaceFeedbackState,
    ) {
        if let Ok(surface) = data.surface.upgrade() {
            with_states(&surface, |states| {
                if let Some(objects) = states.data_map.get::<SurfaceColorObjects>()
                    && let Ok(mut feedbacks) = objects.feedbacks.lock()
                {
                    feedbacks.retain(|feedback| feedback != resource);
                }
            });
        }
    }
}

impl Dispatch<WpImageDescriptionCreatorIccV1, IccDraft> for Compositor {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WpImageDescriptionCreatorIccV1,
        request: wp_image_description_creator_icc_v1::Request,
        data: &IccDraft,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_image_description_creator_icc_v1::{Error, Request};
        let Ok(mut file) = data.file.lock() else {
            return;
        };
        match request {
            Request::SetIccFile {
                icc_profile,
                offset,
                length,
            } => {
                if file.is_some() {
                    resource.post_error(Error::AlreadySet, "the ICC file is set");
                    return;
                }
                match IccFile::new(icc_profile, offset, length) {
                    Ok(given) => *file = Some(given),
                    Err((error, message)) => resource.post_error(error, message),
                }
            }
            Request::Create { image_description } => {
                let Some(given) = file.take() else {
                    data_init.init(image_description, FailedDescription);
                    resource.post_error(Error::IncompleteSet, "an ICC file is needed");
                    return;
                };
                let object = data_init.init(image_description, ProfileDescription::default());
                state
                    .protocols
                    .color_management
                    .read_profile(&state.mailbox, given, object);
            }
            _ => {}
        }
    }
}

/// The ICC file a program has given a creator.
#[derive(Debug, Default)]
pub(crate) struct IccDraft {
    /// The profile's file, once set.
    file: Mutex<Option<IccFile>>,
}

/// Where in a file a profile is.
#[derive(Debug)]
struct IccFile {
    /// The file.
    file: std::fs::File,
    /// Where the profile starts.
    offset: u64,
    /// How long the profile is.
    length: usize,
}

impl IccFile {
    /// The most a profile may be: the protocol's 32 MB.
    const MAXIMUM: u32 = 32 * 1024 * 1024;

    /// Returns the profile at `offset` of `fd`, `length` long, or the
    /// protocol error its place in the file is.
    fn new(
        fd: std::os::fd::OwnedFd,
        offset: u32,
        length: u32,
    ) -> Result<Self, (wp_image_description_creator_icc_v1::Error, &'static str)> {
        use wp_image_description_creator_icc_v1::Error;
        if length == 0 || length > Self::MAXIMUM {
            return Err((Error::BadSize, "a profile is 1 byte to 32 MB"));
        }
        let file = std::fs::File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|_unreadable| (Error::BadFd, "the file cannot be examined"))?;
        // A regular file is seekable; a pipe or socket is not.
        if !metadata.is_file() {
            return Err((Error::BadFd, "the file is not seekable"));
        }
        if u64::from(offset) + u64::from(length) > metadata.len() {
            return Err((Error::OutOfFile, "the profile is beyond the file's end"));
        }
        Ok(Self {
            file,
            offset: u64::from(offset),
            length: usize::try_from(length).unwrap_or(0),
        })
    }

    /// Reads the profile; the cause of failing otherwise.
    fn read(&self) -> Result<Vec<u8>, wp_image_description_v1::Cause> {
        use std::os::unix::fs::FileExt as _;
        let mut profile = vec![0; self.length];
        self.file
            .read_exact_at(&mut profile, self.offset)
            .map_err(|_unreadable| wp_image_description_v1::Cause::OperatingSystem)?;
        Ok(profile)
    }
}

/// An image description made from an ICC profile, not ready until the
/// profile is read.
#[derive(Debug, Default)]
pub(crate) struct ProfileDescription {
    /// What the profile describes, once it is read; never, if it cannot be.
    description: OnceLock<ImageDescription>,
}

impl ProfileDescription {
    /// Reads the profile in `file`; what it describes, or the cause and
    /// words of failing.
    fn read(
        file: &IccFile,
    ) -> Result<ImageDescription, (wp_image_description_v1::Cause, &'static str)> {
        let profile = file
            .read()
            .map_err(|cause| (cause, "the file is unreadable"))?;
        crate::color::describe_icc_profile(&profile)
            .map_err(|Unsupported(message)| (wp_image_description_v1::Cause::Unsupported, message))
    }

    /// Tells `object` the `outcome` of reading its profile, if the program
    /// still has it.
    fn settle(
        object: &WpImageDescriptionV1,
        outcome: Result<ImageDescription, (wp_image_description_v1::Cause, &'static str)>,
    ) {
        if !object.is_alive() {
            return;
        }
        match outcome {
            Ok(description) => {
                if let Some(data) = object.data::<Self>() {
                    // Each object's profile is read once, so nothing was set.
                    let _ = data.description.set(description);
                }
                tell_ready(object, description);
            }
            Err((cause, message)) => object.failed(cause, message.to_owned()),
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ProfileDescription> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        data: &ProfileDescription,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_image_description_v1::Request::GetInformation { information } = request {
            data_init.init(information, ());
            if data.description.get().is_some() {
                resource.post_error(
                    wp_image_description_v1::Error::NoInformation,
                    "a program's own description is not described back",
                );
            } else {
                resource.post_error(
                    wp_image_description_v1::Error::NotReady,
                    "the image description is not ready",
                );
            }
        }
    }
}

/// An image description that never became ready: it can only be destroyed.
#[derive(Debug)]
pub(crate) struct FailedDescription;

impl Dispatch<WpImageDescriptionV1, FailedDescription> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        _data: &FailedDescription,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(
            request,
            wp_image_description_v1::Request::GetInformation { .. }
        ) {
            resource.post_error(
                wp_image_description_v1::Error::NotReady,
                "the image description failed",
            );
        }
    }
}

impl Dispatch<WpImageDescriptionCreatorParamsV1, ParametricDraft> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &WpImageDescriptionCreatorParamsV1,
        request: wp_image_description_creator_params_v1::Request,
        data: &ParametricDraft,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let Ok(mut given) = data.given.lock() else {
            return;
        };
        let wp_image_description_creator_params_v1::Request::Create { image_description } = request
        else {
            if let Err((error, message)) = given.set(&request) {
                resource.post_error(error, message);
            }
            return;
        };
        if let Some(description) = given.description() {
            ready_description(data_init, image_description, description, false);
        } else {
            data_init.init(
                image_description,
                ImageDescriptionObject {
                    description: ImageDescription::SRGB,
                    is_informative: false,
                },
            );
            resource.post_error(
                wp_image_description_creator_params_v1::Error::IncompleteSet,
                "a transfer function and primaries are needed",
            );
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ImageDescriptionObject> for Compositor {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        data: &ImageDescriptionObject,
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_image_description_v1::Request::GetInformation { information } = request {
            let info_object = data_init.init(information, ());
            if data.is_informative {
                // `done` destroys the object, which the server cannot do
                // while still dispatching the request that made it.
                state
                    .protocols
                    .color_management
                    .undescribed
                    .push((info_object, data.description));
            } else {
                resource.post_error(
                    wp_image_description_v1::Error::NoInformation,
                    "a program's own description is not described back",
                );
            }
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, ()> for Compositor {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &WpImageDescriptionInfoV1,
        _request: <WpImageDescriptionInfoV1 as Resource>::Request,
        (): &(),
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        // It has no requests.
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use rstest::rstest;
    use wp_image_description_creator_icc_v1::Error;

    use super::*;

    /// A file of `size` bytes, as an owned descriptor.
    fn file_of(size: usize) -> std::os::fd::OwnedFd {
        let mut file = tempfile::tempfile().expect("the system's temporary directory takes files");
        file.write_all(&vec![7; size]).expect("the file is written");
        file.into()
    }

    #[test]
    fn a_profile_inside_the_file_is_read_from_its_offset() {
        let given = IccFile::new(file_of(100), 10, 50).expect("it is inside the file");
        assert_eq!(given.read().expect("it is read"), vec![7; 50]);
    }

    #[rstest]
    #[case::nothing(0, 0, Error::BadSize)]
    #[case::too_much(0, IccFile::MAXIMUM + 1, Error::BadSize)]
    #[case::past_the_end(60, 50, Error::OutOfFile)]
    fn a_profile_not_in_the_file_is_a_protocol_error(
        #[case] offset: u32,
        #[case] length: u32,
        #[case] expected: Error,
    ) {
        let error = IccFile::new(file_of(100), offset, length).expect_err("it is refused");
        assert_eq!(error.0, expected);
    }

    #[test]
    fn an_identity_is_sent_whole_in_halves_and_folded_never_to_none() {
        let identity = WireIdentity::from_number(0x0123_4567_89AB_CDEF);
        assert_eq!((identity.high, identity.low), (0x0123_4567, 0x89AB_CDEF));
        assert_eq!(identity.folded(), 0x0123_4567 ^ 0x89AB_CDEF);
        // Halves that are the same would fold to 0, which stands for none.
        assert_eq!(WireIdentity::from_number(0x7_0000_0007).folded(), 1);
    }

    #[test]
    fn a_pipe_is_not_seekable() {
        let (reader, _writer) = std::io::pipe().expect("the system has descriptors to spare");
        let error = IccFile::new(reader.into(), 0, 10).expect_err("it is refused");
        assert_eq!(error.0, Error::BadFd);
    }
}
