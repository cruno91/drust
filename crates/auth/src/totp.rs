//! One-time codes from an authenticator app (RFC 6238).

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

/// Seconds that one code works for.
const STEP: u64 = 30;
/// How many steps either side of now are accepted, for clocks that differ.
const SKEW: i64 = 1;
const DIGITS: u32 = 6;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// A new random secret of 20 bytes, as authenticator apps expect.
pub fn new_secret() -> Vec<u8> {
    let [a, b, c] = rand::random::<[u64; 3]>();
    let mut secret = Vec::with_capacity(24);
    for part in [a, b, c] {
        secret.extend_from_slice(&part.to_le_bytes());
    }
    secret.truncate(20);
    secret
}

/// The secret as authenticator apps show it: base32 without padding.
pub fn encode_secret(secret: &[u8]) -> String {
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in secret {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

/// The time step that `unix_seconds` falls in.
pub fn step_at(unix_seconds: u64) -> u64 {
    unix_seconds / STEP
}

/// The code for one time step.
pub fn code(secret: &[u8], step: u64) -> String {
    // HMAC accepts keys of any length, so this does not fail; an empty code
    // never matches anything.
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(secret) else {
        return String::new();
    };
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[hash.len() - 1] & 0x0f);
    let value = u32::from_be_bytes([
        hash[offset] & 0x7f,
        hash[offset + 1],
        hash[offset + 2],
        hash[offset + 3],
    ]);
    format!(
        "{:0width$}",
        value % 10u32.pow(DIGITS),
        width = DIGITS as usize
    )
}

/// The step that `entered` is a code for, if it is one near `now_step` and
/// later than `last_step` (the last one used). Every step is compared, so the
/// time taken does not show which one was close.
pub fn check(secret: &[u8], entered: &str, now_step: u64, last_step: u64) -> Option<u64> {
    let entered: String = entered.chars().filter(|c| !c.is_whitespace()).collect();
    let mut found = None;
    for offset in -SKEW..=SKEW {
        let Some(step) = now_step.checked_add_signed(offset) else {
            continue;
        };
        let expected = code(secret, step);
        let same = expected.len() == entered.len()
            && expected
                .bytes()
                .zip(entered.bytes())
                .fold(0u8, |sum, (a, b)| sum | (a ^ b))
                == 0;
        if same && step > last_step {
            found = Some(step);
        }
    }
    found
}

/// The address that authenticator apps turn into a QR code.
pub fn uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    let encode = |text: &str| {
        url::form_urlencoded::byte_serialize(text.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    };
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        encode(issuer),
        encode(account),
        encode_secret(secret),
        encode(issuer)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 appendix B, SHA-1, the last six digits of the eight-digit codes.
    const SECRET: &[u8] = b"12345678901234567890";

    #[test]
    fn codes_match_the_rfc_6238_vectors() {
        for (time, expected) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(code(SECRET, step_at(time)), expected, "at {time}");
        }
    }

    #[test]
    fn a_code_one_step_off_passes_and_two_steps_off_fails() {
        let step = step_at(1_234_567_890);
        assert_eq!(
            check(SECRET, &code(SECRET, step + 1), step, 0),
            Some(step + 1)
        );
        assert_eq!(
            check(SECRET, &code(SECRET, step - 1), step, 0),
            Some(step - 1)
        );
        assert_eq!(check(SECRET, &code(SECRET, step + 2), step, 0), None);
        assert_eq!(check(SECRET, &code(SECRET, step - 2), step, 0), None);
    }

    #[test]
    fn a_step_that_was_used_is_refused() {
        let step = step_at(1_234_567_890);
        let entered = code(SECRET, step);
        assert_eq!(check(SECRET, &entered, step, step - 1), Some(step));
        assert_eq!(check(SECRET, &entered, step, step), None);
    }

    #[test]
    fn spaces_in_a_code_are_ignored_and_other_text_fails() {
        let step = 100;
        let entered = code(SECRET, step);
        let spaced = format!("{} {}", &entered[..3], &entered[3..]);
        assert_eq!(check(SECRET, &spaced, step, 0), Some(step));
        assert_eq!(check(SECRET, "abcdef", step, 0), None);
        assert_eq!(check(SECRET, "", step, 0), None);
    }

    #[test]
    fn secrets_are_written_in_base32() {
        assert_eq!(encode_secret(SECRET), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(new_secret().len(), 20);
    }

    #[test]
    fn the_address_names_the_site_and_the_person() {
        let address = uri("My site", "ann", SECRET);
        assert!(address.starts_with("otpauth://totp/My%20site:ann?secret=GEZD"));
        assert!(address.ends_with("&issuer=My%20site&algorithm=SHA1&digits=6&period=30"));
    }
}
