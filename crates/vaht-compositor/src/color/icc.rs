//! ICC profiles (`icc_v2_v4`): what a program says its pixels mean with a
//! profile file, read into an [`ImageDescription`].
//!
//! vaht reads the profiles a program is likely to send: RGB profiles of a
//! matrix and curves (sRGB, Display P3, Adobe RGB, and the profiles of most
//! monitors and cameras), version 2 or 4. Their colorants give the primaries
//! and their tone curves the transfer function. A profile of lookup tables
//! (`A2B0`), a profile whose three curves differ, or one whose curve is none
//! of vaht's transfer functions is not read, and the program is told so.
//!
//! The colorants of an ICC profile are adapted to its connection space's
//! white, D50. They are taken with that white as their own, so the
//! conversion adapts them to the output's white as it adapts any other
//! description's.

use super::{Chromaticity, ImageDescription, Luminances, Primaries, TransferFunction};

/// Why a profile is not read: for the program, in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unsupported(pub(crate) &'static str);

/// The most a curve differs from a transfer function it is taken for, in
/// linear light (1 is the peak).
const CURVE_TOLERANCE: f64 = 0.01;

/// How many points a curve is compared at.
const CURVE_SAMPLES: u32 = 256;

/// The size of a profile's header.
const HEADER_SIZE: usize = 128;

/// Returns the image description the ICC profile `profile` stands for.
///
/// # Errors
///
/// Fails if the profile is not one of RGB colorants and curves, or its
/// curves are none vaht has a transfer function for.
pub(crate) fn describe(profile: &[u8]) -> Result<ImageDescription, Unsupported> {
    if profile.len() < HEADER_SIZE || profile.get(36..40) != Some(b"acsp") {
        return Err(Unsupported("not an ICC profile"));
    }
    if profile.get(16..20) != Some(b"RGB ") {
        return Err(Unsupported("not a profile of RGB"));
    }
    if matches!(profile.get(12..16), Some(b"link" | b"abst" | b"nmcl")) {
        return Err(Unsupported("not a profile of one device"));
    }
    let colorants = [*b"rXYZ", *b"gXYZ", *b"bXYZ"].map(|name| colorant(profile, name));
    let [Some(red), Some(green), Some(blue)] = colorants else {
        return Err(Unsupported("the profile has no matrix of colorants"));
    };
    let curves = [*b"rTRC", *b"gTRC", *b"bTRC"].map(|name| curve(profile, name));
    let [Some(red_curve), Some(green_curve), Some(blue_curve)] = curves else {
        return Err(Unsupported("the profile has no tone curves"));
    };
    if differs(&red_curve, &green_curve) || differs(&red_curve, &blue_curve) {
        return Err(Unsupported("the profile's tone curves differ"));
    }
    let transfer = transfer_of(&red_curve)
        .ok_or(Unsupported("the profile's tone curve is none vaht knows"))?;
    let white = [
        red[0] + green[0] + blue[0],
        red[1] + green[1] + blue[1],
        red[2] + green[2] + blue[2],
    ];
    let primaries = Primaries {
        red: chromaticity(red).ok_or(Unsupported("a colorant has no light"))?,
        green: chromaticity(green).ok_or(Unsupported("a colorant has no light"))?,
        blue: chromaticity(blue).ok_or(Unsupported("a colorant has no light"))?,
        white: chromaticity(white).ok_or(Unsupported("the white has no light"))?,
    };
    Ok(ImageDescription {
        primaries,
        transfer,
        luminances: Luminances::SDR,
        target_peak: None,
    })
}

/// Returns the chromaticity of the XYZ color `xyz`, or none if it has no
/// light.
fn chromaticity(xyz: [f64; 3]) -> Option<Chromaticity> {
    let sum = xyz[0] + xyz[1] + xyz[2];
    (sum > 0.0 && xyz[1] > 0.0).then(|| Chromaticity::new(xyz[0] / sum, xyz[1] / sum))
}

/// Returns the bytes of the profile's tag `name`.
fn tag(profile: &[u8], name: [u8; 4]) -> Option<&[u8]> {
    let count = usize::try_from(read_u32(profile, HEADER_SIZE)?).ok()?;
    (0..count.min(profile.len() / 12)).find_map(|index| {
        let entry = HEADER_SIZE + 4 + index * 12;
        if profile.get(entry..entry + 4)? != name.as_slice() {
            return None;
        }
        let offset = usize::try_from(read_u32(profile, entry + 4)?).ok()?;
        let size = usize::try_from(read_u32(profile, entry + 8)?).ok()?;
        profile.get(offset..offset.checked_add(size)?)
    })
}

/// Reads the big-endian `u32` at `offset`.
fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let field: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(field))
}

/// Reads the big-endian `u16` at `offset`.
fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let field: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(field))
}

/// Reads the signed 15.16 fixed point number at `offset`.
fn read_fixed(bytes: &[u8], offset: usize) -> Option<f64> {
    let field: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(f64::from(i32::from_be_bytes(field)) / 65_536.0)
}

/// Returns the XYZ of the colorant tag `name`.
fn colorant(profile: &[u8], name: [u8; 4]) -> Option<[f64; 3]> {
    let data = tag(profile, name)?;
    if data.get(0..4)? != b"XYZ " {
        return None;
    }
    Some([
        read_fixed(data, 8)?,
        read_fixed(data, 12)?,
        read_fixed(data, 16)?,
    ])
}

/// A tone curve: encoded value to linear light.
#[derive(Debug, Clone, PartialEq)]
enum Curve {
    /// A table of evenly spaced points; none is the identity.
    Table(Vec<f64>),
    /// A parametric curve, by its function type and parameters.
    ///
    /// They are `g, a, b, c, d, e, f`, as many as the type has.
    Parametric(u16, [f64; 7]),
}

/// Returns the tone curve of the tag `name`.
fn curve(profile: &[u8], name: [u8; 4]) -> Option<Curve> {
    let data = tag(profile, name)?;
    match data.get(0..4)? {
        b"curv" => {
            let count = usize::try_from(read_u32(data, 8)?).ok()?;
            match count {
                0 => Some(Curve::Table(Vec::new())),
                // One entry is a power, in 8.8 fixed point.
                1 => Some(Curve::Parametric(
                    0,
                    [
                        f64::from(read_u16(data, 12)?) / 256.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    ],
                )),
                _ => (0..count)
                    .map(|index| {
                        read_u16(data, 12 + index * 2).map(|value| f64::from(value) / 65_535.0)
                    })
                    .collect::<Option<Vec<_>>>()
                    .map(Curve::Table),
            }
        }
        b"para" => {
            let kind = read_u16(data, 8)?;
            let count = match kind {
                0 => 1,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => return None,
            };
            let mut parameters = [0.0; 7];
            for (index, parameter) in parameters.iter_mut().enumerate().take(count) {
                *parameter = read_fixed(data, 12 + index * 4)?;
            }
            Some(Curve::Parametric(kind, parameters))
        }
        _ => None,
    }
}

impl Curve {
    /// Returns the linear light of the `encoded` value, 0 to 1.
    fn at(&self, encoded: f64) -> f64 {
        match self {
            Self::Table(points) if points.is_empty() => encoded,
            Self::Table(points) => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a table has far fewer than 2^52 points"
                )]
                let position = encoded.clamp(0.0, 1.0) * (points.len() - 1) as f64;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the position is between 0 and the table's length"
                )]
                let below = position.floor() as usize;
                let above = (below + 1).min(points.len() - 1);
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a table has far fewer than 2^52 points"
                )]
                let share = position - below as f64;
                points[below] + (points[above] - points[below]) * share
            }
            Self::Parametric(kind, parameters) => {
                let [gamma, scale, offset, linear_slope, knee, shift, intercept] = *parameters;
                let power = |base: f64| base.max(0.0).powf(gamma);
                let curved = power(scale * encoded + offset);
                match kind {
                    0 => power(encoded),
                    1 if encoded >= -offset / scale => curved,
                    1 => 0.0,
                    2 if encoded >= -offset / scale => curved + linear_slope,
                    2 => linear_slope,
                    3 if encoded >= knee => curved,
                    3 => linear_slope * encoded,
                    _ if encoded >= knee => curved + shift,
                    _ => linear_slope * encoded + intercept,
                }
            }
        }
    }

    /// Returns the curve's linear light at evenly spaced encoded values.
    fn samples(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        (0..=CURVE_SAMPLES).map(|step| {
            let encoded = f64::from(step) / f64::from(CURVE_SAMPLES);
            (encoded, self.at(encoded))
        })
    }
}

/// Returns whether two curves differ by more than a transfer function is
/// taken for another by.
fn differs(first: &Curve, second: &Curve) -> bool {
    first
        .samples()
        .any(|(encoded, value)| (value - second.at(encoded)).abs() > CURVE_TOLERANCE)
}

/// Returns the transfer function `curve` is, if it is one within
/// [`CURVE_TOLERANCE`].
fn transfer_of(curve: &Curve) -> Option<TransferFunction> {
    let worst = |transfer: TransferFunction| {
        curve
            .samples()
            .map(|(encoded, value)| (value - transfer.decode(encoded)).abs())
            .fold(0.0, f64::max)
    };
    // The exponent that takes the middle of the curve to where it is.
    let mut exponents: Vec<f64> = curve
        .samples()
        .filter(|(encoded, value)| *encoded >= 0.1 && *encoded < 1.0 && *value > 0.0)
        .map(|(encoded, value)| value.ln() / encoded.ln())
        .collect();
    exponents.sort_by(f64::total_cmp);
    let power = exponents
        .get(exponents.len() / 2)
        .map(|exponent| TransferFunction::Power(*exponent));
    [
        Some(TransferFunction::Srgb),
        Some(TransferFunction::Linear),
        power,
    ]
    .into_iter()
    .flatten()
    .map(|transfer| (worst(transfer), transfer))
    .filter(|(error, _)| *error <= CURVE_TOLERANCE)
    .min_by(|(first, _), (second, _)| first.total_cmp(second))
    .map(|(_, transfer)| transfer)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::color::Conversion;

    /// Asserts `actual` is within `tolerance` of `expected`.
    fn assert_near(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not {expected} (± {tolerance})"
        );
    }

    /// sRGB's colorants as ICC profiles state them, adapted to D50.
    const SRGB_COLORANTS: [[f64; 3]; 3] = [
        [0.436_07, 0.222_49, 0.013_92],
        [0.385_15, 0.716_87, 0.097_08],
        [0.143_07, 0.060_61, 0.714_10],
    ];

    /// Display P3's colorants, adapted to D50.
    const P3_COLORANTS: [[f64; 3]; 3] = [
        [0.515_12, 0.241_23, -0.001_05],
        [0.292_00, 0.692_23, 0.041_87],
        [0.157_10, 0.066_54, 0.784_07],
    ];

    /// `value` as a signed 15.16 fixed point number.
    fn fixed(value: f64) -> [u8; 4] {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the numbers of a test profile are small"
        )]
        let number = (value * 65_536.0).round() as i32;
        number.to_be_bytes()
    }

    /// `value`, rounded, as an unsigned 16 bit number.
    fn word(value: f64) -> [u8; 2] {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a test profile's table is between 0 and 65 535"
        )]
        let number = value.round() as u16;
        number.to_be_bytes()
    }

    /// The bytes of a tone curve tag.
    fn curve_tag(curve: &Curve) -> Vec<u8> {
        let mut bytes = Vec::new();
        match curve {
            Curve::Table(points) => {
                bytes.extend(b"curv\0\0\0\0");
                bytes.extend(u32::try_from(points.len()).unwrap().to_be_bytes());
                for point in points {
                    bytes.extend(word(point * 65_535.0));
                }
            }
            Curve::Parametric(kind, parameters) => {
                bytes.extend(b"para");
                bytes.extend(0_u32.to_be_bytes());
                bytes.extend(kind.to_be_bytes());
                bytes.extend(0_u16.to_be_bytes());
                for parameter in parameters.iter().take(match kind {
                    0 => 1,
                    1 => 3,
                    2 => 4,
                    3 => 5,
                    _ => 7,
                }) {
                    bytes.extend(fixed(*parameter));
                }
            }
        }
        bytes
    }

    /// A profile of `colorants` and one `curve` for each channel.
    fn profile(colorants: [[f64; 3]; 3], curve: &Curve) -> Vec<u8> {
        profile_of_curves(colorants, [curve, curve, curve])
    }

    /// A profile of `colorants` and the `curves` of its red, green and blue.
    fn profile_of_curves(colorants: [[f64; 3]; 3], curves: [&Curve; 3]) -> Vec<u8> {
        let xyz = |color: [f64; 3]| {
            let mut bytes = b"XYZ \0\0\0\0".to_vec();
            for value in color {
                bytes.extend(fixed(value));
            }
            bytes
        };
        let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"rXYZ", xyz(colorants[0])),
            (b"gXYZ", xyz(colorants[1])),
            (b"bXYZ", xyz(colorants[2])),
            (b"rTRC", curve_tag(curves[0])),
            (b"gTRC", curve_tag(curves[1])),
            (b"bTRC", curve_tag(curves[2])),
        ];
        let mut bytes = vec![0; HEADER_SIZE];
        bytes[12..16].copy_from_slice(b"mntr");
        bytes[16..20].copy_from_slice(b"RGB ");
        bytes[20..24].copy_from_slice(b"XYZ ");
        bytes[36..40].copy_from_slice(b"acsp");
        bytes.extend(u32::try_from(tags.len()).unwrap().to_be_bytes());
        let mut offset = HEADER_SIZE + 4 + tags.len() * 12;
        let mut data: Vec<u8> = Vec::new();
        for (name, tag_bytes) in &tags {
            bytes.extend(*name);
            bytes.extend(u32::try_from(offset).unwrap().to_be_bytes());
            bytes.extend(u32::try_from(tag_bytes.len()).unwrap().to_be_bytes());
            offset += tag_bytes.len();
            data.extend(tag_bytes);
        }
        bytes.extend(data);
        let size = u32::try_from(bytes.len()).unwrap();
        bytes[0..4].copy_from_slice(&size.to_be_bytes());
        bytes
    }

    /// sRGB's curve as ICC's parametric type 3 states it.
    fn srgb_curve() -> Curve {
        Curve::Parametric(
            3,
            [
                2.4,
                1.0 / 1.055,
                0.055 / 1.055,
                1.0 / 12.92,
                0.040_45,
                0.0,
                0.0,
            ],
        )
    }

    /// A table of 1024 points of `transfer`.
    fn table_of(transfer: TransferFunction) -> Curve {
        Curve::Table(
            (0..1024)
                .map(|step| transfer.decode(f64::from(step) / 1023.0))
                .collect(),
        )
    }

    #[test]
    fn an_srgb_profile_is_srgb_and_converts_to_it_unchanged() {
        let description = describe(&profile(SRGB_COLORANTS, &srgb_curve())).unwrap();
        assert_eq!(description.transfer, TransferFunction::Srgb);
        let converted = Conversion::new(description, ImageDescription::SRGB).apply([0.2, 0.5, 0.8]);
        for (value, expected) in converted.iter().zip([0.2, 0.5, 0.8]) {
            assert_near(*value, expected, 2e-3);
        }
    }

    #[rstest]
    #[case::table(table_of(TransferFunction::Srgb))]
    #[case::parametric(srgb_curve())]
    fn the_curves_of_srgb_are_found_however_they_are_written(#[case] curve: Curve) {
        let description = describe(&profile(SRGB_COLORANTS, &curve)).unwrap();
        assert_eq!(description.transfer, TransferFunction::Srgb);
    }

    #[test]
    fn a_gamma_in_one_entry_is_a_power() {
        // Adobe RGB's 563/256.
        let gamma = Curve::Parametric(0, [563.0 / 256.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let description = describe(&profile(SRGB_COLORANTS, &gamma)).unwrap();
        let TransferFunction::Power(exponent) = description.transfer else {
            panic!("{:?}", description.transfer);
        };
        assert_near(exponent, 563.0 / 256.0, 1e-3);
    }

    #[test]
    fn a_table_of_gamma_2_2_is_a_power_of_2_2() {
        let description = describe(&profile(
            SRGB_COLORANTS,
            &table_of(TransferFunction::Power(2.2)),
        ))
        .unwrap();
        let TransferFunction::Power(exponent) = description.transfer else {
            panic!("{:?}", description.transfer);
        };
        assert_near(exponent, 2.2, 1e-2);
    }

    #[test]
    fn a_table_with_none_is_linear() {
        let description = describe(&profile(SRGB_COLORANTS, &Curve::Table(Vec::new()))).unwrap();
        assert_eq!(description.transfer, TransferFunction::Linear);
    }

    #[test]
    fn display_p3_keeps_its_wider_gamut() {
        let description = describe(&profile(P3_COLORANTS, &srgb_curve())).unwrap();
        // Saturated P3 red is outside sRGB: past fully red there.
        let converted = Conversion::new(description, ImageDescription::SRGB).apply([1.0, 0.0, 0.0]);
        assert!(converted[0] > 1.05, "{converted:?}");
    }

    #[test]
    fn a_curve_that_is_not_a_transfer_function_is_refused() {
        // A step: nothing smooth fits it.
        let step = Curve::Table(vec![0.0, 0.0, 1.0, 1.0]);
        assert_eq!(
            describe(&profile(SRGB_COLORANTS, &step)),
            Err(Unsupported("the profile's tone curve is none vaht knows"))
        );
    }

    #[test]
    fn a_profile_of_curves_that_differ_is_refused() {
        let (srgb, gamma) = (srgb_curve(), table_of(TransferFunction::Power(1.5)));
        let bytes = profile_of_curves(SRGB_COLORANTS, [&srgb, &srgb, &gamma]);
        assert_eq!(
            describe(&bytes),
            Err(Unsupported("the profile's tone curves differ"))
        );
    }

    #[rstest]
    #[case::empty(Vec::new())]
    #[case::short(vec![0; 64])]
    #[case::garbage(vec![0x55; 400])]
    fn bytes_that_are_no_profile_are_refused(#[case] bytes: Vec<u8>) {
        assert_eq!(describe(&bytes), Err(Unsupported("not an ICC profile")));
    }

    #[test]
    fn a_profile_of_another_color_space_is_refused() {
        let mut bytes = profile(SRGB_COLORANTS, &srgb_curve());
        bytes[16..20].copy_from_slice(b"GRAY");
        assert_eq!(describe(&bytes), Err(Unsupported("not a profile of RGB")));
    }

    #[test]
    fn a_profile_cut_short_is_refused_not_a_crash() {
        let bytes = profile(SRGB_COLORANTS, &srgb_curve());
        for length in HEADER_SIZE..bytes.len() {
            assert!(describe(&bytes[..length]).is_err(), "{length}");
        }
    }
}
