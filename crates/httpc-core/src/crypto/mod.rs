//! Crypto for handler scripts: hashes, HMAC, the synchronous Web Crypto
//! subset IDEA exposes (`crypto.subtle`), and JWT signing/verification.
//!
//! Everything here is synchronous, matching the HTTP Client: a script
//! calls `crypto.subtle.sign(...)` and gets the bytes back directly.
//! Binary values cross the QuickJS boundary as Base64 strings; the JS
//! facade in `intercept/engine/crypto.js` converts to/from typed arrays.
//!
//! Key material lives in [`CryptoStore`] behind opaque numeric handles.
//! Only extractable keys can leave through `exportKey`, so a script
//! cannot read a non-extractable private key out of the `CryptoKey`
//! object it was given.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_PAD_INDIFFERENT, URL_SAFE_PAD_INDIFFERENT};
use hmac::digest::common::BlockSizeUser;
use hmac::{KeyInit, Mac, SimpleHmac};
use md5::Md5;
use rsa::{PrivateKey, PublicKey};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use sha3::{Sha3_256, Sha3_384, Sha3_512};

// ---------------------------------------------------------------------------
// Hash primitives
// ---------------------------------------------------------------------------

/// Digest algorithm shared by `crypto.sha*`, `crypto.hmac.*`, `subtle.digest`
/// and JWT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HashAlgorithm {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
    Sha3_256,
    Sha3_384,
    Sha3_512,
}

impl HashAlgorithm {
    fn parse(name: &str) -> Result<Self, String> {
        let normalized: String = name
            .chars()
            .filter(|ch| *ch != '-' && *ch != '_' && !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase();
        match normalized.as_str() {
            "MD5" => Ok(Self::Md5),
            "SHA1" => Ok(Self::Sha1),
            "SHA256" => Ok(Self::Sha256),
            "SHA384" => Ok(Self::Sha384),
            "SHA512" => Ok(Self::Sha512),
            "SHA3256" => Ok(Self::Sha3_256),
            "SHA3384" => Ok(Self::Sha3_384),
            "SHA3512" => Ok(Self::Sha3_512),
            _ => Err(format!("unsupported hash algorithm: {name}")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha384 => "SHA-384",
            Self::Sha512 => "SHA-512",
            Self::Sha3_256 => "SHA3-256",
            Self::Sha3_384 => "SHA3-384",
            Self::Sha3_512 => "SHA3-512",
        }
    }

    fn output_len(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha256 | Self::Sha3_256 => 32,
            Self::Sha384 | Self::Sha3_384 => 48,
            Self::Sha512 | Self::Sha3_512 => 64,
        }
    }
}

/// One piece of a hash/HMAC input. The JS facade converts typed arrays
/// to `bytes` (Base64) and keeps text/hex/base64 as IDEA's update
/// methods received them.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ChunkInput {
    Text {
        data: String,
        #[serde(default)]
        encoding: Option<String>,
    },
    Hex {
        data: String,
    },
    Base64 {
        data: String,
        #[serde(default, rename = "urlSafe")]
        url_safe: Option<bool>,
    },
    Bytes {
        data: String,
    },
}

impl ChunkInput {
    fn to_bytes(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Text { data, encoding } => decode_text(data, encoding.as_deref()),
            Self::Hex { data } => decode_hex(data),
            Self::Base64 { data, url_safe } => decode_b64(data, url_safe.unwrap_or(false)),
            Self::Bytes { data } => decode_b64(data, false),
        }
    }
}

fn decode_text(text: &str, encoding: Option<&str>) -> Result<Vec<u8>, String> {
    let encoding = encoding.unwrap_or("UTF-8");
    let normalized: String = encoding
        .chars()
        .filter(|ch| *ch != '-' && *ch != '_' && !ch.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    match normalized.as_str() {
        "UTF8" => Ok(text.as_bytes().to_vec()),
        "ASCII" | "USASCII" => {
            if text.chars().any(|ch| (ch as u32) > 0x7f) {
                return Err(format!("text is not valid {encoding}"));
            }
            Ok(text.as_bytes().to_vec())
        }
        "ISO88591" | "LATIN1" => {
            let mut out = Vec::with_capacity(text.len());
            for ch in text.chars() {
                let code = ch as u32;
                if code > 0xff {
                    return Err(format!("text is not valid {encoding}"));
                }
                out.push(code as u8);
            }
            Ok(out)
        }
        "UTF16LE" => Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        "UTF16BE" => Ok(text.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        _ => Err(format!("unsupported text encoding: {encoding}")),
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if !digits.len().is_multiple_of(2) {
        return Err("hex input has an odd number of digits".to_string());
    }
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.as_chunks::<2>().0 {
        let hi =
            hex_value(pair[0]).ok_or_else(|| "hex input contains a non-hex digit".to_string())?;
        let lo =
            hex_value(pair[1]).ok_or_else(|| "hex input contains a non-hex digit".to_string())?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_b64(text: &str, url_safe: bool) -> Result<Vec<u8>, String> {
    let engine = if url_safe {
        &URL_SAFE_PAD_INDIFFERENT
    } else {
        &STANDARD_PAD_INDIFFERENT
    };
    engine
        .decode(text.trim())
        .map_err(|err| format!("invalid base64 input: {err}"))
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn digest_with<D: Digest>(chunks: &[ChunkInput]) -> Result<Vec<u8>, String> {
    let mut hasher = D::new();
    for chunk in chunks {
        hasher.update(chunk.to_bytes()?);
    }
    Ok(hasher.finalize().to_vec())
}

fn hash_chunks(algorithm: HashAlgorithm, chunks: &[ChunkInput]) -> Result<Vec<u8>, String> {
    match algorithm {
        HashAlgorithm::Md5 => digest_with::<Md5>(chunks),
        HashAlgorithm::Sha1 => digest_with::<Sha1>(chunks),
        HashAlgorithm::Sha256 => digest_with::<Sha256>(chunks),
        HashAlgorithm::Sha384 => digest_with::<Sha384>(chunks),
        HashAlgorithm::Sha512 => digest_with::<Sha512>(chunks),
        HashAlgorithm::Sha3_256 => digest_with::<Sha3_256>(chunks),
        HashAlgorithm::Sha3_384 => digest_with::<Sha3_384>(chunks),
        HashAlgorithm::Sha3_512 => digest_with::<Sha3_512>(chunks),
    }
}

fn hmac_with<D: Digest + BlockSizeUser>(
    key: &[u8],
    chunks: &[ChunkInput],
) -> Result<Vec<u8>, String> {
    let mut mac = <SimpleHmac<D> as KeyInit>::new_from_slice(key)
        .map_err(|err| format!("invalid HMAC key: {err}"))?;
    for chunk in chunks {
        mac.update(&chunk.to_bytes()?);
    }
    Ok(mac.finalize().into_bytes().to_vec())
}

fn hmac_chunks(
    algorithm: HashAlgorithm,
    key: &[u8],
    chunks: &[ChunkInput],
) -> Result<Vec<u8>, String> {
    match algorithm {
        HashAlgorithm::Md5 => hmac_with::<Md5>(key, chunks),
        HashAlgorithm::Sha1 => hmac_with::<Sha1>(key, chunks),
        HashAlgorithm::Sha256 => hmac_with::<Sha256>(key, chunks),
        HashAlgorithm::Sha384 => hmac_with::<Sha384>(key, chunks),
        HashAlgorithm::Sha512 => hmac_with::<Sha512>(key, chunks),
        HashAlgorithm::Sha3_256 => hmac_with::<Sha3_256>(key, chunks),
        HashAlgorithm::Sha3_384 => hmac_with::<Sha3_384>(key, chunks),
        HashAlgorithm::Sha3_512 => hmac_with::<Sha3_512>(key, chunks),
    }
}

fn hmac_verify<D: Digest + BlockSizeUser>(
    key: &[u8],
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    let mut mac = <SimpleHmac<D> as KeyInit>::new_from_slice(key)
        .map_err(|err| format!("invalid HMAC key: {err}"))?;
    mac.update(data);
    Ok(mac.verify_slice(signature).is_ok())
}

fn hmac_verify_bytes(
    algorithm: HashAlgorithm,
    key: &[u8],
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    match algorithm {
        HashAlgorithm::Md5 => hmac_verify::<Md5>(key, data, signature),
        HashAlgorithm::Sha1 => hmac_verify::<Sha1>(key, data, signature),
        HashAlgorithm::Sha256 => hmac_verify::<Sha256>(key, data, signature),
        HashAlgorithm::Sha384 => hmac_verify::<Sha384>(key, data, signature),
        HashAlgorithm::Sha512 => hmac_verify::<Sha512>(key, data, signature),
        HashAlgorithm::Sha3_256 => hmac_verify::<Sha3_256>(key, data, signature),
        HashAlgorithm::Sha3_384 => hmac_verify::<Sha3_384>(key, data, signature),
        HashAlgorithm::Sha3_512 => hmac_verify::<Sha3_512>(key, data, signature),
    }
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyType {
    Secret,
    Private,
    Public,
}

impl KeyType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Secret => "secret",
            Self::Private => "private",
            Self::Public => "public",
        }
    }
}

#[derive(Clone)]
pub(crate) enum EcPrivateKey {
    P256(p256::SecretKey),
    P384(p384::SecretKey),
    P521(p521::SecretKey),
}

#[derive(Clone)]
pub(crate) enum EcPublicKey {
    P256(p256::PublicKey),
    P384(p384::PublicKey),
    P521(p521::PublicKey),
}

#[derive(Clone)]
pub(crate) enum KeyMaterial {
    Secret(Vec<u8>),
    RsaPrivate(PrivateKey),
    RsaPublic(PublicKey),
    EcPrivate(EcPrivateKey),
    EcPublic(EcPublicKey),
}

#[derive(Clone)]
pub(crate) struct KeyMeta {
    key_type: KeyType,
    algorithm: JsonValue,
    extractable: bool,
    usages: Vec<String>,
}

impl KeyMeta {
    fn to_json(&self, id: u64) -> JsonValue {
        json!({
            "id": id,
            "type": self.key_type.as_str(),
            "extractable": self.extractable,
            "usages": self.usages,
            "algorithm": self.algorithm,
        })
    }
}

pub(crate) struct StoredKey {
    meta: KeyMeta,
    material: KeyMaterial,
}

/// Process-local (per QuickJS context) key handle table.
#[derive(Default)]
pub struct CryptoStore {
    next_id: u64,
    keys: HashMap<u64, StoredKey>,
}

impl CryptoStore {
    fn insert(&mut self, meta: KeyMeta, material: KeyMaterial) -> JsonValue {
        self.next_id += 1;
        let id = self.next_id;
        let meta_json = meta.to_json(id);
        self.keys.insert(id, StoredKey { meta, material });
        meta_json
    }

    fn get(&self, id: u64) -> Result<&StoredKey, String> {
        self.keys
            .get(&id)
            .ok_or_else(|| format!("unknown CryptoKey handle: {id}"))
    }
}

fn require_usage(key: &StoredKey, usage: &str) -> Result<(), String> {
    if key
        .meta
        .usages
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(usage))
    {
        Ok(())
    } else {
        Err(format!("key does not permit '{usage}'"))
    }
}

mod ec;
mod jwt;
mod key;
mod rsa_ops;

pub(crate) use ec::*;
pub(crate) use jwt::*;
pub(crate) use key::*;
pub(crate) use rsa_ops::*;

#[cfg(test)]
mod tests;
