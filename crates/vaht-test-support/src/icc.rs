//! ICC profiles for tests.

/// The size of an ICC profile's header.
const HEADER_SIZE: usize = 128;

/// Returns an ICC profile of RGB `colorants` and a power tone curve `gamma`.
///
/// The colorants are XYZ, adapted to D50; the curve is one entry of the
/// profile's `curv` tag.
///
/// # Panics
///
/// Panics if a number does not fit the profile's fields.
#[must_use]
pub fn matrix_profile(colorants: [[f64; 3]; 3], gamma: f64) -> Vec<u8> {
    let fixed = |value: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "colorants are small numbers; a curve's exponent is 1 to 3"
        )]
        let number = (value * 65_536.0).round() as i32;
        number.to_be_bytes()
    };
    let colorant = |xyz: [f64; 3]| {
        let mut bytes = b"XYZ \0\0\0\0".to_vec();
        for value in xyz {
            bytes.extend(fixed(value));
        }
        bytes
    };
    let curve = || {
        let mut bytes = b"curv\0\0\0\0".to_vec();
        bytes.extend(1_u32.to_be_bytes());
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an exponent of 1 to 3 in 8.8 fixed point fits 16 bits"
        )]
        let entry = (gamma * 256.0).round() as u16;
        bytes.extend(entry.to_be_bytes());
        // Tags are padded to four bytes.
        bytes.extend([0, 0]);
        bytes
    };
    let tags: [(&[u8; 4], Vec<u8>); 6] = [
        (b"rXYZ", colorant(colorants[0])),
        (b"gXYZ", colorant(colorants[1])),
        (b"bXYZ", colorant(colorants[2])),
        (b"rTRC", curve()),
        (b"gTRC", curve()),
        (b"bTRC", curve()),
    ];
    let mut profile = vec![0; HEADER_SIZE];
    profile[12..16].copy_from_slice(b"mntr");
    profile[16..20].copy_from_slice(b"RGB ");
    profile[20..24].copy_from_slice(b"XYZ ");
    profile[36..40].copy_from_slice(b"acsp");
    profile.extend(6_u32.to_be_bytes());
    let mut offset = HEADER_SIZE + 4 + tags.len() * 12;
    let mut data: Vec<u8> = Vec::new();
    for (name, bytes) in &tags {
        profile.extend(*name);
        profile.extend(
            u32::try_from(offset)
                .expect("the test's numbers fit the type")
                .to_be_bytes(),
        );
        profile.extend(
            u32::try_from(bytes.len())
                .expect("a small tag")
                .to_be_bytes(),
        );
        offset += bytes.len();
        data.extend(bytes);
    }
    profile.extend(data);
    let size = u32::try_from(profile.len()).expect("the test's numbers fit the type");
    profile[0..4].copy_from_slice(&size.to_be_bytes());
    profile
}

/// sRGB's colorants, as ICC profiles state them (adapted to D50).
pub const SRGB_COLORANTS: [[f64; 3]; 3] = [
    [0.436_07, 0.222_49, 0.013_92],
    [0.385_15, 0.716_87, 0.097_08],
    [0.143_07, 0.060_61, 0.714_10],
];
