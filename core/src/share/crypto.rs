//! The only file that touches encryption: signing, locking a key for one computer, and encrypting
//! changes. Everything is done by reviewed libraries; what's here only picks and feeds them, as
//! `proposals/0001-sharing-keys.md` describes. **Not reviewed by a specialist yet.**
//!
//! Each use has a purpose, a fixed text that goes into every signature and hash, so something made
//! for one use never counts for another. Parts are joined with their lengths, so moving a byte from
//! one to the next changes the result. Errors say nothing about why something didn't open.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::CoreError;

const NONCE: usize = 24;
const ENCAPPED: usize = 32;

/// 32 bytes that aren't secret, written as text in JSON: a public key or a hash.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Public(pub [u8; 32]);

impl std::fmt::Debug for Public {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&text(&self.0))
    }
}

impl From<Public> for String {
    fn from(value: Public) -> Self {
        text(&value.0)
    }
}

impl TryFrom<String> for Public {
    type Error = CoreError;

    fn try_from(value: String) -> Result<Self, CoreError> {
        Ok(Self(bytes(&value)?.try_into().map_err(|_| unreadable())?))
    }
}

pub(crate) fn unreadable() -> CoreError {
    CoreError::invalid("This isn't readable. It may be damaged, or made for something else.")
}

pub(crate) fn text(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn bytes(text: &str) -> Result<Vec<u8>, CoreError> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| unreadable())
}

/// Bytes from the system's random source.
pub(crate) fn random<const N: usize>() -> Result<[u8; N], CoreError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| CoreError::Storage { message: "This computer gave no random numbers.".into() })?;
    Ok(bytes)
}

fn joined(purpose: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut all = Vec::new();
    for part in std::iter::once(&purpose.as_bytes()).chain(parts) {
        all.extend((part.len() as u64).to_le_bytes());
        all.extend(*part);
    }
    all
}

pub(crate) fn hash(purpose: &str, parts: &[&[u8]]) -> Public {
    Public(Sha256::digest(joined(purpose, parts)).into())
}

/// The private half of a signing key.
pub(crate) struct Signer(SigningKey);

impl Signer {
    pub(crate) fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    pub(crate) fn public(&self) -> Public {
        Public(self.0.verifying_key().to_bytes())
    }

    pub(crate) fn sign(&self, purpose: &str, parts: &[&[u8]]) -> String {
        text(&self.0.sign(&joined(purpose, parts)).to_bytes())
    }
}

/// Whether `signature` is this key's, for this purpose and these parts. Weak keys never pass.
pub(crate) fn verify(key: &Public, purpose: &str, parts: &[&[u8]], signature: &str) -> bool {
    let check = || -> Option<()> {
        let key = VerifyingKey::from_bytes(&key.0).ok()?;
        let signature = Signature::from_slice(&bytes(signature).ok()?).ok()?;
        key.verify_strict(&joined(purpose, parts), &signature).ok()
    };
    check().is_some()
}

/// The private half of a receiving key.
pub(crate) struct Opener(<X25519HkdfSha256 as Kem>::PrivateKey);

impl Opener {
    pub(crate) fn from_seed(seed: &[u8; 32]) -> Self {
        Self(X25519HkdfSha256::derive_keypair(seed).0)
    }

    pub(crate) fn public(&self) -> Public {
        Public(X25519HkdfSha256::sk_to_pk(&self.0).to_bytes().into())
    }

    /// Opens what `lock_for` made for this key, the same purpose, and the same parts.
    pub(crate) fn open(&self, purpose: &str, parts: &[&[u8]], sealed: &str) -> Result<Zeroizing<Vec<u8>>, CoreError> {
        let sealed = bytes(sealed)?;
        let (encapped, sealed) = sealed.split_at_checked(ENCAPPED).ok_or_else(unreadable)?;
        let encapped = <X25519HkdfSha256 as Kem>::EncappedKey::from_bytes(encapped).map_err(|_| unreadable())?;
        hpke::single_shot_open::<hpke::aead::ChaCha20Poly1305, hpke::kdf::HkdfSha256, X25519HkdfSha256>(
            &OpModeR::Base,
            &self.0,
            &encapped,
            &joined(purpose, parts),
            sealed,
            b"",
        )
        .map(Zeroizing::new)
        .map_err(|_| unreadable())
    }
}

/// Locks a short secret so only the holder of `key`'s private half can open it.
pub(crate) fn lock_for(key: &Public, purpose: &str, parts: &[&[u8]], secret: &[u8]) -> Result<String, CoreError> {
    let key = <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(&key.0).map_err(|_| unreadable())?;
    let (encapped, sealed) = hpke::single_shot_seal::<
        hpke::aead::ChaCha20Poly1305,
        hpke::kdf::HkdfSha256,
        X25519HkdfSha256,
    >(&OpModeS::Base, &key, &joined(purpose, parts), secret, b"")
    .map_err(|_| unreadable())?;
    Ok(text(&[encapped.to_bytes().as_slice(), &sealed].concat()))
}

/// A secret key for encrypting: a project's, or the one that locks this computer's own.
pub(crate) struct Key(Zeroizing<[u8; 32]>);

impl Key {
    pub(crate) fn new() -> Result<Self, CoreError> {
        Ok(Self(Zeroizing::new(random()?)))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, CoreError> {
        Ok(Self(Zeroizing::new(bytes.try_into().map_err(|_| unreadable())?)))
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Says which key it is without giving it away: 32 random bytes can't be guessed from it.
    pub(crate) fn fingerprint(&self) -> Public {
        hash("mugen share key fingerprint v1", &[self.0.as_slice()])
    }

    /// Encrypts, bound to `purpose` and `parts`: it opens only with the same ones.
    pub(crate) fn encrypt(&self, purpose: &str, parts: &[&[u8]], plain: &[u8]) -> Result<Vec<u8>, CoreError> {
        let nonce: [u8; NONCE] = random()?;
        let payload = Payload { msg: plain, aad: &joined(purpose, parts) };
        let sealed = XChaCha20Poly1305::new(&(*self.0).into())
            .encrypt(&XNonce::from(nonce), payload)
            .map_err(|_| unreadable())?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    pub(crate) fn decrypt(
        &self,
        purpose: &str,
        parts: &[&[u8]],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CoreError> {
        let (nonce, sealed) = sealed.split_at_checked(NONCE).ok_or_else(unreadable)?;
        let nonce: [u8; NONCE] = nonce.try_into().map_err(|_| unreadable())?;
        XChaCha20Poly1305::new(&(*self.0).into())
            .decrypt(&XNonce::from(nonce), Payload { msg: sealed, aad: &joined(purpose, parts) })
            .map(Zeroizing::new)
            .map_err(|_| unreadable())
    }
}

/// What everyone may know about a computer in one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Device {
    pub sign: Public,
    pub open: Public,
}

impl Device {
    /// Its id in this project, made from its keys, so it says nothing about the computer elsewhere.
    pub(crate) fn id(&self) -> String {
        let hash = hash("mugen share device v1", &[&self.sign.0, &self.open.0]);
        hash.0[..8].iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// This computer's private keys for one project.
pub(crate) struct DeviceKeys {
    seeds: Zeroizing<[u8; 64]>,
    pub signer: Signer,
    pub opener: Opener,
}

impl DeviceKeys {
    pub(crate) fn new() -> Result<Self, CoreError> {
        Self::from_bytes(&random::<64>()?)
    }

    pub(crate) fn from_bytes(seeds: &[u8]) -> Result<Self, CoreError> {
        let seeds: Zeroizing<[u8; 64]> = Zeroizing::new(seeds.try_into().map_err(|_| unreadable())?);
        let half = |at: usize| Zeroizing::new(<[u8; 32]>::try_from(&seeds[at..at + 32]).unwrap_or_default());
        let (signer, opener) = (Signer::from_seed(&half(0)), Opener::from_seed(&half(32)));
        Ok(Self { seeds, signer, opener })
    }

    pub(crate) fn bytes(&self) -> &[u8; 64] {
        &self.seeds
    }

    pub(crate) fn device(&self) -> Device {
        Device { sign: self.signer.public(), open: self.opener.public() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_made_for_one_use_works_for_no_other() {
        let keys = DeviceKeys::new().unwrap();
        let device = keys.device();
        let signature = keys.signer.sign("a", &[b"one", b"two"]);
        assert!(verify(&device.sign, "a", &[b"one", b"two"], &signature));
        for (purpose, parts) in [("b", [b"one".as_slice(), b"two"]), ("a", [b"onet", b"wo"]), ("a", [b"two", b"one"])] {
            assert!(!verify(&device.sign, purpose, &parts, &signature));
        }
        assert!(!verify(&DeviceKeys::new().unwrap().device().sign, "a", &[b"one", b"two"], &signature));

        let locked = lock_for(&device.open, "a", &[b"here"], b"secret").unwrap();
        assert_eq!(keys.opener.open("a", &[b"here"], &locked).unwrap().as_slice(), b"secret");
        assert!(keys.opener.open("b", &[b"here"], &locked).is_err());
        assert!(keys.opener.open("a", &[b"there"], &locked).is_err());
        assert!(DeviceKeys::new().unwrap().opener.open("a", &[b"here"], &locked).is_err());

        let key = Key::new().unwrap();
        let sealed = key.encrypt("a", &[b"here"], b"text").unwrap();
        assert_eq!(key.decrypt("a", &[b"here"], &sealed).unwrap().as_slice(), b"text");
        assert!(key.decrypt("b", &[b"here"], &sealed).is_err());
        assert!(Key::new().unwrap().decrypt("a", &[b"here"], &sealed).is_err());
        assert_ne!(sealed, key.encrypt("a", &[b"here"], b"text").unwrap(), "never the same twice");
    }

    #[test]
    fn a_changed_byte_never_opens() {
        let keys = DeviceKeys::new().unwrap();
        let key = Key::new().unwrap();
        let sealed = key.encrypt("a", &[], b"text").unwrap();
        let locked = bytes(&lock_for(&keys.device().open, "a", &[], b"secret").unwrap()).unwrap();
        for at in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[at] ^= 1;
            assert!(key.decrypt("a", &[], &bad).is_err(), "byte {at}");
            assert!(key.decrypt("a", &[], &sealed[..at]).is_err(), "cut at {at}");
        }
        for at in 0..locked.len() {
            let mut bad = locked.clone();
            bad[at] ^= 1;
            assert!(keys.opener.open("a", &[], &text(&bad)).is_err(), "byte {at}");
            assert!(keys.opener.open("a", &[], &text(&locked[..at])).is_err(), "cut at {at}");
        }
    }

    #[test]
    fn weak_keys_are_refused() {
        // The identity and other points of small order: some checks accept any signature by them.
        for first in [0u8, 1] {
            let mut weak = [0u8; 32];
            weak[0] = first;
            let mut signature = [0u8; 64];
            signature[0] = 1;
            assert!(!verify(&Public(weak), "a", &[b"x"], &text(&signature)));
            assert!(lock_for(&Public(weak), "a", &[], b"secret").is_err(), "a key everyone can work out");
        }
    }

    /// Kept forever: a later version must still read what this one wrote.
    #[test]
    fn the_format_stays_the_same() {
        let keys = DeviceKeys::from_bytes(&std::array::from_fn::<u8, 64, _>(|at| at as u8)).unwrap();
        assert_eq!(keys.device().id(), "824a73de7919182f");
        assert_eq!(
            keys.signer.sign("a", &[b"one"]),
            "qGqnOReQ7NKnmXwQjfmAYjp7-uogx1L3IE-klNw9HJbpUEabeYggIpdeTDYJoF409GM-ZEZ0SpAt5OZOUgiGAA"
        );
        let key = Key::from_bytes(&[7; 32]).unwrap();
        assert_eq!(text(&key.fingerprint().0), "ggRlHCG9KPtGi-utoa49mwzFngn85xoF2oMsL0eGbZU");
        assert_eq!(
            key.decrypt("a", &[b"one"], &bytes("GnMBsd8g8R8hfJ55TnHrOehztF-AGZIouezyMa50ZgGPqcp-1e9YnSBMN10").unwrap())
                .unwrap()
                .as_slice(),
            b"text"
        );
        assert_eq!(
            keys.opener
                .open("a", &[b"one"], "9RhFBrp63juQrXug2DAl0JHbDWq_9AD1zxs06K8lbVojDfQAtRJhMy-gTZ2npgK9FW1OESGc")
                .unwrap()
                .as_slice(),
            b"secret"
        );
    }

    #[test]
    #[ignore = "prints new values for `the_format_stays_the_same`; only for a new format version"]
    fn print_the_format() {
        let keys = DeviceKeys::from_bytes(&std::array::from_fn::<u8, 64, _>(|at| at as u8)).unwrap();
        let key = Key::from_bytes(&[7; 32]).unwrap();
        println!("DEVICE_ID={}", keys.device().id());
        println!("SIGNATURE={}", keys.signer.sign("a", &[b"one"]));
        println!("FINGERPRINT={}", text(&key.fingerprint().0));
        println!("ENCRYPTED={}", text(&key.encrypt("a", &[b"one"], b"text").unwrap()));
        println!("LOCKED={}", lock_for(&keys.device().open, "a", &[b"one"], b"secret").unwrap());
    }
}
