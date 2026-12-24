//! Driving an output in HDR10.
//!
//! Telling it the signal is BT.2020 color with PQ encoding (the connector's
//! `Colorspace` and `HDR_OUTPUT_METADATA`), so it shows the PQ values vaht
//! draws ([`crate::color`]) as the light they encode.
//!
//! An output can if its EDID says it takes PQ and BT.2020 RGB; how bright
//! it gets comes from the EDID too. Smithay sets neither property
//! (Smithay#982 plans HDR metadata after its color pipeline), so vaht
//! commits them itself, on the connector alone: the CRTC and planes keep
//! what Smithay set.

use libdisplay_info::cta::CTA;
use libdisplay_info::info::Info;
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{
    AtomicCommitFlags, Device as ControlDevice, connector, property,
};

/// What an output in HDR can show, from its EDID.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HdrCapability {
    /// The brightest it gets, in cd/m².
    pub(crate) peak: f64,
    /// The brightest a whole frame gets, on average, in cd/m².
    pub(crate) frame_average: f64,
    /// Its black, in cd/m².
    pub(crate) black: f64,
}

impl HdrCapability {
    /// What an output that gives no luminances is assumed to reach: a
    /// modest HDR output's.
    const ASSUMED_PEAK: f64 = 400.0;

    /// Returns what the output whose EDID is `edid` can show; none if it
    /// cannot.
    ///
    /// Its CTA extension says: an HDR static metadata block (whether it takes
    /// PQ, and how bright it gets) and a colorimetry block (whether it takes
    /// BT.2020 RGB).
    pub(crate) fn of_edid(edid: &Info) -> Option<Self> {
        let mut takes_pq = false;
        let mut takes_bt2020 = false;
        let mut luminances = [0.0; 3];
        let parsed = edid.edid()?;
        for extension in parsed.extensions() {
            let Some(cta) = CTA::from_extension(extension) else {
                continue;
            };
            for block in cta.data_blocks() {
                if let Some(metadata) = block.hdr_static_metadata() {
                    takes_pq |= metadata.eotfs.is_some_and(|eotfs| eotfs.pq);
                    luminances = [
                        metadata.desired_content_max_luminance,
                        metadata.desired_content_max_frame_avg_luminance,
                        metadata.desired_content_min_luminance,
                    ]
                    .map(Option::unwrap_or_default);
                }
                if let Some(colorimetry) = block.colorimetry() {
                    takes_bt2020 |= colorimetry.bt2020_rgb;
                }
            }
        }
        Self::of(takes_pq && takes_bt2020, luminances)
    }

    /// Returns what an output whose EDID says `takes_hdr10` (PQ in BT.2020 RGB)
    /// can show; none if it cannot.
    ///
    /// The desired peak, frame average and black luminances come with it (0
    /// when it gives none).
    pub(crate) fn of(takes_hdr10: bool, [peak, frame_average, black]: [f32; 3]) -> Option<Self> {
        let known = |value: f32| (value > 0.0).then_some(f64::from(value));
        let peak = known(peak).unwrap_or(Self::ASSUMED_PEAK);
        takes_hdr10.then_some(Self {
            peak,
            frame_average: known(frame_average).unwrap_or(peak),
            black: known(black).unwrap_or(0.0),
        })
    }

    /// Returns the HDR10 static metadata for an output of this capability
    /// reaching `peak`.
    ///
    /// It is the kernel's `struct hdr_output_metadata`, its infoframe type 1
    /// (CTA-861-G), little-endian.
    fn metadata(&self, peak: f64) -> [u8; 32] {
        /// The infoframe's EOTF: SMPTE ST 2084, PQ.
        const PQ: u8 = 2;
        /// BT.2020's primaries, red, green, blue, then white, in the
        /// infoframe's units of 0.00002.
        const BT2020: [(u16, u16); 4] =
            [(35400, 14600), (8500, 39850), (6550, 2300), (15635, 16450)];
        let whole = |value: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped into u16's range first"
            )]
            let value = value.round().clamp(0.0, f64::from(u16::MAX)) as u16;
            value
        };
        let mut bytes = [0; 32];
        // metadata_type 0, a u32, then the infoframe.
        bytes[4] = PQ;
        bytes[5] = 0;
        let mut words: Vec<u16> = BT2020.iter().flat_map(|&(x, y)| [x, y]).collect();
        words.extend([
            whole(peak),
            whole(self.black * 10_000.0),
            whole(peak),
            whole(self.frame_average.min(peak)),
        ]);
        for (index, word) in words.iter().enumerate() {
            let at = 6 + index * 2;
            bytes[at..at + 2].copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

/// Why an output could not be put into or out of HDR.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HdrError {
    /// The connector lacks a property HDR needs.
    #[error("the connector has no {0} property")]
    Missing(&'static str),
    /// The connector's `Colorspace` has no BT.2020 RGB.
    #[error("the connector cannot signal BT.2020 RGB")]
    NoBt2020,
    /// The kernel refused.
    #[error("the kernel refused: {0}")]
    Refused(#[from] std::io::Error),
}

/// Puts the output on `connector` of `device` into HDR10, or out of it with
/// none.
///
/// It reaches `peak` cd/m² as `capability` describes it.
///
/// # Errors
///
/// Returns why not: the connector cannot, or the kernel refused (a frame
/// on its way, say: asking again later can work).
pub(crate) fn signal(
    device: &impl ControlDevice,
    connector: connector::Handle,
    hdr: Option<(&HdrCapability, f64)>,
) -> Result<(), HdrError> {
    let properties = device.get_properties(connector)?;
    let mut colorspace = None;
    let mut metadata = None;
    for (&handle, _) in properties.iter() {
        let property = device.get_property(handle)?;
        match property.name().to_bytes() {
            b"Colorspace" => colorspace = Some((handle, property)),
            b"HDR_OUTPUT_METADATA" => metadata = Some(handle),
            _ => {}
        }
    }
    let (colorspace, colorspace_info) = colorspace.ok_or(HdrError::Missing("Colorspace"))?;
    let metadata = metadata.ok_or(HdrError::Missing("HDR_OUTPUT_METADATA"))?;
    let property::ValueType::Enum(values) = colorspace_info.value_type() else {
        return Err(HdrError::Missing("Colorspace"));
    };
    let wanted_name: &[u8] = if hdr.is_some() {
        b"BT2020_RGB"
    } else {
        b"Default"
    };
    let (raw_values, enums) = values.values();
    let space = raw_values
        .iter()
        .zip(enums)
        .find(|(_, value)| value.name().to_bytes() == wanted_name)
        .map(|(raw, _)| *raw)
        .ok_or(HdrError::NoBt2020)?;
    let blob = match hdr {
        Some((capability, peak)) => {
            let blob = device.create_property_blob(&capability.metadata(peak))?;
            if let property::Value::Blob(id) = blob {
                id
            } else {
                0
            }
        }
        None => 0,
    };
    let mut request = AtomicModeReq::new();
    request.add_raw_property(connector.into(), colorspace, space);
    request.add_raw_property(connector.into(), metadata, blob);
    let committed = device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request);
    if blob != 0 {
        // The connector holds its own reference now, or never took one.
        let _ = device.destroy_property_blob(blob);
    }
    committed?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the little-endian u16 at byte `at` of `bytes`.
    fn word(bytes: &[u8; 32], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    #[test]
    fn the_metadata_is_the_kernels_layout() {
        let capability = HdrCapability {
            peak: 496.7,
            frame_average: 300.0,
            black: 0.05,
        };
        let bytes = capability.metadata(496.7);
        assert_eq!(&bytes[..4], &[0; 4], "metadata type 0");
        assert_eq!(bytes[4], 2, "PQ");
        assert_eq!(bytes[5], 0, "static metadata type 1's own type 0");
        assert_eq!((word(&bytes, 6), word(&bytes, 8)), (35400, 14600), "red");
        assert_eq!(
            (word(&bytes, 18), word(&bytes, 20)),
            (15635, 16450),
            "white"
        );
        assert_eq!(word(&bytes, 22), 497, "peak, cd/m²");
        assert_eq!(word(&bytes, 24), 500, "black, 0.0001 cd/m²");
        assert_eq!(word(&bytes, 26), 497, "max CLL");
        assert_eq!(word(&bytes, 28), 300, "max FALL");
        assert_eq!(&bytes[30..], &[0; 2], "padding");
    }

    /// The CTA colorimetry block saying the output takes BT.2020 RGB.
    const BT2020_RGB: [u8; 4] = [0xe3, 0x05, 0x80, 0x00];

    /// The CTA HDR static metadata block saying the output takes PQ, with a
    /// desired peak and frame average of 400 cd/m² (50 × 2^(96 / 32)) and no
    /// black given.
    const PQ_AT_400: [u8; 7] = [0xe6, 0x06, 0x05, 0x01, 96, 96, 0];

    /// Sets the last byte of `block` so that its bytes add up to 0 (mod 256).
    fn sum_to_zero(block: &mut [u8; 128]) {
        let sum = block[..127]
            .iter()
            .fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
        block[127] = 0_u8.wrapping_sub(sum);
    }

    /// Returns an EDID 1.4 of a 1920x1080 output with a CTA extension of
    /// `data_blocks`, or no extension if `data_blocks` is None.
    fn edid(data_blocks: Option<&[&[u8]]>) -> Info {
        let mut base = [0_u8; 128];
        base[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        base[8..10].copy_from_slice(&[0x59, 0xa1]); // the maker "VAH"
        base[17] = 34; // made in 2024
        base[18..20].copy_from_slice(&[1, 4]);
        base[20] = 0xa5; // digital, 8 bits a color, DisplayPort
        base[21..23].copy_from_slice(&[53, 30]); // 53 × 30 centimeters
        base[23] = 120; // gamma 2.2
        base[24] = 0x0a; // RGB, sRGB by default, its first timing preferred
        base[38..54].fill(0x01); // no standard timings
        // 1920x1080 at 60 Hz, the preferred timing.
        base[54..72].copy_from_slice(&[
            0x02, 0x3a, 0x80, 0x18, 0x71, 0x38, 0x2d, 0x40, 0x58, 0x2c, 0x45, 0x00, 0x0f, 0x28,
            0x21, 0x00, 0x00, 0x1e,
        ]);
        for descriptor in [72, 90, 108] {
            base[descriptor + 3] = 0x10; // a dummy descriptor
        }
        let mut bytes = Vec::new();
        if let Some(data_blocks) = data_blocks {
            base[126] = 1;
            let mut cta = [0_u8; 128];
            cta[..2].copy_from_slice(&[0x02, 0x03]);
            let mut at = 4;
            for block in data_blocks {
                cta[at..at + block.len()].copy_from_slice(block);
                at += block.len();
            }
            cta[2] = u8::try_from(at).expect("the blocks fit in the extension");
            sum_to_zero(&mut base);
            sum_to_zero(&mut cta);
            bytes.extend(base);
            bytes.extend(cta);
        } else {
            sum_to_zero(&mut base);
            bytes.extend(base);
        }
        Info::parse_edid(&bytes).expect("the EDID parses")
    }

    #[test]
    fn an_output_taking_pq_and_bt2020_rgb_can_show_hdr_as_bright_as_its_edid_says() {
        let capability = HdrCapability::of_edid(&edid(Some(&[&BT2020_RGB, &PQ_AT_400])))
            .expect("it takes HDR10");
        assert!((capability.peak - 400.0).abs() < 0.01, "{capability:?}");
        assert!(
            (capability.frame_average - 400.0).abs() < 0.01,
            "{capability:?}"
        );
        assert!(capability.black.abs() < f64::EPSILON, "{capability:?}");
    }

    #[test]
    fn an_output_taking_pq_without_bt2020_rgb_cannot_show_hdr() {
        assert_eq!(HdrCapability::of_edid(&edid(Some(&[&PQ_AT_400]))), None);
    }

    #[test]
    fn an_output_taking_bt2020_rgb_without_pq_cannot_show_hdr() {
        assert_eq!(HdrCapability::of_edid(&edid(Some(&[&BT2020_RGB]))), None);
    }

    #[test]
    fn an_output_without_a_cta_extension_cannot_show_hdr() {
        assert_eq!(HdrCapability::of_edid(&edid(None)), None);
    }
}
