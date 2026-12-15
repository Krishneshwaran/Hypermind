//! Two-factor authentication helpers (docs/18 section 8.1): RFC 6238 TOTP codes, recovery codes, and
//! AES-256-GCM sealing of the stored TOTP secret.

use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use data_encoding::{BASE32_NOPAD, BASE64};
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use rand::RngExt;
use sha1::Sha1;

const STEP_SECS: u64 = 30;

pub fn generate_secret() -> Vec<u8> {
    let mut s = vec![0u8; 20];
    rand::rng().fill(&mut s[..]);
    s
}

pub fn secret_base32(secret: &[u8]) -> String {
    BASE32_NOPAD.encode(secret)
}

/// The `otpauth://` link authenticator apps read from a QR code.
pub fn otpauth_url(issuer: &str, account: &str, secret: &[u8]) -> String {
    let enc = |s: &str| {
        url::form_urlencoded::byte_serialize(s.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    };
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        enc(issuer),
        enc(account),
        secret_base32(secret),
        enc(issuer)
    )
}

/// HOTP value for one counter (RFC 4226), `digits` long.
pub fn code_at(secret: &[u8], counter: u64, digits: u32) -> u32 {
    let mut mac =
        <Hmac<Sha1> as HmacKeyInit>::new_from_slice(secret).expect("hmac accepts any key length");
    mac.update(&counter.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    bin % 10u32.pow(digits)
}

/// Checks a 6-digit code against the current 30-second step and one step either side (clock drift).
/// Returns the matching counter so the caller can refuse to accept the same step twice.
pub fn verify(secret: &[u8], code: &str, now_unix: u64) -> Option<u64> {
    let code = code.trim().replace(' ', "");
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let want: u32 = code.parse().ok()?;
    let now = now_unix / STEP_SECS;
    [now.saturating_sub(1), now, now + 1].into_iter().find(|c| {
        crate::auth::constant_time_eq(&code_at(secret, *c, 6).to_be_bytes(), &want.to_be_bytes())
    })
}

/// Ten one-time recovery codes like `k3x9-p2mq`; only their hashes are stored.
pub fn recovery_codes() -> Vec<String> {
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789"; // no look-alikes (i, l, o, 0, 1)
    let mut rng = rand::rng();
    (0..10)
        .map(|_| {
            let part = |rng: &mut rand::rngs::ThreadRng| -> String {
                (0..4)
                    .map(|_| A[rng.random_range(0..A.len())] as char)
                    .collect()
            };
            format!("{}-{}", part(&mut rng), part(&mut rng))
        })
        .collect()
}

pub fn normalize_recovery(code: &str) -> String {
    code.trim().to_lowercase().replace(' ', "")
}

/// Seals a secret for storage: base64(nonce || ciphertext), AES-256-GCM, fresh random nonce.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut nonce = [0u8; 12];
    rand::rng().fill(&mut nonce[..]);
    let ct = cipher
        .encrypt((&nonce).into(), plain)
        .map_err(|_| "encryption failed".to_string())?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(BASE64.encode(&out))
}

pub fn open(key: &[u8; 32], sealed: &str) -> Result<Vec<u8>, String> {
    let raw = BASE64
        .decode(sealed.as_bytes())
        .map_err(|_| "bad encoding".to_string())?;
    if raw.len() < 13 {
        return Err("too short".into());
    }
    let (nonce, ct) = raw.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| "bad nonce".to_string())?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    cipher
        .decrypt((&nonce).into(), ct)
        .map_err(|_| "decryption failed (wrong key or tampered)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 appendix B, SHA-1 secret "12345678901234567890", 8 digits.
    #[test]
    fn rfc6238_vectors() {
        let s = b"12345678901234567890";
        for (t, want) in [
            (59u64, 94287082u32),
            (1111111109, 7081804),
            (1111111111, 14050471),
            (1234567890, 89005924),
            (2000000000, 69279037),
            (20000000000, 65353130),
        ] {
            assert_eq!(code_at(s, t / 30, 8), want, "t={t}");
        }
    }

    #[test]
    fn verify_accepts_adjacent_steps_only() {
        let s = b"12345678901234567890";
        let now = 1_700_000_000u64;
        let c = format!("{:06}", code_at(s, now / 30, 6));
        assert_eq!(verify(s, &c, now), Some(now / 30));
        assert!(verify(s, &c, now + 30).is_some(), "one step later still ok");
        assert!(
            verify(s, &c, now + 120).is_none(),
            "four steps later is not"
        );
        assert!(verify(s, "12345", now).is_none());
        assert!(verify(s, "abcdef", now).is_none());
    }

    #[test]
    fn seal_round_trip_and_tamper() {
        let key = [7u8; 32];
        let s = seal(&key, b"secret-bytes").unwrap();
        assert_eq!(open(&key, &s).unwrap(), b"secret-bytes");
        assert!(open(&[8u8; 32], &s).is_err(), "wrong key");
        let mut t = BASE64.decode(s.as_bytes()).unwrap();
        *t.last_mut().unwrap() ^= 1;
        assert!(open(&key, &BASE64.encode(&t)).is_err(), "tampered");
        assert_ne!(
            seal(&key, b"x").unwrap(),
            seal(&key, b"x").unwrap(),
            "fresh nonce each time"
        );
    }

    #[test]
    fn recovery_codes_shape() {
        let c = recovery_codes();
        assert_eq!(c.len(), 10);
        assert!(c.iter().all(|x| x.len() == 9 && x.as_bytes()[4] == b'-'));
        assert_eq!(normalize_recovery(" K3X9-P2MQ "), "k3x9-p2mq");
    }

    #[test]
    fn otpauth_link() {
        let u = otpauth_url("HyperMind", "a b@x.com", b"12345678901234567890");
        assert!(u.starts_with(
            "otpauth://totp/HyperMind:a%20b%40x.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        ));
    }
}
