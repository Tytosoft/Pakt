//! One-time codes per RFC 6238 (TOTP, SHA-1, 6 digits, 30 seconds) for authenticator apps.
//! A code is valid once: the last used time step is stored.

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use qrcode::{Color, EcLevel, QrCode};
use sha1::Sha1;

use crate::crypto;

pub const ISSUER: &str = "Pakt";
const PERIOD: u64 = 30;

pub fn new_secret() -> [u8; 20] {
    crypto::random_bytes()
}

pub fn code_at(secret: &[u8], step: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = (hash[19] & 0x0f) as usize;
    let binary = (u32::from(hash[offset]) & 0x7f) << 24
        | u32::from(hash[offset + 1]) << 16
        | u32::from(hash[offset + 2]) << 8
        | u32::from(hash[offset + 3]);
    binary % 1_000_000
}

/// Checks a code with a tolerance of ±1 time step. Returns the step used
/// if it is newer than `last_step`.
pub fn verify(secret: &[u8], code: &str, unix_now: u64, last_step: i64) -> Option<i64> {
    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let current = unix_now / PERIOD;
    let mut found = None;
    for step in [current.saturating_sub(1), current, current + 1] {
        let expected = format!("{:06}", code_at(secret, step));
        if crypto::constant_time_eq(&expected, &digits) && step as i64 > last_step {
            found = Some(step as i64);
        }
    }
    found
}

/// Secret in Base32, in groups of four for typing.
pub fn grouped(secret: &[u8]) -> String {
    let encoded = BASE32_NOPAD.encode(secret);
    encoded.as_bytes().chunks(4).map(|chunk| String::from_utf8_lossy(chunk).into_owned()).collect::<Vec<_>>().join(" ")
}

pub fn provisioning_uri(secret: &[u8], account: &str) -> String {
    let label: String = format!("{ISSUER}:{account}")
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b':' => (byte as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect();
    format!(
        "otpauth://totp/{label}?secret={}&issuer={ISSUER}&algorithm=SHA1&digits=6&period=30",
        BASE32_NOPAD.encode(secret)
    )
}

/// QR code as rows of '1' and '0'. The UI draws an SVG from it without innerHTML.
pub fn qr_rows(data: &str) -> Vec<String> {
    let Ok(code) = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M) else {
        return Vec::new();
    };
    let width = code.width();
    let colors = code.to_colors();
    (0..width)
        .map(|y| (0..width).map(|x| if colors[y * width + x] == Color::Dark { '1' } else { '0' }).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_SECRET: &[u8] = b"12345678901234567890";

    #[test]
    fn rfc6238_vectors() {
        // RFC 6238, appendix B (SHA-1), truncated to 6 digits.
        assert_eq!(code_at(RFC_SECRET, 59 / 30), 287_082);
        assert_eq!(code_at(RFC_SECRET, 1_111_111_109 / 30), 81_804);
        assert_eq!(code_at(RFC_SECRET, 1_234_567_890 / 30), 5_924);
    }

    #[test]
    fn accepts_neighbour_steps_once() {
        let now = 1_234_567_890;
        let code = format!("{:06}", code_at(RFC_SECRET, now / 30));
        let step = verify(RFC_SECRET, &code, now, 0).expect("valid code");
        assert_eq!(verify(RFC_SECRET, &code, now, step), None, "the same code is valid only once");
        let previous = format!("{:06}", code_at(RFC_SECRET, now / 30 - 1));
        assert!(verify(RFC_SECRET, &previous, now, 0).is_some());
        let old = format!("{:06}", code_at(RFC_SECRET, now / 30 - 3));
        assert_eq!(verify(RFC_SECRET, &old, now, 0), None);
    }

    #[test]
    fn rejects_malformed_codes() {
        assert_eq!(verify(RFC_SECRET, "12345", 0, 0), None);
        assert_eq!(verify(RFC_SECRET, "abcdef", 0, 0), None);
    }

    #[test]
    fn uri_and_qr() {
        let uri = provisioning_uri(RFC_SECRET, "anna becker");
        assert!(uri.starts_with("otpauth://totp/Pakt:anna%20becker?secret="));
        let rows = qr_rows(&uri);
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|row| row.len() == rows.len()));
    }
}
