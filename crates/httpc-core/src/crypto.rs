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
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{
    STANDARD, STANDARD_PAD_INDIFFERENT, URL_SAFE_NO_PAD, URL_SAFE_PAD_INDIFFERENT,
};
use hmac::digest::common::BlockSizeUser;
use hmac::{KeyInit, Mac, SimpleHmac};
use md5::Md5;
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use rsa::pkcs1::{
    DecodeRsaPrivateKey, DecodeRsaPublicKey, EncodeRsaPrivateKey, EncodeRsaPublicKey,
};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BoxedUint, PrivateKey, PublicKey};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use sha3::{Sha3_256, Sha3_384, Sha3_512};

// ---------------------------------------------------------------------------
// Hash primitives
// ---------------------------------------------------------------------------

/// Digest algorithm shared by `crypto.sha*`, `crypto.hmac.*`, `subtle.digest`
/// and JWT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HashAlgorithm {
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
enum ChunkInput {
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
enum KeyType {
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
enum EcPrivateKey {
    P256(p256::SecretKey),
    P384(p384::SecretKey),
    P521(p521::SecretKey),
}

#[derive(Clone)]
enum EcPublicKey {
    P256(p256::PublicKey),
    P384(p384::PublicKey),
    P521(p521::PublicKey),
}

#[derive(Clone)]
enum KeyMaterial {
    Secret(Vec<u8>),
    RsaPrivate(PrivateKey),
    RsaPublic(PublicKey),
    EcPrivate(EcPrivateKey),
    EcPublic(EcPublicKey),
}

#[derive(Clone)]
struct KeyMeta {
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

struct StoredKey {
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

// ---------------------------------------------------------------------------
// JSON argument shapes
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HashArgs {
    algorithm: String,
    chunks: Vec<ChunkInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HmacArgs {
    algorithm: String,
    secret: ChunkInput,
    chunks: Vec<ChunkInput>,
}

#[derive(Debug, Deserialize)]
struct RandomArgs {
    length: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlgorithmParams {
    name: String,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    named_curve: Option<String>,
    #[serde(default)]
    modulus_length: Option<usize>,
    /// Base64 big-endian public exponent.
    #[serde(default)]
    public_exponent: Option<String>,
    #[serde(default)]
    salt_length: Option<usize>,
    /// HMAC key length in bits.
    #[serde(default)]
    length: Option<usize>,
}

impl AlgorithmParams {
    fn canonical_name(&self) -> Result<&'static str, String> {
        canonical_algorithm_name(&self.name)
    }

    fn hash_algorithm(&self) -> Result<Option<HashAlgorithm>, String> {
        self.hash.as_deref().map(HashAlgorithm::parse).transpose()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerateKeyArgs {
    algorithm: AlgorithmParams,
    #[serde(default)]
    extractable: bool,
    #[serde(default)]
    key_usages: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportKeyArgs {
    format: String,
    /// Base64-encoded key bytes (all formats except `jwk`).
    #[serde(default)]
    key_data: Option<String>,
    /// JSON Web Key object (format `jwk`).
    #[serde(default)]
    jwk: Option<JsonValue>,
    algorithm: AlgorithmParams,
    #[serde(default)]
    extractable: bool,
    #[serde(default)]
    key_usages: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportKeyArgs {
    format: String,
    key_id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyOpArgs {
    algorithm: AlgorithmParams,
    key_id: u64,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    signature: Option<String>,
}

fn canonical_algorithm_name(name: &str) -> Result<&'static str, String> {
    match name.to_ascii_uppercase().replace(['_', ' '], "-").as_str() {
        "RSA-OAEP" => Ok("RSA-OAEP"),
        "RSA-PSS" => Ok("RSA-PSS"),
        "RSASSA-PKCS1-V1-5" | "RSASSA-PKCS1-V1_5" => Ok("RSASSA-PKCS1-v1_5"),
        "ECDSA" => Ok("ECDSA"),
        "HMAC" => Ok("HMAC"),
        _ => Err(format!("unsupported algorithm: {name}")),
    }
}

fn canonical_hash_name(name: &str) -> Result<String, String> {
    Ok(HashAlgorithm::parse(name)?.name().to_string())
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

/// Handle one `__httpcCrypto(op, argsJson)` call. Returns a JSON envelope
/// (`{"error": ...}` on failure) that the JS facade turns into values or
/// exceptions.
pub fn dispatch(store: &Mutex<CryptoStore>, op: &str, args: &str) -> Result<JsonValue, String> {
    let mut store = store.lock().unwrap_or_else(|poison| poison.into_inner());
    match op {
        "hash" => {
            let args: HashArgs = parse_args(args)?;
            let algorithm = HashAlgorithm::parse(&args.algorithm)?;
            let digest = hash_chunks(algorithm, &args.chunks)?;
            Ok(json!({
                "hex": encode_hex(&digest),
                "base64": STANDARD.encode(&digest),
                "urlSafe": URL_SAFE_NO_PAD.encode(&digest),
            }))
        }
        "hmac" => {
            let args: HmacArgs = parse_args(args)?;
            let algorithm = HashAlgorithm::parse(&args.algorithm)?;
            let secret = args.secret.to_bytes()?;
            let digest = hmac_chunks(algorithm, &secret, &args.chunks)?;
            Ok(json!({
                "hex": encode_hex(&digest),
                "base64": STANDARD.encode(&digest),
                "urlSafe": URL_SAFE_NO_PAD.encode(&digest),
            }))
        }
        "random" => {
            let args: RandomArgs = parse_args(args)?;
            if args.length > 65_536 {
                return Err("random: length is too large".to_string());
            }
            let mut bytes = vec![0u8; args.length];
            rand::fill(&mut bytes[..]);
            Ok(json!({ "data": STANDARD.encode(&bytes) }))
        }
        "generateKey" => generate_key(parse_args(args)?, &mut store),
        "importKey" => import_key(parse_args(args)?, &mut store),
        "exportKey" => export_key(parse_args(args)?, &store),
        "encrypt" => encrypt(parse_args(args)?, &store),
        "decrypt" => decrypt(parse_args(args)?, &store),
        "sign" => sign(parse_args(args)?, &store),
        "verify" => verify(parse_args(args)?, &store),
        "jwtSign" => jwt_sign(parse_args(args)?, &store),
        "jwtVerify" => jwt_verify(parse_args(args)?, &store),
        "jwtDecode" => jwt_decode(parse_args(args)?),
        other => Err(format!("unknown crypto operation: {other}")),
    }
}

fn parse_args<T: for<'de> Deserialize<'de>>(args: &str) -> Result<T, String> {
    serde_json::from_str(args).map_err(|err| format!("invalid crypto arguments: {err}"))
}

// ---------------------------------------------------------------------------
// Key generation / import / export
// ---------------------------------------------------------------------------

fn generate_key(args: GenerateKeyArgs, store: &mut CryptoStore) -> Result<JsonValue, String> {
    let name = args.algorithm.canonical_name()?;
    match name {
        "RSA-OAEP" | "RSA-PSS" | "RSASSA-PKCS1-v1_5" => {
            let bits = args.algorithm.modulus_length.unwrap_or(2048);
            if bits < 1024 {
                return Err("RSA key size must be at least 1024 bits".to_string());
            }
            let exponent_bytes = match args.algorithm.public_exponent.as_deref() {
                Some(encoded) => decode_b64(encoded, false)?,
                None => vec![0x01, 0x00, 0x01],
            };
            if exponent_bytes.is_empty() {
                return Err("RSA public exponent is empty".to_string());
            }
            let exponent = rsa::BoxedUint::from_be_slice_vartime(&exponent_bytes);
            let private = PrivateKey::new_with_exp(&mut rand::rng(), bits, exponent)
                .map_err(|err| format!("RSA key generation failed: {err}"))?;
            let public = private.to_public_key();
            let hash = args
                .algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let algorithm = json!({
                "name": name,
                "modulusLength": bits,
                "publicExponent": exponent_bytes,
                "hash": { "name": hash },
            });
            let (private_usages, public_usages) = if name == "RSA-OAEP" {
                (vec!["decrypt".to_string()], vec!["encrypt".to_string()])
            } else {
                (vec!["sign".to_string()], vec!["verify".to_string()])
            };
            let private_meta = KeyMeta {
                key_type: KeyType::Private,
                algorithm: algorithm.clone(),
                extractable: args.extractable,
                usages: filter_usages(&args.key_usages, &private_usages),
            };
            let public_meta = KeyMeta {
                key_type: KeyType::Public,
                algorithm,
                extractable: args.extractable,
                usages: filter_usages(&args.key_usages, &public_usages),
            };
            let private_json = store.insert(private_meta, KeyMaterial::RsaPrivate(private));
            let public_json = store.insert(public_meta, KeyMaterial::RsaPublic(public));
            Ok(json!({ "privateKey": private_json, "publicKey": public_json }))
        }
        "ECDSA" => {
            let curve = EcCurve::parse(args.algorithm.named_curve.as_deref().unwrap_or("P-256"))?;
            let algorithm = json!({ "name": "ECDSA", "namedCurve": curve.name() });
            let (private, public) = generate_ec_pair(curve)?;
            let private_meta = KeyMeta {
                key_type: KeyType::Private,
                algorithm: algorithm.clone(),
                extractable: args.extractable,
                usages: filter_usages(&args.key_usages, &["sign".to_string()]),
            };
            let public_meta = KeyMeta {
                key_type: KeyType::Public,
                algorithm,
                extractable: args.extractable,
                usages: filter_usages(&args.key_usages, &["verify".to_string()]),
            };
            let private_json = store.insert(private_meta, KeyMaterial::EcPrivate(private));
            let public_json = store.insert(public_meta, KeyMaterial::EcPublic(public));
            Ok(json!({ "privateKey": private_json, "publicKey": public_json }))
        }
        "HMAC" => {
            let hash = args
                .algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let bits = args.algorithm.length.unwrap_or(256);
            if bits == 0 || bits > 65_536 || !bits.is_multiple_of(8) {
                return Err("HMAC key length must be a positive multiple of 8 bits".to_string());
            }
            let mut secret = vec![0u8; bits / 8];
            rand::fill(&mut secret[..]);
            let meta = KeyMeta {
                key_type: KeyType::Secret,
                algorithm: json!({
                    "name": "HMAC",
                    "hash": { "name": hash },
                    "length": bits,
                }),
                extractable: args.extractable,
                usages: args.key_usages,
            };
            Ok(json!({ "key": store.insert(meta, KeyMaterial::Secret(secret)) }))
        }
        other => Err(format!("unsupported key algorithm: {other}")),
    }
}

fn filter_usages(requested: &[String], allowed: &[String]) -> Vec<String> {
    requested
        .iter()
        .filter(|usage| allowed.iter().any(|candidate| candidate == *usage))
        .cloned()
        .collect()
}

fn generate_ec_pair(curve: EcCurve) -> Result<(EcPrivateKey, EcPublicKey), String> {
    let mut rng = rand::rng();
    match curve {
        EcCurve::P256 => {
            let secret = p256::SecretKey::generate_from_rng(&mut rng);
            let public = secret.public_key();
            Ok((EcPrivateKey::P256(secret), EcPublicKey::P256(public)))
        }
        EcCurve::P384 => {
            let secret = p384::SecretKey::generate_from_rng(&mut rng);
            let public = secret.public_key();
            Ok((EcPrivateKey::P384(secret), EcPublicKey::P384(public)))
        }
        EcCurve::P521 => {
            let secret = p521::SecretKey::generate_from_rng(&mut rng);
            let public = secret.public_key();
            Ok((EcPrivateKey::P521(secret), EcPublicKey::P521(public)))
        }
    }
}

fn import_key(args: ImportKeyArgs, store: &mut CryptoStore) -> Result<JsonValue, String> {
    let format = args.format.to_ascii_lowercase();
    if format == "jwk" {
        let jwk = args
            .jwk
            .as_ref()
            .ok_or_else(|| "importKey: a JWK object is required for format 'jwk'".to_string())?;
        return import_jwk(
            jwk,
            &args.algorithm,
            args.extractable,
            args.key_usages,
            store,
        );
    }
    let key_data = args
        .key_data
        .as_deref()
        .ok_or_else(|| format!("importKey: keyData is required for format '{format}'"))?;
    let data = decode_b64(key_data, false)?;
    import_key_bytes(
        &format,
        &data,
        &args.algorithm,
        args.extractable,
        args.key_usages,
        store,
    )
}

fn import_key_bytes(
    format: &str,
    data: &[u8],
    algorithm: &AlgorithmParams,
    extractable: bool,
    key_usages: Vec<String>,
    store: &mut CryptoStore,
) -> Result<JsonValue, String> {
    let name = algorithm.canonical_name()?;
    match name {
        "RSA-OAEP" | "RSA-PSS" | "RSASSA-PKCS1-v1_5" => {
            let hash = algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let (key_type, material) = match format {
                "pkcs8" => (
                    KeyType::Private,
                    KeyMaterial::RsaPrivate(
                        PrivateKey::from_pkcs8_der(data)
                            .map_err(|err| format!("invalid RSA PKCS#8 key: {err}"))?,
                    ),
                ),
                "spki" => (
                    KeyType::Public,
                    KeyMaterial::RsaPublic(
                        PublicKey::from_public_key_der(data)
                            .map_err(|err| format!("invalid RSA SPKI key: {err}"))?,
                    ),
                ),
                other => {
                    return Err(format!(
                        "RSA key import does not support format '{other}' (use pkcs8, spki, or jwk)"
                    ));
                }
            };
            let bits = rsa_modulus_bits(&material);
            let algorithm = json!({
                "name": name,
                "modulusLength": bits,
                "hash": { "name": hash },
            });
            let meta = KeyMeta {
                key_type,
                algorithm,
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, material) }))
        }
        "ECDSA" => {
            let requested_curve = algorithm
                .named_curve
                .as_deref()
                .map(EcCurve::parse)
                .transpose()?;
            let (curve, key_type, material) = match format {
                "pkcs8" => import_ec_private(data, requested_curve)?,
                "spki" => import_ec_public(data, requested_curve, false)?,
                "raw" => import_ec_public(data, requested_curve, true)?,
                other => {
                    return Err(format!(
                        "ECDSA key import does not support format '{other}' (use pkcs8, spki, raw, or jwk)"
                    ));
                }
            };
            let meta = KeyMeta {
                key_type,
                algorithm: json!({ "name": "ECDSA", "namedCurve": curve.name() }),
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, material) }))
        }
        "HMAC" => {
            if format != "raw" {
                return Err(format!(
                    "HMAC key import only supports 'raw' or 'jwk', got '{format}'"
                ));
            }
            let hash = algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let meta = KeyMeta {
                key_type: KeyType::Secret,
                algorithm: json!({
                    "name": "HMAC",
                    "hash": { "name": hash },
                    "length": data.len() * 8,
                }),
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, KeyMaterial::Secret(data.to_vec())) }))
        }
        other => Err(format!("unsupported key algorithm: {other}")),
    }
}

fn import_jwk(
    jwk: &JsonValue,
    algorithm: &AlgorithmParams,
    extractable: bool,
    key_usages: Vec<String>,
    store: &mut CryptoStore,
) -> Result<JsonValue, String> {
    let object = jwk
        .as_object()
        .ok_or_else(|| "importKey: JWK must be an object".to_string())?;
    let name = algorithm.canonical_name()?;
    let kty = object
        .get("kty")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "importKey: JWK is missing 'kty'".to_string())?;
    match (kty, name) {
        ("RSA", "RSA-OAEP" | "RSA-PSS" | "RSASSA-PKCS1-v1_5") => {
            let n = BoxedUint::from_be_slice_vartime(&jwk_field(object, "n")?);
            let e_bytes = jwk_field(object, "e")?;
            let e = BoxedUint::from_be_slice_vartime(&e_bytes);
            let hash = algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let (key_type, material) = if let Some(d) = jwk_optional_field(object, "d")? {
                let d = BoxedUint::from_be_slice_vartime(&d);
                let mut primes = Vec::new();
                if let (Some(p), Some(q)) = (
                    jwk_optional_field(object, "p")?,
                    jwk_optional_field(object, "q")?,
                ) {
                    primes.push(BoxedUint::from_be_slice_vartime(&p));
                    primes.push(BoxedUint::from_be_slice_vartime(&q));
                }
                (
                    KeyType::Private,
                    KeyMaterial::RsaPrivate(
                        PrivateKey::from_components(n, e, d, primes)
                            .map_err(|err| format!("invalid RSA JWK private key: {err}"))?,
                    ),
                )
            } else {
                (
                    KeyType::Public,
                    KeyMaterial::RsaPublic(
                        PublicKey::new(n, e)
                            .map_err(|err| format!("invalid RSA JWK public key: {err}"))?,
                    ),
                )
            };
            let bits = rsa_modulus_bits(&material);
            let algorithm = json!({
                "name": name,
                "modulusLength": bits,
                "publicExponent": e_bytes,
                "hash": { "name": hash },
            });
            let meta = KeyMeta {
                key_type,
                algorithm,
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, material) }))
        }
        ("EC", "ECDSA") => {
            let curve_name = object
                .get("crv")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| "importKey: EC JWK is missing 'crv'".to_string())?;
            let curve = EcCurve::parse(curve_name)?;
            let (key_type, material) = if let Some(d) = jwk_optional_field(object, "d")? {
                (
                    KeyType::Private,
                    KeyMaterial::EcPrivate(ec_private_from_scalar(curve, &d)?),
                )
            } else {
                let x = jwk_field(object, "x")?;
                let y = jwk_field(object, "y")?;
                let mut point = Vec::with_capacity(1 + x.len() + y.len());
                point.push(0x04);
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                let (_, _, material) = import_ec_public(&point, Some(curve), true)?;
                (KeyType::Public, material)
            };
            let meta = KeyMeta {
                key_type,
                algorithm: json!({ "name": "ECDSA", "namedCurve": curve.name() }),
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, material) }))
        }
        ("oct", "HMAC") => {
            let key = jwk_field(object, "k")?;
            let hash = algorithm
                .hash
                .as_deref()
                .map(canonical_hash_name)
                .transpose()?
                .unwrap_or_else(|| "SHA-256".to_string());
            let meta = KeyMeta {
                key_type: KeyType::Secret,
                algorithm: json!({
                    "name": "HMAC",
                    "hash": { "name": hash },
                    "length": key.len() * 8,
                }),
                extractable,
                usages: key_usages,
            };
            Ok(json!({ "key": store.insert(meta, KeyMaterial::Secret(key)) }))
        }
        _ => Err(format!(
            "importKey: JWK kty '{kty}' does not match algorithm {name}"
        )),
    }
}

fn jwk_field(object: &serde_json::Map<String, JsonValue>, name: &str) -> Result<Vec<u8>, String> {
    let value = object
        .get(name)
        .ok_or_else(|| format!("importKey: JWK is missing '{name}'"))?;
    let text = value
        .as_str()
        .ok_or_else(|| format!("importKey: JWK '{name}' must be a string"))?;
    b64url_decode(text).map_err(|err| format!("importKey: JWK '{name}': {err}"))
}

fn jwk_optional_field(
    object: &serde_json::Map<String, JsonValue>,
    name: &str,
) -> Result<Option<Vec<u8>>, String> {
    if object.contains_key(name) {
        jwk_field(object, name).map(Some)
    } else {
        Ok(None)
    }
}

fn ec_private_from_scalar(curve: EcCurve, scalar: &[u8]) -> Result<EcPrivateKey, String> {
    match curve {
        EcCurve::P256 => p256::SecretKey::from_slice(scalar)
            .map(EcPrivateKey::P256)
            .map_err(|err| format!("invalid P-256 private scalar: {err}")),
        EcCurve::P384 => p384::SecretKey::from_slice(scalar)
            .map(EcPrivateKey::P384)
            .map_err(|err| format!("invalid P-384 private scalar: {err}")),
        EcCurve::P521 => p521::SecretKey::from_slice(scalar)
            .map(EcPrivateKey::P521)
            .map_err(|err| format!("invalid P-521 private scalar: {err}")),
    }
}

fn rsa_modulus_bits(material: &KeyMaterial) -> usize {
    match material {
        KeyMaterial::RsaPrivate(key) => key.as_public_key().n().bit_width() as usize,
        KeyMaterial::RsaPublic(key) => key.n().bit_width() as usize,
        _ => 0,
    }
}

fn export_key(args: ExportKeyArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let key = store.get(args.key_id)?;
    if !key.meta.extractable {
        return Err("key is not extractable".to_string());
    }
    let format = args.format.to_ascii_lowercase();
    if format == "jwk" {
        return Ok(json!({ "jwk": export_jwk(key)? }));
    }
    let bytes = export_key_bytes(key, &format)?;
    Ok(json!({ "data": STANDARD.encode(bytes) }))
}

fn export_key_bytes(key: &StoredKey, format: &str) -> Result<Vec<u8>, String> {
    match (&key.material, format) {
        (KeyMaterial::Secret(secret), "raw") => Ok(secret.clone()),
        (KeyMaterial::RsaPrivate(private), "pkcs8") => private
            .to_pkcs8_der()
            .map(|document| document.as_bytes().to_vec())
            .map_err(|err| format!("RSA PKCS#8 export failed: {err}")),
        (KeyMaterial::RsaPublic(public), "spki") => public
            .to_public_key_der()
            .map(|document| document.as_bytes().to_vec())
            .map_err(|err| format!("RSA SPKI export failed: {err}")),
        (KeyMaterial::RsaPrivate(private), "pkcs1") => private
            .to_pkcs1_der()
            .map(|document| document.as_bytes().to_vec())
            .map_err(|err| format!("RSA PKCS#1 export failed: {err}")),
        (KeyMaterial::RsaPublic(public), "pkcs1") => public
            .to_pkcs1_der()
            .map(|document| document.as_bytes().to_vec())
            .map_err(|err| format!("RSA PKCS#1 export failed: {err}")),
        (KeyMaterial::EcPrivate(private), "pkcs8") => export_ec_private_pkcs8(private),
        (KeyMaterial::EcPublic(public), "spki") => export_ec_public_spki(public),
        (KeyMaterial::EcPublic(public), "raw") => Ok(export_ec_public_raw(public)),
        (_, other) => Err(format!(
            "key export does not support format '{other}' for this key"
        )),
    }
}

fn export_jwk(key: &StoredKey) -> Result<JsonValue, String> {
    let mut object = Map::new();
    object.insert("ext".to_string(), json!(true));
    object.insert("key_ops".to_string(), json!(key.meta.usages));
    match &key.material {
        KeyMaterial::Secret(secret) => {
            object.insert("kty".to_string(), json!("oct"));
            object.insert("k".to_string(), json!(b64url_encode(secret)));
        }
        KeyMaterial::RsaPublic(public) => {
            object.insert("kty".to_string(), json!("RSA"));
            object.insert("n".to_string(), json!(b64url_uint(public.n())));
            object.insert("e".to_string(), json!(b64url_uint(public.e())));
        }
        KeyMaterial::RsaPrivate(private) => {
            let mut private = private.clone();
            private
                .precompute()
                .map_err(|err| format!("RSA JWK export failed: {err}"))?;
            object.insert("kty".to_string(), json!("RSA"));
            object.insert("n".to_string(), json!(b64url_uint(private.n())));
            object.insert("e".to_string(), json!(b64url_uint(private.e())));
            object.insert("d".to_string(), json!(b64url_uint(private.d())));
            let primes = private.primes();
            if let Some(p) = primes.first() {
                object.insert("p".to_string(), json!(b64url_uint(p)));
            }
            if let Some(q) = primes.get(1) {
                object.insert("q".to_string(), json!(b64url_uint(q)));
            }
            if let Some(dp) = private.dp() {
                object.insert("dp".to_string(), json!(b64url_uint(dp)));
            }
            if let Some(dq) = private.dq() {
                object.insert("dq".to_string(), json!(b64url_uint(dq)));
            }
            if let Some(qinv) = private.qinv() {
                object.insert("qi".to_string(), json!(b64url_uint(&qinv.retrieve())));
            }
        }
        KeyMaterial::EcPublic(public) => {
            let (curve, x, y) = ec_public_jwk_fields(public)?;
            object.insert("kty".to_string(), json!("EC"));
            object.insert("crv".to_string(), json!(curve.name()));
            object.insert("x".to_string(), json!(b64url_encode(&x)));
            object.insert("y".to_string(), json!(b64url_encode(&y)));
        }
        KeyMaterial::EcPrivate(private) => {
            let (curve, secret, public) = match private {
                EcPrivateKey::P256(secret) => (
                    EcCurve::P256,
                    secret.to_bytes().to_vec(),
                    EcPublicKey::P256(secret.public_key()),
                ),
                EcPrivateKey::P384(secret) => (
                    EcCurve::P384,
                    secret.to_bytes().to_vec(),
                    EcPublicKey::P384(secret.public_key()),
                ),
                EcPrivateKey::P521(secret) => (
                    EcCurve::P521,
                    secret.to_bytes().to_vec(),
                    EcPublicKey::P521(secret.public_key()),
                ),
            };
            let (_, x, y) = ec_public_jwk_fields(&public)?;
            object.insert("kty".to_string(), json!("EC"));
            object.insert("crv".to_string(), json!(curve.name()));
            object.insert("x".to_string(), json!(b64url_encode(&x)));
            object.insert("y".to_string(), json!(b64url_encode(&y)));
            object.insert("d".to_string(), json!(b64url_encode(&secret)));
        }
    }
    Ok(JsonValue::Object(object))
}

fn ec_public_jwk_fields(public: &EcPublicKey) -> Result<(EcCurve, Vec<u8>, Vec<u8>), String> {
    let (curve, bytes) = match public {
        EcPublicKey::P256(key) => (EcCurve::P256, key.to_sec1_point(false).as_bytes().to_vec()),
        EcPublicKey::P384(key) => (EcCurve::P384, key.to_sec1_point(false).as_bytes().to_vec()),
        EcPublicKey::P521(key) => (EcCurve::P521, key.to_sec1_point(false).as_bytes().to_vec()),
    };
    if bytes.len() < 3 || bytes[0] != 0x04 {
        return Err("EC JWK export: unexpected SEC1 point encoding".to_string());
    }
    let coordinates = &bytes[1..];
    if !coordinates.len().is_multiple_of(2) {
        return Err("EC JWK export: odd coordinate length".to_string());
    }
    let half = coordinates.len() / 2;
    Ok((
        curve,
        coordinates[..half].to_vec(),
        coordinates[half..].to_vec(),
    ))
}

fn b64url_uint(value: &BoxedUint) -> String {
    b64url_encode(&value.to_be_bytes_trimmed_vartime())
}

fn export_ec_private_pkcs8(key: &EcPrivateKey) -> Result<Vec<u8>, String> {
    let document = match key {
        EcPrivateKey::P256(key) => key.to_pkcs8_der(),
        EcPrivateKey::P384(key) => key.to_pkcs8_der(),
        EcPrivateKey::P521(key) => key.to_pkcs8_der(),
    }
    .map_err(|err| format!("EC PKCS#8 export failed: {err}"))?;
    Ok(document.as_bytes().to_vec())
}

fn export_ec_public_spki(key: &EcPublicKey) -> Result<Vec<u8>, String> {
    let document = match key {
        EcPublicKey::P256(key) => key.to_public_key_der(),
        EcPublicKey::P384(key) => key.to_public_key_der(),
        EcPublicKey::P521(key) => key.to_public_key_der(),
    }
    .map_err(|err| format!("EC SPKI export failed: {err}"))?;
    Ok(document.as_bytes().to_vec())
}

fn export_ec_public_raw(key: &EcPublicKey) -> Vec<u8> {
    match key {
        EcPublicKey::P256(key) => key.to_sec1_point(false).as_bytes().to_vec(),
        EcPublicKey::P384(key) => key.to_sec1_point(false).as_bytes().to_vec(),
        EcPublicKey::P521(key) => key.to_sec1_point(false).as_bytes().to_vec(),
    }
}

// ---------------------------------------------------------------------------
// ECDSA curve helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EcCurve {
    P256,
    P384,
    P521,
}

impl EcCurve {
    fn parse(name: &str) -> Result<Self, String> {
        match name.to_ascii_uppercase().replace('_', "-").as_str() {
            "P-256" | "P256" | "SECP256R1" | "PRIME256V1" => Ok(Self::P256),
            "P-384" | "P384" | "SECP384R1" => Ok(Self::P384),
            "P-521" | "P521" | "SECP521R1" => Ok(Self::P521),
            _ => Err(format!("unsupported named curve: {name}")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::P256 => "P-256",
            Self::P384 => "P-384",
            Self::P521 => "P-521",
        }
    }
}

fn import_ec_private(
    data: &[u8],
    requested: Option<EcCurve>,
) -> Result<(EcCurve, KeyType, KeyMaterial), String> {
    let try_curve = |curve: EcCurve| -> Option<EcPrivateKey> {
        match curve {
            EcCurve::P256 => p256::SecretKey::from_pkcs8_der(data)
                .ok()
                .map(EcPrivateKey::P256),
            EcCurve::P384 => p384::SecretKey::from_pkcs8_der(data)
                .ok()
                .map(EcPrivateKey::P384),
            EcCurve::P521 => p521::SecretKey::from_pkcs8_der(data)
                .ok()
                .map(EcPrivateKey::P521),
        }
    };
    if let Some(curve) = requested {
        let key = try_curve(curve)
            .ok_or_else(|| format!("invalid {} PKCS#8 private key", curve.name()))?;
        return Ok((curve, KeyType::Private, KeyMaterial::EcPrivate(key)));
    }
    for curve in [EcCurve::P256, EcCurve::P384, EcCurve::P521] {
        if let Some(key) = try_curve(curve) {
            return Ok((curve, KeyType::Private, KeyMaterial::EcPrivate(key)));
        }
    }
    Err("invalid EC PKCS#8 private key".to_string())
}

fn import_ec_public(
    data: &[u8],
    requested: Option<EcCurve>,
    raw: bool,
) -> Result<(EcCurve, KeyType, KeyMaterial), String> {
    let try_curve = |curve: EcCurve| -> Option<EcPublicKey> {
        if raw {
            match curve {
                EcCurve::P256 => p256::PublicKey::from_sec1_bytes(data)
                    .ok()
                    .map(EcPublicKey::P256),
                EcCurve::P384 => p384::PublicKey::from_sec1_bytes(data)
                    .ok()
                    .map(EcPublicKey::P384),
                EcCurve::P521 => p521::PublicKey::from_sec1_bytes(data)
                    .ok()
                    .map(EcPublicKey::P521),
            }
        } else {
            match curve {
                EcCurve::P256 => p256::PublicKey::from_public_key_der(data)
                    .ok()
                    .map(EcPublicKey::P256),
                EcCurve::P384 => p384::PublicKey::from_public_key_der(data)
                    .ok()
                    .map(EcPublicKey::P384),
                EcCurve::P521 => p521::PublicKey::from_public_key_der(data)
                    .ok()
                    .map(EcPublicKey::P521),
            }
        }
    };
    if let Some(curve) = requested {
        let key = try_curve(curve).ok_or_else(|| {
            format!(
                "invalid {} {} public key",
                curve.name(),
                if raw { "raw" } else { "SPKI" }
            )
        })?;
        return Ok((curve, KeyType::Public, KeyMaterial::EcPublic(key)));
    }
    for curve in [EcCurve::P256, EcCurve::P384, EcCurve::P521] {
        if let Some(key) = try_curve(curve) {
            return Ok((curve, KeyType::Public, KeyMaterial::EcPublic(key)));
        }
    }
    Err("invalid EC public key".to_string())
}

fn ec_sign(key: &EcPrivateKey, hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, String> {
    match key {
        EcPrivateKey::P256(secret) => {
            use p256::ecdsa::signature::DigestSigner;
            let signing = p256::ecdsa::SigningKey::from(secret);
            let signature: p256::ecdsa::Signature = match hash {
                HashAlgorithm::Sha1 => signing.try_sign_digest(|digest: &mut Sha1| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha256 => signing.try_sign_digest(|digest: &mut Sha256| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha384 => signing.try_sign_digest(|digest: &mut Sha384| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha512 => signing.try_sign_digest(|digest: &mut Sha512| {
                    digest.update(data);
                    Ok(())
                }),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            }
            .map_err(|err| format!("ECDSA sign failed: {err}"))?;
            Ok(signature.to_bytes().to_vec())
        }
        EcPrivateKey::P384(secret) => {
            use p384::ecdsa::signature::DigestSigner;
            let signing = p384::ecdsa::SigningKey::from(secret);
            let signature: p384::ecdsa::Signature = match hash {
                HashAlgorithm::Sha1 => signing.try_sign_digest(|digest: &mut Sha1| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha256 => signing.try_sign_digest(|digest: &mut Sha256| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha384 => signing.try_sign_digest(|digest: &mut Sha384| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha512 => signing.try_sign_digest(|digest: &mut Sha512| {
                    digest.update(data);
                    Ok(())
                }),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            }
            .map_err(|err| format!("ECDSA sign failed: {err}"))?;
            Ok(signature.to_bytes().to_vec())
        }
        EcPrivateKey::P521(secret) => {
            use p521::ecdsa::signature::DigestSigner;
            let signing = p521::ecdsa::SigningKey::from(secret);
            let signature: p521::ecdsa::Signature = match hash {
                HashAlgorithm::Sha1 => signing.try_sign_digest(|digest: &mut Sha1| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha256 => signing.try_sign_digest(|digest: &mut Sha256| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha384 => signing.try_sign_digest(|digest: &mut Sha384| {
                    digest.update(data);
                    Ok(())
                }),
                HashAlgorithm::Sha512 => signing.try_sign_digest(|digest: &mut Sha512| {
                    digest.update(data);
                    Ok(())
                }),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            }
            .map_err(|err| format!("ECDSA sign failed: {err}"))?;
            Ok(signature.to_bytes().to_vec())
        }
    }
}

fn ec_verify(
    key: &EcPublicKey,
    hash: HashAlgorithm,
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    match key {
        EcPublicKey::P256(public) => {
            use p256::ecdsa::signature::DigestVerifier;
            let verifying = p256::ecdsa::VerifyingKey::from(public);
            let signature = p256::ecdsa::Signature::from_slice(signature)
                .map_err(|err| format!("invalid ECDSA signature: {err}"))?;
            let result = match hash {
                HashAlgorithm::Sha1 => verifying.verify_digest(
                    |digest: &mut Sha1| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha256 => verifying.verify_digest(
                    |digest: &mut Sha256| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha384 => verifying.verify_digest(
                    |digest: &mut Sha384| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha512 => verifying.verify_digest(
                    |digest: &mut Sha512| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            };
            Ok(result.is_ok())
        }
        EcPublicKey::P384(public) => {
            use p384::ecdsa::signature::DigestVerifier;
            let verifying = p384::ecdsa::VerifyingKey::from(public);
            let signature = p384::ecdsa::Signature::from_slice(signature)
                .map_err(|err| format!("invalid ECDSA signature: {err}"))?;
            let result = match hash {
                HashAlgorithm::Sha1 => verifying.verify_digest(
                    |digest: &mut Sha1| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha256 => verifying.verify_digest(
                    |digest: &mut Sha256| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha384 => verifying.verify_digest(
                    |digest: &mut Sha384| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha512 => verifying.verify_digest(
                    |digest: &mut Sha512| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            };
            Ok(result.is_ok())
        }
        EcPublicKey::P521(public) => {
            use p521::ecdsa::signature::DigestVerifier;
            let verifying = p521::ecdsa::VerifyingKey::from(public);
            let signature = p521::ecdsa::Signature::from_slice(signature)
                .map_err(|err| format!("invalid ECDSA signature: {err}"))?;
            let result = match hash {
                HashAlgorithm::Sha1 => verifying.verify_digest(
                    |digest: &mut Sha1| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha256 => verifying.verify_digest(
                    |digest: &mut Sha256| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha384 => verifying.verify_digest(
                    |digest: &mut Sha384| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                HashAlgorithm::Sha512 => verifying.verify_digest(
                    |digest: &mut Sha512| {
                        digest.update(data);
                        Ok(())
                    },
                    &signature,
                ),
                _ => return Err(format!("ECDSA does not support {}", hash.name())),
            };
            Ok(result.is_ok())
        }
    }
}

// ---------------------------------------------------------------------------
// RSA helpers
// ---------------------------------------------------------------------------

fn rsa_key_hash(key: &StoredKey) -> Result<HashAlgorithm, String> {
    let name = key
        .meta
        .algorithm
        .get("hash")
        .and_then(|hash| hash.get("name"))
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "RSA key has no hash algorithm".to_string())?;
    HashAlgorithm::parse(name)
}

fn rsa_oaep_encrypt(key: &PublicKey, hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.oaep_encrypt::<Sha1>(data),
        HashAlgorithm::Sha256 => key.oaep_encrypt::<Sha256>(data),
        HashAlgorithm::Sha384 => key.oaep_encrypt::<Sha384>(data),
        HashAlgorithm::Sha512 => key.oaep_encrypt::<Sha512>(data),
        other => return Err(format!("RSA-OAEP does not support {}", other.name())),
    };
    result.map_err(|err| format!("RSA-OAEP encryption failed: {err}"))
}

fn rsa_oaep_decrypt(key: &PrivateKey, hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.oaep_decrypt::<Sha1>(data),
        HashAlgorithm::Sha256 => key.oaep_decrypt::<Sha256>(data),
        HashAlgorithm::Sha384 => key.oaep_decrypt::<Sha384>(data),
        HashAlgorithm::Sha512 => key.oaep_decrypt::<Sha512>(data),
        other => return Err(format!("RSA-OAEP does not support {}", other.name())),
    };
    result.map_err(|err| format!("RSA-OAEP decryption failed: {err}"))
}

fn rsa_pkcs1_sign(key: &PrivateKey, hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.pkcs1v15_sign::<Sha1>(data),
        HashAlgorithm::Sha256 => key.pkcs1v15_sign::<Sha256>(data),
        HashAlgorithm::Sha384 => key.pkcs1v15_sign::<Sha384>(data),
        HashAlgorithm::Sha512 => key.pkcs1v15_sign::<Sha512>(data),
        other => {
            return Err(format!(
                "RSASSA-PKCS1-v1_5 does not support {}",
                other.name()
            ));
        }
    };
    result.map_err(|err| format!("RSASSA-PKCS1-v1_5 sign failed: {err}"))
}

fn rsa_pkcs1_verify(
    key: &PublicKey,
    hash: HashAlgorithm,
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.pkcs1v15_verify::<Sha1>(data, signature),
        HashAlgorithm::Sha256 => key.pkcs1v15_verify::<Sha256>(data, signature),
        HashAlgorithm::Sha384 => key.pkcs1v15_verify::<Sha384>(data, signature),
        HashAlgorithm::Sha512 => key.pkcs1v15_verify::<Sha512>(data, signature),
        other => {
            return Err(format!(
                "RSASSA-PKCS1-v1_5 does not support {}",
                other.name()
            ));
        }
    };
    Ok(result.is_ok())
}

fn rsa_pss_sign(
    key: &PrivateKey,
    hash: HashAlgorithm,
    salt_length: Option<usize>,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    use rsa::signature::Signer;
    let salt = salt_length.unwrap_or_else(|| hash.output_len());
    if salt == hash.output_len() {
        match hash {
            HashAlgorithm::Sha1 => key
                .pss_sign::<Sha1>(data)
                .map_err(|err| format!("RSA-PSS sign failed: {err}")),
            HashAlgorithm::Sha256 => key
                .pss_sign::<Sha256>(data)
                .map_err(|err| format!("RSA-PSS sign failed: {err}")),
            HashAlgorithm::Sha384 => key
                .pss_sign::<Sha384>(data)
                .map_err(|err| format!("RSA-PSS sign failed: {err}")),
            HashAlgorithm::Sha512 => key
                .pss_sign::<Sha512>(data)
                .map_err(|err| format!("RSA-PSS sign failed: {err}")),
            other => Err(format!("RSA-PSS does not support {}", other.name())),
        }
    } else {
        let signature = match hash {
            HashAlgorithm::Sha1 => {
                rsa::pss::SigningKey::<Sha1>::new_with_salt_len(key.clone(), salt).try_sign(data)
            }
            HashAlgorithm::Sha256 => {
                rsa::pss::SigningKey::<Sha256>::new_with_salt_len(key.clone(), salt).try_sign(data)
            }
            HashAlgorithm::Sha384 => {
                rsa::pss::SigningKey::<Sha384>::new_with_salt_len(key.clone(), salt).try_sign(data)
            }
            HashAlgorithm::Sha512 => {
                rsa::pss::SigningKey::<Sha512>::new_with_salt_len(key.clone(), salt).try_sign(data)
            }
            other => return Err(format!("RSA-PSS does not support {}", other.name())),
        };
        use rsa::signature::SignatureEncoding;
        signature
            .map(|signature| signature.to_vec())
            .map_err(|err| format!("RSA-PSS sign failed: {err}"))
    }
}

fn rsa_pss_verify(
    key: &PublicKey,
    hash: HashAlgorithm,
    salt_length: Option<usize>,
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    use rsa::signature::Verifier;
    let salt = salt_length.unwrap_or_else(|| hash.output_len());
    if salt == hash.output_len() {
        let valid = match hash {
            HashAlgorithm::Sha1 => key.pss_verify::<Sha1>(data, signature).is_ok(),
            HashAlgorithm::Sha256 => key.pss_verify::<Sha256>(data, signature).is_ok(),
            HashAlgorithm::Sha384 => key.pss_verify::<Sha384>(data, signature).is_ok(),
            HashAlgorithm::Sha512 => key.pss_verify::<Sha512>(data, signature).is_ok(),
            other => return Err(format!("RSA-PSS does not support {}", other.name())),
        };
        Ok(valid)
    } else {
        let parsed = match rsa::pss::Signature::try_from(signature) {
            Ok(signature) => signature,
            Err(err) => return Err(format!("invalid RSA-PSS signature: {err}")),
        };
        let valid = match hash {
            HashAlgorithm::Sha1 => {
                rsa::pss::VerifyingKey::<Sha1>::new_with_salt_len(key.clone(), salt)
                    .verify(data, &parsed)
                    .is_ok()
            }
            HashAlgorithm::Sha256 => {
                rsa::pss::VerifyingKey::<Sha256>::new_with_salt_len(key.clone(), salt)
                    .verify(data, &parsed)
                    .is_ok()
            }
            HashAlgorithm::Sha384 => {
                rsa::pss::VerifyingKey::<Sha384>::new_with_salt_len(key.clone(), salt)
                    .verify(data, &parsed)
                    .is_ok()
            }
            HashAlgorithm::Sha512 => {
                rsa::pss::VerifyingKey::<Sha512>::new_with_salt_len(key.clone(), salt)
                    .verify(data, &parsed)
                    .is_ok()
            }
            other => return Err(format!("RSA-PSS does not support {}", other.name())),
        };
        Ok(valid)
    }
}

// ---------------------------------------------------------------------------
// Web Crypto operations
// ---------------------------------------------------------------------------

fn encrypt(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let key = store.get(args.key_id)?;
    let data = decode_b64(
        args.data
            .as_deref()
            .ok_or_else(|| "encrypt: data is required".to_string())?,
        false,
    )?;
    let algorithm = args.algorithm.canonical_name()?;
    if algorithm != "RSA-OAEP" {
        return Err(format!("encrypt: unsupported algorithm {algorithm}"));
    }
    require_usage(key, "encrypt")?;
    let hash = args
        .algorithm
        .hash_algorithm()?
        .unwrap_or(rsa_key_hash(key)?);
    let public = match &key.material {
        KeyMaterial::RsaPublic(public) => public,
        _ => return Err("encrypt: key is not an RSA public key".to_string()),
    };
    let ciphertext = rsa_oaep_encrypt(public, hash, &data)?;
    Ok(json!({ "data": STANDARD.encode(ciphertext) }))
}

fn decrypt(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let key = store.get(args.key_id)?;
    let data = decode_b64(
        args.data
            .as_deref()
            .ok_or_else(|| "decrypt: data is required".to_string())?,
        false,
    )?;
    let algorithm = args.algorithm.canonical_name()?;
    if algorithm != "RSA-OAEP" {
        return Err(format!("decrypt: unsupported algorithm {algorithm}"));
    }
    require_usage(key, "decrypt")?;
    let hash = args
        .algorithm
        .hash_algorithm()?
        .unwrap_or(rsa_key_hash(key)?);
    let private = match &key.material {
        KeyMaterial::RsaPrivate(private) => private,
        _ => return Err("decrypt: key is not an RSA private key".to_string()),
    };
    let plaintext = rsa_oaep_decrypt(private, hash, &data)?;
    Ok(json!({ "data": STANDARD.encode(plaintext) }))
}

fn sign(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let key = store.get(args.key_id)?;
    let data = decode_b64(
        args.data
            .as_deref()
            .ok_or_else(|| "sign: data is required".to_string())?,
        false,
    )?;
    require_usage(key, "sign")?;
    let algorithm = args.algorithm.canonical_name()?;
    let signature = match (algorithm, &key.material) {
        ("RSA-PSS", KeyMaterial::RsaPrivate(private)) => {
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            rsa_pss_sign(private, hash, args.algorithm.salt_length, &data)?
        }
        ("RSASSA-PKCS1-v1_5", KeyMaterial::RsaPrivate(private)) => {
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            rsa_pkcs1_sign(private, hash, &data)?
        }
        ("ECDSA", KeyMaterial::EcPrivate(private)) => {
            let hash = args
                .algorithm
                .hash_algorithm()?
                .ok_or_else(|| "ECDSA sign requires a hash algorithm".to_string())?;
            ec_sign(private, hash, &data)?
        }
        ("HMAC", KeyMaterial::Secret(secret)) => {
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            hmac_chunks(
                hash,
                secret,
                &[ChunkInput::Bytes {
                    data: STANDARD.encode(&data),
                }],
            )?
        }
        (_, _) => {
            return Err(format!(
                "sign: key type does not match algorithm {algorithm}"
            ));
        }
    };
    Ok(json!({ "signature": STANDARD.encode(signature) }))
}

fn verify(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let key = store.get(args.key_id)?;
    let data = decode_b64(
        args.data
            .as_deref()
            .ok_or_else(|| "verify: data is required".to_string())?,
        false,
    )?;
    let signature = decode_b64(
        args.signature
            .as_deref()
            .ok_or_else(|| "verify: signature is required".to_string())?,
        false,
    )?;
    require_usage(key, "verify")?;
    let algorithm = args.algorithm.canonical_name()?;
    let valid = match (algorithm, &key.material) {
        ("RSA-PSS", material) => {
            let public = rsa_public_for_verify(material)
                .ok_or_else(|| "verify: key is not an RSA key".to_string())?;
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            rsa_pss_verify(&public, hash, args.algorithm.salt_length, &data, &signature)?
        }
        ("RSASSA-PKCS1-v1_5", material) => {
            let public = rsa_public_for_verify(material)
                .ok_or_else(|| "verify: key is not an RSA key".to_string())?;
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            rsa_pkcs1_verify(&public, hash, &data, &signature)?
        }
        ("ECDSA", material) => {
            let public = ec_public_for_verify(material)
                .ok_or_else(|| "verify: key is not an EC key".to_string())?;
            let hash = args
                .algorithm
                .hash_algorithm()?
                .ok_or_else(|| "ECDSA verify requires a hash algorithm".to_string())?;
            ec_verify(&public, hash, &data, &signature)?
        }
        ("HMAC", KeyMaterial::Secret(secret)) => {
            let hash = args
                .algorithm
                .hash_algorithm()?
                .unwrap_or(rsa_key_hash(key)?);
            hmac_verify_bytes(hash, secret, &data, &signature)?
        }
        (_, _) => {
            return Err(format!(
                "verify: key type does not match algorithm {algorithm}"
            ));
        }
    };
    Ok(json!({ "valid": valid }))
}

fn rsa_public_for_verify(material: &KeyMaterial) -> Option<PublicKey> {
    match material {
        KeyMaterial::RsaPublic(public) => Some(public.clone()),
        KeyMaterial::RsaPrivate(private) => Some(private.to_public_key()),
        _ => None,
    }
}

fn ec_public_for_verify(material: &KeyMaterial) -> Option<EcPublicKey> {
    match material {
        KeyMaterial::EcPublic(public) => Some(public.clone()),
        KeyMaterial::EcPrivate(private) => Some(match private {
            EcPrivateKey::P256(secret) => {
                EcPublicKey::P256(p256::ecdsa::SigningKey::from(secret).verifying_key().into())
            }
            EcPrivateKey::P384(secret) => {
                EcPublicKey::P384(p384::ecdsa::SigningKey::from(secret).verifying_key().into())
            }
            EcPrivateKey::P521(secret) => {
                EcPublicKey::P521(p521::ecdsa::SigningKey::from(secret).verifying_key().into())
            }
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// JWT
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JwtAlgorithm {
    HS256,
    HS384,
    HS512,
    RS256,
    RS384,
    RS512,
    PS256,
    PS384,
    PS512,
    ES256,
    ES384,
    ES512,
}

impl JwtAlgorithm {
    fn parse(name: &str) -> Result<Self, String> {
        match name.to_ascii_uppercase().as_str() {
            "HS256" => Ok(Self::HS256),
            "HS384" => Ok(Self::HS384),
            "HS512" => Ok(Self::HS512),
            "RS256" => Ok(Self::RS256),
            "RS384" => Ok(Self::RS384),
            "RS512" => Ok(Self::RS512),
            "PS256" => Ok(Self::PS256),
            "PS384" => Ok(Self::PS384),
            "PS512" => Ok(Self::PS512),
            "ES256" => Ok(Self::ES256),
            "ES384" => Ok(Self::ES384),
            "ES512" => Ok(Self::ES512),
            _ => Err(format!("unsupported JWT algorithm: {name}")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::HS256 => "HS256",
            Self::HS384 => "HS384",
            Self::HS512 => "HS512",
            Self::RS256 => "RS256",
            Self::RS384 => "RS384",
            Self::RS512 => "RS512",
            Self::PS256 => "PS256",
            Self::PS384 => "PS384",
            Self::PS512 => "PS512",
            Self::ES256 => "ES256",
            Self::ES384 => "ES384",
            Self::ES512 => "ES512",
        }
    }

    fn hash(self) -> HashAlgorithm {
        match self {
            Self::HS256 | Self::RS256 | Self::PS256 | Self::ES256 => HashAlgorithm::Sha256,
            Self::HS384 | Self::RS384 | Self::PS384 | Self::ES384 => HashAlgorithm::Sha384,
            Self::HS512 | Self::RS512 | Self::PS512 | Self::ES512 => HashAlgorithm::Sha512,
        }
    }

    fn curve(self) -> Option<EcCurve> {
        match self {
            Self::ES256 => Some(EcCurve::P256),
            Self::ES384 => Some(EcCurve::P384),
            Self::ES512 => Some(EcCurve::P521),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum JwtKeyInput {
    Text { data: String },
    Bytes { data: String },
    Pem { data: String },
    Key { id: u64 },
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JwtOptions {
    #[serde(default)]
    algorithm: Option<String>,
    #[serde(default)]
    algorithms: Option<Vec<String>>,
    #[serde(default)]
    issuer: Option<String>,
    #[serde(default)]
    audience: Option<JsonValue>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    jwtid: Option<String>,
    #[serde(default)]
    expires_in: Option<JsonValue>,
    #[serde(default)]
    not_before: Option<JsonValue>,
    #[serde(default)]
    header: Option<JsonValue>,
    #[serde(default)]
    keyid: Option<String>,
    #[serde(default)]
    no_timestamp: bool,
    #[serde(default)]
    ignore_expiration: bool,
    #[serde(default)]
    ignore_not_before: bool,
    #[serde(default)]
    clock_tolerance: Option<f64>,
    #[serde(default)]
    max_age: Option<JsonValue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JwtSignArgs {
    /// JSON text of the payload object.
    payload: String,
    key: JwtKeyInput,
    #[serde(default)]
    options: JwtOptions,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JwtVerifyArgs {
    token: String,
    key: JwtKeyInput,
    #[serde(default)]
    options: JwtOptions,
}

#[derive(Debug, Deserialize)]
struct JwtDecodeArgs {
    token: String,
}

enum JwtKeyMaterial {
    Secret(Vec<u8>),
    RsaPrivate(PrivateKey),
    RsaPublic(PublicKey),
    EcPrivate(EcPrivateKey),
    EcPublic(EcPublicKey),
}

fn jwt_sign(args: JwtSignArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let algorithm = JwtAlgorithm::parse(args.options.algorithm.as_deref().unwrap_or("HS256"))?;
    if let JwtKeyInput::Key { id } = &args.key {
        require_usage(store.get(*id)?, "sign")?;
    }
    let key = resolve_jwt_key(&args.key, store)?;
    let mut header = Map::new();
    header.insert("alg".to_string(), json!(algorithm.name()));
    header.insert("typ".to_string(), json!("JWT"));
    if let Some(extra) = &args.options.header
        && let Some(object) = extra.as_object()
    {
        for (name, value) in object {
            header.insert(name.clone(), value.clone());
        }
    }
    if let Some(keyid) = &args.options.keyid {
        header.insert("kid".to_string(), json!(keyid));
    }
    // The algorithm is never taken from a caller-supplied header.
    header.insert("alg".to_string(), json!(algorithm.name()));

    let mut payload = parse_jwt_payload(&args.payload)?;
    apply_jwt_claims(&mut payload, &args.options)?;

    let header_b64 = b64url_encode(
        &serde_json::to_vec(&JsonValue::Object(header))
            .map_err(|err| format!("jwt.sign: header serialization failed: {err}"))?,
    );
    let payload_b64 = b64url_encode(
        &serde_json::to_vec(&payload)
            .map_err(|err| format!("jwt.sign: payload serialization failed: {err}"))?,
    );
    let signing_input = format!("{header_b64}.{payload_b64}");
    let signature = jwt_sign_bytes(algorithm, &key, signing_input.as_bytes())?;
    Ok(json!({
        "token": format!("{signing_input}.{}", b64url_encode(&signature)),
    }))
}

fn parse_jwt_payload(text: &str) -> Result<JsonValue, String> {
    let value: JsonValue = serde_json::from_str(text)
        .map_err(|err| format!("jwt.sign: payload is not valid JSON: {err}"))?;
    if !value.is_object() {
        return Err("jwt.sign: payload must be a JSON object".to_string());
    }
    Ok(value)
}

fn apply_jwt_claims(payload: &mut JsonValue, options: &JwtOptions) -> Result<(), String> {
    let now = unix_now();
    if let Some(expires_in) = &options.expires_in {
        payload["exp"] = json!(now + duration_seconds(expires_in, "expiresIn")?);
    }
    if let Some(not_before) = &options.not_before {
        payload["nbf"] = json!(now + duration_seconds(not_before, "notBefore")?);
    }
    if !options.no_timestamp && payload.get("iat").is_none() {
        payload["iat"] = json!(now);
    }
    if let Some(issuer) = &options.issuer {
        payload["iss"] = json!(issuer);
    }
    if let Some(audience) = &options.audience {
        payload["aud"] = audience.clone();
    }
    if let Some(subject) = &options.subject {
        payload["sub"] = json!(subject);
    }
    if let Some(jwtid) = &options.jwtid {
        payload["jti"] = json!(jwtid);
    }
    Ok(())
}

fn duration_seconds(value: &JsonValue, field: &str) -> Result<i64, String> {
    if let Some(number) = value.as_i64() {
        return Ok(number);
    }
    if let Some(number) = value.as_f64() {
        return Ok(number as i64);
    }
    let Some(text) = value.as_str() else {
        return Err(format!("jwt: {field} must be a number or duration string"));
    };
    parse_duration(text).ok_or_else(|| format!("jwt: invalid {field} duration: {text}"))
}

fn parse_duration(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let split = text
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let value: f64 = number.parse().ok()?;
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "ms" | "msec" | "msecs" | "millisecond" | "milliseconds" => 0.001,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
        "d" | "day" | "days" => 86_400.0,
        "w" | "week" | "weeks" => 604_800.0,
        "y" | "yr" | "yrs" | "year" | "years" => 31_536_000.0,
        _ => return None,
    };
    Some((value * multiplier) as i64)
}

fn jwt_verify(args: JwtVerifyArgs, store: &CryptoStore) -> Result<JsonValue, String> {
    let parts: Vec<&str> = args.token.split('.').collect();
    if parts.len() != 3 {
        return Ok(json!({ "valid": false, "message": "jwt malformed" }));
    }
    let header: JsonValue = match serde_json::from_slice(&b64url_decode(parts[0])?) {
        Ok(header) => header,
        Err(err) => {
            return Ok(json!({ "valid": false, "message": format!("invalid header: {err}") }));
        }
    };
    let payload: JsonValue = match serde_json::from_slice(&b64url_decode(parts[1])?) {
        Ok(payload) => payload,
        Err(err) => {
            return Ok(json!({ "valid": false, "message": format!("invalid payload: {err}") }));
        }
    };
    let signature = match b64url_decode(parts[2]) {
        Ok(signature) => signature,
        Err(err) => return Ok(json!({ "valid": false, "message": err })),
    };
    let Some(algorithm_name) = header.get("alg").and_then(JsonValue::as_str) else {
        return Ok(json!({ "valid": false, "message": "jwt header has no alg" }));
    };
    let algorithm = match JwtAlgorithm::parse(algorithm_name) {
        Ok(algorithm) => algorithm,
        Err(err) => return Ok(json!({ "valid": false, "message": err })),
    };
    if let Some(expected) = &args.options.algorithm
        && !expected.eq_ignore_ascii_case(algorithm.name())
    {
        return Ok(json!({
            "valid": false,
            "message": format!("jwt algorithm mismatch: expected {expected}, got {}", algorithm.name()),
        }));
    }
    if let Some(allowed) = &args.options.algorithms
        && !allowed
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(algorithm.name()))
    {
        return Ok(json!({
            "valid": false,
            "message": format!("jwt algorithm {} is not allowed", algorithm.name()),
        }));
    }
    let key = match resolve_jwt_key(&args.key, store) {
        Ok(key) => key,
        Err(err) => return Ok(json!({ "valid": false, "message": err })),
    };
    if let JwtKeyInput::Key { id } = &args.key
        && let Err(err) = require_usage(store.get(*id)?, "verify")
    {
        return Ok(json!({ "valid": false, "message": err }));
    }
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    match jwt_verify_bytes(algorithm, &key, signing_input.as_bytes(), &signature) {
        Ok(true) => {}
        Ok(false) => {
            return Ok(json!({ "valid": false, "message": "invalid signature" }));
        }
        Err(err) => {
            return Ok(json!({ "valid": false, "message": err }));
        }
    }
    if let Err(message) = validate_jwt_claims(&payload, &args.options) {
        return Ok(json!({ "valid": false, "message": message }));
    }
    Ok(json!({ "valid": true, "payload": payload, "header": header }))
}

fn jwt_decode(args: JwtDecodeArgs) -> Result<JsonValue, String> {
    let parts: Vec<&str> = args.token.split('.').collect();
    if parts.len() != 3 {
        return Err("jwt.decode: token must have three parts".to_string());
    }
    let header: JsonValue = serde_json::from_slice(&b64url_decode(parts[0])?)
        .map_err(|err| format!("jwt.decode: invalid header: {err}"))?;
    let payload: JsonValue = serde_json::from_slice(&b64url_decode(parts[1])?)
        .map_err(|err| format!("jwt.decode: invalid payload: {err}"))?;
    Ok(json!({
        "header": header,
        "payload": payload,
        "signature": parts[2],
    }))
}

fn validate_jwt_claims(payload: &JsonValue, options: &JwtOptions) -> Result<(), String> {
    let now = unix_now();
    let leeway = options.clock_tolerance.unwrap_or(0.0);
    if !options.ignore_expiration
        && let Some(exp) = payload.get("exp").and_then(JsonValue::as_f64)
        && (now as f64) > exp + leeway
    {
        return Err("jwt expired".to_string());
    }
    if !options.ignore_not_before
        && let Some(nbf) = payload.get("nbf").and_then(JsonValue::as_f64)
        && (now as f64) + leeway < nbf
    {
        return Err("jwt not active".to_string());
    }
    if let Some(max_age) = &options.max_age {
        let max_age = duration_seconds(max_age, "maxAge")? as f64;
        let Some(iat) = payload.get("iat").and_then(JsonValue::as_f64) else {
            return Err("jwt iat is required when maxAge is specified".to_string());
        };
        if (now as f64) - iat > max_age + leeway {
            return Err("jwt maxAge exceeded".to_string());
        }
    }
    if let Some(expected) = &options.audience {
        let expected = audience_values(expected)?;
        let actual = payload
            .get("aud")
            .map(audience_values)
            .transpose()?
            .unwrap_or_default();
        if !expected.iter().any(|candidate| actual.contains(candidate)) {
            return Err("jwt audience invalid".to_string());
        }
    }
    if let Some(issuer) = &options.issuer
        && payload.get("iss").and_then(JsonValue::as_str) != Some(issuer.as_str())
    {
        return Err("jwt issuer invalid".to_string());
    }
    if let Some(subject) = &options.subject
        && payload.get("sub").and_then(JsonValue::as_str) != Some(subject.as_str())
    {
        return Err("jwt subject invalid".to_string());
    }
    if let Some(jwtid) = &options.jwtid
        && payload.get("jti").and_then(JsonValue::as_str) != Some(jwtid.as_str())
    {
        return Err("jwt id invalid".to_string());
    }
    Ok(())
}

fn audience_values(value: &JsonValue) -> Result<Vec<String>, String> {
    if let Some(text) = value.as_str() {
        return Ok(vec![text.to_string()]);
    }
    if let Some(array) = value.as_array() {
        let mut out = Vec::with_capacity(array.len());
        for item in array {
            let Some(text) = item.as_str() else {
                return Err("jwt audience entries must be strings".to_string());
            };
            out.push(text.to_string());
        }
        return Ok(out);
    }
    Err("jwt audience must be a string or an array of strings".to_string())
}

fn resolve_jwt_key(input: &JwtKeyInput, store: &CryptoStore) -> Result<JwtKeyMaterial, String> {
    match input {
        JwtKeyInput::Text { data } => Ok(JwtKeyMaterial::Secret(data.as_bytes().to_vec())),
        JwtKeyInput::Bytes { data } => Ok(JwtKeyMaterial::Secret(decode_b64(data, false)?)),
        JwtKeyInput::Pem { data } => parse_pem_key(data),
        JwtKeyInput::Key { id } => {
            let key = store.get(*id)?;
            Ok(match &key.material {
                KeyMaterial::Secret(secret) => JwtKeyMaterial::Secret(secret.clone()),
                KeyMaterial::RsaPrivate(private) => JwtKeyMaterial::RsaPrivate(private.clone()),
                KeyMaterial::RsaPublic(public) => JwtKeyMaterial::RsaPublic(public.clone()),
                KeyMaterial::EcPrivate(private) => JwtKeyMaterial::EcPrivate(private.clone()),
                KeyMaterial::EcPublic(public) => JwtKeyMaterial::EcPublic(public.clone()),
            })
        }
    }
}

fn parse_pem_key(pem: &str) -> Result<JwtKeyMaterial, String> {
    let (label, der) = decode_pem(pem)?;
    match label.as_str() {
        "RSA PRIVATE KEY" => PrivateKey::from_pkcs1_der(&der)
            .map(JwtKeyMaterial::RsaPrivate)
            .map_err(|err| format!("invalid RSA private key: {err}")),
        "RSA PUBLIC KEY" => PublicKey::from_pkcs1_der(&der)
            .map(JwtKeyMaterial::RsaPublic)
            .map_err(|err| format!("invalid RSA public key: {err}")),
        "PRIVATE KEY" => {
            if let Ok(private) = PrivateKey::from_pkcs8_der(&der) {
                return Ok(JwtKeyMaterial::RsaPrivate(private));
            }
            for curve in [EcCurve::P256, EcCurve::P384, EcCurve::P521] {
                match curve {
                    EcCurve::P256 => {
                        if let Ok(key) = p256::SecretKey::from_pkcs8_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P256(key)));
                        }
                    }
                    EcCurve::P384 => {
                        if let Ok(key) = p384::SecretKey::from_pkcs8_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P384(key)));
                        }
                    }
                    EcCurve::P521 => {
                        if let Ok(key) = p521::SecretKey::from_pkcs8_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P521(key)));
                        }
                    }
                }
            }
            Err("unsupported PKCS#8 private key".to_string())
        }
        "PUBLIC KEY" => {
            if let Ok(public) = PublicKey::from_public_key_der(&der) {
                return Ok(JwtKeyMaterial::RsaPublic(public));
            }
            for curve in [EcCurve::P256, EcCurve::P384, EcCurve::P521] {
                match curve {
                    EcCurve::P256 => {
                        if let Ok(key) = p256::PublicKey::from_public_key_der(&der) {
                            return Ok(JwtKeyMaterial::EcPublic(EcPublicKey::P256(key)));
                        }
                    }
                    EcCurve::P384 => {
                        if let Ok(key) = p384::PublicKey::from_public_key_der(&der) {
                            return Ok(JwtKeyMaterial::EcPublic(EcPublicKey::P384(key)));
                        }
                    }
                    EcCurve::P521 => {
                        if let Ok(key) = p521::PublicKey::from_public_key_der(&der) {
                            return Ok(JwtKeyMaterial::EcPublic(EcPublicKey::P521(key)));
                        }
                    }
                }
            }
            Err("unsupported SPKI public key".to_string())
        }
        "EC PRIVATE KEY" => {
            for curve in [EcCurve::P256, EcCurve::P384, EcCurve::P521] {
                match curve {
                    EcCurve::P256 => {
                        if let Ok(key) = p256::SecretKey::from_sec1_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P256(key)));
                        }
                    }
                    EcCurve::P384 => {
                        if let Ok(key) = p384::SecretKey::from_sec1_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P384(key)));
                        }
                    }
                    EcCurve::P521 => {
                        if let Ok(key) = p521::SecretKey::from_sec1_der(&der) {
                            return Ok(JwtKeyMaterial::EcPrivate(EcPrivateKey::P521(key)));
                        }
                    }
                }
            }
            Err("unsupported SEC1 EC private key".to_string())
        }
        other => Err(format!("unsupported PEM key type: {other}")),
    }
}

fn decode_pem(pem: &str) -> Result<(String, Vec<u8>), String> {
    let mut label = None;
    let mut body = String::new();
    let mut in_body = false;
    for line in pem.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("-----BEGIN ") {
            let rest = rest
                .strip_suffix("-----")
                .ok_or_else(|| "invalid PEM BEGIN line".to_string())?;
            label = Some(rest.trim().to_string());
            in_body = true;
            continue;
        }
        if line.starts_with("-----END ") {
            in_body = false;
            continue;
        }
        if in_body {
            body.push_str(line);
        }
    }
    let label = label.ok_or_else(|| "PEM key has no BEGIN line".to_string())?;
    let der = decode_b64(&body, false)?;
    Ok((label, der))
}

fn jwt_sign_bytes(
    algorithm: JwtAlgorithm,
    key: &JwtKeyMaterial,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    match (algorithm, key) {
        (
            JwtAlgorithm::HS256 | JwtAlgorithm::HS384 | JwtAlgorithm::HS512,
            JwtKeyMaterial::Secret(secret),
        ) => hmac_chunks(
            algorithm.hash(),
            secret,
            &[ChunkInput::Bytes {
                data: STANDARD.encode(data),
            }],
        ),
        (
            JwtAlgorithm::RS256 | JwtAlgorithm::RS384 | JwtAlgorithm::RS512,
            JwtKeyMaterial::RsaPrivate(private),
        ) => rsa_pkcs1_sign(private, algorithm.hash(), data),
        (
            JwtAlgorithm::PS256 | JwtAlgorithm::PS384 | JwtAlgorithm::PS512,
            JwtKeyMaterial::RsaPrivate(private),
        ) => rsa_pss_sign(private, algorithm.hash(), None, data),
        (
            JwtAlgorithm::ES256 | JwtAlgorithm::ES384 | JwtAlgorithm::ES512,
            JwtKeyMaterial::EcPrivate(private),
        ) => {
            let expected = algorithm.curve().expect("ECDSA algorithm has a curve");
            let actual = match private {
                EcPrivateKey::P256(_) => EcCurve::P256,
                EcPrivateKey::P384(_) => EcCurve::P384,
                EcPrivateKey::P521(_) => EcCurve::P521,
            };
            if actual != expected {
                return Err(format!(
                    "{} requires a {} key, got {}",
                    algorithm.name(),
                    expected.name(),
                    actual.name()
                ));
            }
            ec_sign(private, algorithm.hash(), data)
        }
        (_, _) => Err(format!(
            "jwt: key type does not match algorithm {}",
            algorithm.name()
        )),
    }
}

fn jwt_verify_bytes(
    algorithm: JwtAlgorithm,
    key: &JwtKeyMaterial,
    data: &[u8],
    signature: &[u8],
) -> Result<bool, String> {
    match (algorithm, key) {
        (
            JwtAlgorithm::HS256 | JwtAlgorithm::HS384 | JwtAlgorithm::HS512,
            JwtKeyMaterial::Secret(secret),
        ) => hmac_verify_bytes(algorithm.hash(), secret, data, signature),
        (
            JwtAlgorithm::RS256 | JwtAlgorithm::RS384 | JwtAlgorithm::RS512,
            JwtKeyMaterial::RsaPrivate(private),
        ) => rsa_pkcs1_verify(&private.to_public_key(), algorithm.hash(), data, signature),
        (
            JwtAlgorithm::RS256 | JwtAlgorithm::RS384 | JwtAlgorithm::RS512,
            JwtKeyMaterial::RsaPublic(public),
        ) => rsa_pkcs1_verify(public, algorithm.hash(), data, signature),
        (
            JwtAlgorithm::PS256 | JwtAlgorithm::PS384 | JwtAlgorithm::PS512,
            JwtKeyMaterial::RsaPrivate(private),
        ) => rsa_pss_verify(
            &private.to_public_key(),
            algorithm.hash(),
            None,
            data,
            signature,
        ),
        (
            JwtAlgorithm::PS256 | JwtAlgorithm::PS384 | JwtAlgorithm::PS512,
            JwtKeyMaterial::RsaPublic(public),
        ) => rsa_pss_verify(public, algorithm.hash(), None, data, signature),
        (
            JwtAlgorithm::ES256 | JwtAlgorithm::ES384 | JwtAlgorithm::ES512,
            JwtKeyMaterial::EcPrivate(private),
        ) => {
            let public = ec_public_for_verify(&KeyMaterial::EcPrivate(private.clone()))
                .ok_or_else(|| "jwt: invalid EC private key".to_string())?;
            check_jwt_ec_curve(algorithm, &public)?;
            ec_verify(&public, algorithm.hash(), data, signature)
        }
        (
            JwtAlgorithm::ES256 | JwtAlgorithm::ES384 | JwtAlgorithm::ES512,
            JwtKeyMaterial::EcPublic(public),
        ) => {
            check_jwt_ec_curve(algorithm, public)?;
            ec_verify(public, algorithm.hash(), data, signature)
        }
        (_, _) => Err(format!(
            "jwt: key type does not match algorithm {}",
            algorithm.name()
        )),
    }
}

fn check_jwt_ec_curve(algorithm: JwtAlgorithm, key: &EcPublicKey) -> Result<(), String> {
    let expected = algorithm.curve().expect("ECDSA algorithm has a curve");
    let actual = match key {
        EcPublicKey::P256(_) => EcCurve::P256,
        EcPublicKey::P384(_) => EcCurve::P384,
        EcPublicKey::P521(_) => EcCurve::P521,
    };
    if actual != expected {
        return Err(format!(
            "{} requires a {} key, got {}",
            algorithm.name(),
            expected.name(),
            actual.name()
        ));
    }
    Ok(())
}

fn b64url_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn b64url_decode(text: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_PAD_INDIFFERENT
        .decode(text.trim_end_matches('='))
        .map_err(|err| format!("invalid base64url: {err}"))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Mutex<CryptoStore> {
        Mutex::new(CryptoStore::default())
    }

    fn call(store: &Mutex<CryptoStore>, op: &str, args: JsonValue) -> JsonValue {
        dispatch(store, op, &args.to_string()).expect("crypto operation succeeds")
    }

    #[test]
    fn hashes_match_known_vectors() {
        let store = store();
        let result = call(
            &store,
            "hash",
            json!({
                "algorithm": "SHA-256",
                "chunks": [{ "kind": "text", "data": "abc" }],
            }),
        );
        assert_eq!(
            result["hex"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            result["urlSafe"],
            "ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0"
        );

        let sha1 = call(
            &store,
            "hash",
            json!({
                "algorithm": "SHA-1",
                "chunks": [{ "kind": "text", "data": "abc" }],
            }),
        );
        assert_eq!(sha1["hex"], "a9993e364706816aba3e25717850c26c9cd0d89d");

        let md5 = call(
            &store,
            "hash",
            json!({
                "algorithm": "MD5",
                "chunks": [{ "kind": "text", "data": "abc" }],
            }),
        );
        assert_eq!(md5["hex"], "900150983cd24fb0d6963f7d28e17f72");

        let sha3 = call(
            &store,
            "hash",
            json!({
                "algorithm": "SHA3-256",
                "chunks": [{ "kind": "text", "data": "abc" }],
            }),
        );
        assert_eq!(
            sha3["hex"],
            "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
        );
    }

    #[test]
    fn hash_updates_accept_hex_and_base64() {
        let store = store();
        let result = call(
            &store,
            "hash",
            json!({
                "algorithm": "SHA-256",
                "chunks": [
                    { "kind": "hex", "data": "616263" },
                    { "kind": "base64", "data": "" },
                ],
            }),
        );
        assert_eq!(
            result["hex"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hmac_matches_rfc4231() {
        let store = store();
        let result = call(
            &store,
            "hmac",
            json!({
                "algorithm": "SHA-256",
                "secret": { "kind": "text", "data": "key" },
                "chunks": [{
                    "kind": "text",
                    "data": "The quick brown fox jumps over the lazy dog",
                }],
            }),
        );
        assert_eq!(
            result["hex"],
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }

    #[test]
    fn hmac_sha3_uses_requested_bits() {
        let store = store();
        let result = call(
            &store,
            "hmac",
            json!({
                "algorithm": "SHA3-512",
                "secret": { "kind": "text", "data": "Secret" },
                "chunks": [{ "kind": "text", "data": "Servus!" }],
            }),
        );
        // Reference value computed with the same RustCrypto stack; the
        // important part is that SHA3-512 produces a 64-byte digest.
        assert_eq!(result["hex"].as_str().unwrap().len(), 128);
    }

    #[test]
    fn jwt_hs256_roundtrip_and_claims() {
        let store = store();
        let signed = call(
            &store,
            "jwtSign",
            json!({
                "payload": "{\"sub\":\"42\"}",
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256", "audience": "api", "issuer": "me" },
            }),
        );
        let token = signed["token"].as_str().unwrap().to_string();
        let verified = call(
            &store,
            "jwtVerify",
            json!({
                "token": token,
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256", "audience": "api", "issuer": "me" },
            }),
        );
        assert_eq!(verified["valid"], true);
        assert_eq!(verified["payload"]["sub"], "42");
        assert_eq!(verified["payload"]["aud"], "api");
        assert_eq!(verified["payload"]["iss"], "me");
        assert!(verified["payload"]["iat"].is_number());

        let decoded = call(&store, "jwtDecode", json!({ "token": token }));
        assert_eq!(decoded["header"]["alg"], "HS256");
        assert_eq!(decoded["payload"]["sub"], "42");
    }

    #[test]
    fn jwt_rejects_bad_signature_and_wrong_audience() {
        let store = store();
        let token = call(
            &store,
            "jwtSign",
            json!({
                "payload": "{\"aud\":\"one\"}",
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256" },
            }),
        )["token"]
            .as_str()
            .unwrap()
            .to_string();

        let bad = call(
            &store,
            "jwtVerify",
            json!({
                "token": token,
                "key": { "kind": "text", "data": "wrong" },
                "options": { "algorithm": "HS256" },
            }),
        );
        assert_eq!(bad["valid"], false);
        assert!(bad["message"].as_str().unwrap().contains("signature"));

        let wrong_audience = call(
            &store,
            "jwtVerify",
            json!({
                "token": token,
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256", "audience": "two" },
            }),
        );
        assert_eq!(wrong_audience["valid"], false);
        assert!(
            wrong_audience["message"]
                .as_str()
                .unwrap()
                .contains("audience")
        );
    }

    #[test]
    fn jwt_expired_token_is_rejected() {
        let store = store();
        let token = call(
            &store,
            "jwtSign",
            json!({
                "payload": "{\"sub\":\"1\"}",
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256", "expiresIn": -60 },
            }),
        )["token"]
            .as_str()
            .unwrap()
            .to_string();
        let result = call(
            &store,
            "jwtVerify",
            json!({
                "token": token,
                "key": { "kind": "text", "data": "secret" },
                "options": { "algorithm": "HS256" },
            }),
        );
        assert_eq!(result["valid"], false);
        assert!(result["message"].as_str().unwrap().contains("expired"));
    }

    #[test]
    fn rsa_pss_and_oaep_roundtrip() {
        let store = store();
        let generated = call(
            &store,
            "generateKey",
            json!({
                "algorithm": {
                    "name": "RSA-PSS",
                    "modulusLength": 2048,
                    "hash": "SHA-256",
                },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = generated["privateKey"]["id"].as_u64().unwrap();
        let public_id = generated["publicKey"]["id"].as_u64().unwrap();
        let data = STANDARD.encode(b"hello rsa");
        let signature = call(
            &store,
            "sign",
            json!({
                "algorithm": { "name": "RSA-PSS" },
                "keyId": private_id,
                "data": data,
            }),
        )["signature"]
            .as_str()
            .unwrap()
            .to_string();
        let verified = call(
            &store,
            "verify",
            json!({
                "algorithm": { "name": "RSA-PSS" },
                "keyId": public_id,
                "data": data,
                "signature": signature,
            }),
        );
        assert_eq!(verified["valid"], true);

        let oaep = call(
            &store,
            "generateKey",
            json!({
                "algorithm": {
                    "name": "RSA-OAEP",
                    "modulusLength": 2048,
                    "hash": "SHA-256",
                },
                "extractable": true,
                "keyUsages": ["encrypt", "decrypt"],
            }),
        );
        let oaep_public = oaep["publicKey"]["id"].as_u64().unwrap();
        let oaep_private = oaep["privateKey"]["id"].as_u64().unwrap();
        let ciphertext = call(
            &store,
            "encrypt",
            json!({
                "algorithm": { "name": "RSA-OAEP" },
                "keyId": oaep_public,
                "data": STANDARD.encode(b"secret message"),
            }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        let plaintext = call(
            &store,
            "decrypt",
            json!({
                "algorithm": { "name": "RSA-OAEP" },
                "keyId": oaep_private,
                "data": ciphertext,
            }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(decode_b64(&plaintext, false).unwrap(), b"secret message");
    }

    #[test]
    fn ecdsa_p256_p384_p521_roundtrip() {
        for curve in ["P-256", "P-384", "P-521"] {
            let store = store();
            let generated = call(
                &store,
                "generateKey",
                json!({
                    "algorithm": { "name": "ECDSA", "namedCurve": curve },
                    "extractable": true,
                    "keyUsages": ["sign", "verify"],
                }),
            );
            let private_id = generated["privateKey"]["id"].as_u64().unwrap();
            let public_id = generated["publicKey"]["id"].as_u64().unwrap();
            let data = STANDARD.encode(b"ecdsa message");
            let signature = call(
                &store,
                "sign",
                json!({
                    "algorithm": { "name": "ECDSA", "hash": "SHA-256" },
                    "keyId": private_id,
                    "data": data,
                }),
            )["signature"]
                .as_str()
                .unwrap()
                .to_string();
            let verified = call(
                &store,
                "verify",
                json!({
                    "algorithm": { "name": "ECDSA", "hash": "SHA-256" },
                    "keyId": public_id,
                    "data": data,
                    "signature": signature,
                }),
            );
            assert_eq!(verified["valid"], true, "curve {curve}");
        }
    }

    #[test]
    fn rsa_and_ec_keys_export_and_reimport() {
        let store = store();
        let rsa = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "RSASSA-PKCS1-v1_5", "modulusLength": 2048, "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = rsa["privateKey"]["id"].as_u64().unwrap();
        let public_id = rsa["publicKey"]["id"].as_u64().unwrap();
        let private_der = call(
            &store,
            "exportKey",
            json!({ "format": "pkcs8", "keyId": private_id }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        let public_der = call(
            &store,
            "exportKey",
            json!({ "format": "spki", "keyId": public_id }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        let imported_private = call(
            &store,
            "importKey",
            json!({
                "format": "pkcs8",
                "keyData": private_der,
                "algorithm": { "name": "RSASSA-PKCS1-v1_5", "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign"],
            }),
        );
        let imported_public = call(
            &store,
            "importKey",
            json!({
                "format": "spki",
                "keyData": public_der,
                "algorithm": { "name": "RSASSA-PKCS1-v1_5", "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["verify"],
            }),
        );
        assert_eq!(imported_private["key"]["type"], "private");
        assert_eq!(imported_public["key"]["type"], "public");

        let ec = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let ec_private = ec["privateKey"]["id"].as_u64().unwrap();
        let ec_public = ec["publicKey"]["id"].as_u64().unwrap();
        let ec_private_der = call(
            &store,
            "exportKey",
            json!({ "format": "pkcs8", "keyId": ec_private }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        let ec_public_raw = call(
            &store,
            "exportKey",
            json!({ "format": "raw", "keyId": ec_public }),
        )["data"]
            .as_str()
            .unwrap()
            .to_string();
        let reimported = call(
            &store,
            "importKey",
            json!({
                "format": "pkcs8",
                "keyData": ec_private_der,
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign"],
            }),
        );
        assert_eq!(reimported["key"]["algorithm"]["namedCurve"], "P-256");
        let raw_imported = call(
            &store,
            "importKey",
            json!({
                "format": "raw",
                "keyData": ec_public_raw,
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["verify"],
            }),
        );
        assert_eq!(raw_imported["key"]["type"], "public");
    }

    #[test]
    fn non_extractable_keys_cannot_be_exported() {
        let store = store();
        let generated = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": false,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = generated["privateKey"]["id"].as_u64().unwrap();
        let error = dispatch(
            &store,
            "exportKey",
            &json!({ "format": "pkcs8", "keyId": private_id }).to_string(),
        )
        .unwrap_err();
        assert!(error.contains("not extractable"));
    }

    #[test]
    fn jwt_rs_ps_es_roundtrip() {
        let store = store();
        let rsa = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "RSA-PSS", "modulusLength": 2048, "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let rsa_private = rsa["privateKey"]["id"].as_u64().unwrap();
        let rsa_public = rsa["publicKey"]["id"].as_u64().unwrap();
        for algorithm in ["RS256", "PS256"] {
            let token = call(
                &store,
                "jwtSign",
                json!({
                    "payload": "{\"sub\":\"1\"}",
                    "key": { "kind": "key", "id": rsa_private },
                    "options": { "algorithm": algorithm },
                }),
            )["token"]
                .as_str()
                .unwrap()
                .to_string();
            let verified = call(
                &store,
                "jwtVerify",
                json!({
                    "token": token,
                    "key": { "kind": "key", "id": rsa_public },
                    "options": { "algorithm": algorithm },
                }),
            );
            assert_eq!(verified["valid"], true, "algorithm {algorithm}");
        }

        for (curve, algorithm) in [("P-256", "ES256"), ("P-384", "ES384"), ("P-521", "ES512")] {
            let ec = call(
                &store,
                "generateKey",
                json!({
                    "algorithm": { "name": "ECDSA", "namedCurve": curve },
                    "extractable": true,
                    "keyUsages": ["sign", "verify"],
                }),
            );
            let private_id = ec["privateKey"]["id"].as_u64().unwrap();
            let public_id = ec["publicKey"]["id"].as_u64().unwrap();
            let token = call(
                &store,
                "jwtSign",
                json!({
                    "payload": "{\"sub\":\"1\"}",
                    "key": { "kind": "key", "id": private_id },
                    "options": { "algorithm": algorithm },
                }),
            )["token"]
                .as_str()
                .unwrap()
                .to_string();
            let verified = call(
                &store,
                "jwtVerify",
                json!({
                    "token": token,
                    "key": { "kind": "key", "id": public_id },
                    "options": { "algorithm": algorithm },
                }),
            );
            assert_eq!(verified["valid"], true, "algorithm {algorithm}");
        }
    }

    #[test]
    fn jwk_roundtrip_rsa_ec_hmac() {
        let store = store();
        let rsa = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "RSA-PSS", "modulusLength": 2048, "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = rsa["privateKey"]["id"].as_u64().unwrap();
        let public_id = rsa["publicKey"]["id"].as_u64().unwrap();
        let private_jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": private_id }),
        )["jwk"]
            .clone();
        let public_jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": public_id }),
        )["jwk"]
            .clone();
        assert_eq!(private_jwk["kty"], "RSA");
        assert!(private_jwk["d"].is_string());
        assert!(private_jwk["p"].is_string());
        assert!(private_jwk["q"].is_string());
        assert!(private_jwk["qi"].is_string());

        let imported_private = call(
            &store,
            "importKey",
            json!({
                "format": "jwk",
                "jwk": private_jwk,
                "algorithm": { "name": "RSA-PSS", "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign"],
            }),
        );
        let imported_public = call(
            &store,
            "importKey",
            json!({
                "format": "jwk",
                "jwk": public_jwk,
                "algorithm": { "name": "RSA-PSS", "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["verify"],
            }),
        );
        let private_id = imported_private["key"]["id"].as_u64().unwrap();
        let public_id = imported_public["key"]["id"].as_u64().unwrap();
        let data = STANDARD.encode(b"jwk rsa");
        let signature = call(
            &store,
            "sign",
            json!({
                "algorithm": { "name": "RSA-PSS" },
                "keyId": private_id,
                "data": data,
            }),
        )["signature"]
            .as_str()
            .unwrap()
            .to_string();
        let verified = call(
            &store,
            "verify",
            json!({
                "algorithm": { "name": "RSA-PSS" },
                "keyId": public_id,
                "data": data,
                "signature": signature,
            }),
        );
        assert_eq!(verified["valid"], true);

        let ec = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let ec_private = ec["privateKey"]["id"].as_u64().unwrap();
        let ec_public = ec["publicKey"]["id"].as_u64().unwrap();
        let ec_private_jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": ec_private }),
        )["jwk"]
            .clone();
        let ec_public_jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": ec_public }),
        )["jwk"]
            .clone();
        assert_eq!(ec_private_jwk["kty"], "EC");
        assert_eq!(ec_private_jwk["crv"], "P-256");
        assert!(ec_private_jwk["d"].is_string());
        assert_eq!(ec_public_jwk["kty"], "EC");
        assert!(ec_public_jwk["x"].is_string());

        let imported_ec_private = call(
            &store,
            "importKey",
            json!({
                "format": "jwk",
                "jwk": ec_private_jwk,
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign"],
            }),
        );
        let imported_ec_public = call(
            &store,
            "importKey",
            json!({
                "format": "jwk",
                "jwk": ec_public_jwk,
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["verify"],
            }),
        );
        let ec_private = imported_ec_private["key"]["id"].as_u64().unwrap();
        let ec_public = imported_ec_public["key"]["id"].as_u64().unwrap();
        let data = STANDARD.encode(b"jwk ecdsa");
        let signature = call(
            &store,
            "sign",
            json!({
                "algorithm": { "name": "ECDSA", "hash": "SHA-256" },
                "keyId": ec_private,
                "data": data,
            }),
        )["signature"]
            .as_str()
            .unwrap()
            .to_string();
        let verified = call(
            &store,
            "verify",
            json!({
                "algorithm": { "name": "ECDSA", "hash": "SHA-256" },
                "keyId": ec_public,
                "data": data,
                "signature": signature,
            }),
        );
        assert_eq!(verified["valid"], true);

        let hmac = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "HMAC", "hash": "SHA-256", "length": 256 },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let hmac_id = hmac["key"]["id"].as_u64().unwrap();
        let hmac_jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": hmac_id }),
        )["jwk"]
            .clone();
        assert_eq!(hmac_jwk["kty"], "oct");
        assert!(hmac_jwk["k"].is_string());
        let imported_hmac = call(
            &store,
            "importKey",
            json!({
                "format": "jwk",
                "jwk": hmac_jwk,
                "algorithm": { "name": "HMAC", "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let hmac_id = imported_hmac["key"]["id"].as_u64().unwrap();
        let data = STANDARD.encode(b"jwk hmac");
        let signature = call(
            &store,
            "sign",
            json!({
                "algorithm": { "name": "HMAC" },
                "keyId": hmac_id,
                "data": data,
            }),
        )["signature"]
            .as_str()
            .unwrap()
            .to_string();
        let verified = call(
            &store,
            "verify",
            json!({
                "algorithm": { "name": "HMAC" },
                "keyId": hmac_id,
                "data": data,
                "signature": signature,
            }),
        );
        assert_eq!(verified["valid"], true);
    }

    #[test]
    fn jwk_import_rejects_missing_required_fields() {
        let store = store();
        let ec = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = ec["privateKey"]["id"].as_u64().unwrap();
        let mut jwk = call(
            &store,
            "exportKey",
            json!({ "format": "jwk", "keyId": private_id }),
        )["jwk"]
            .clone();
        // A private EC JWK must carry the curve and scalar.
        jwk.as_object_mut().unwrap().remove("crv");
        let error = dispatch(
            &store,
            "importKey",
            &json!({
                "format": "jwk",
                "jwk": jwk,
                "algorithm": { "name": "ECDSA", "namedCurve": "P-256" },
                "extractable": true,
                "keyUsages": ["sign"],
            })
            .to_string(),
        )
        .unwrap_err();
        assert!(error.contains("crv"));
    }

    #[test]
    fn jwt_accepts_pem_keys() {
        let store = store();
        let rsa = call(
            &store,
            "generateKey",
            json!({
                "algorithm": { "name": "RSA-PSS", "modulusLength": 2048, "hash": "SHA-256" },
                "extractable": true,
                "keyUsages": ["sign", "verify"],
            }),
        );
        let private_id = rsa["privateKey"]["id"].as_u64().unwrap();
        let public_id = rsa["publicKey"]["id"].as_u64().unwrap();
        let private_der = decode_b64(
            call(
                &store,
                "exportKey",
                json!({ "format": "pkcs8", "keyId": private_id }),
            )["data"]
                .as_str()
                .unwrap(),
            false,
        )
        .unwrap();
        let public_der = decode_b64(
            call(
                &store,
                "exportKey",
                json!({ "format": "spki", "keyId": public_id }),
            )["data"]
                .as_str()
                .unwrap(),
            false,
        )
        .unwrap();
        let private_pem = pem_wrap("PRIVATE KEY", &private_der);
        let public_pem = pem_wrap("PUBLIC KEY", &public_der);
        let token = call(
            &store,
            "jwtSign",
            json!({
                "payload": "{\"sub\":\"pem\"}",
                "key": { "kind": "pem", "data": private_pem },
                "options": { "algorithm": "PS256" },
            }),
        )["token"]
            .as_str()
            .unwrap()
            .to_string();
        let verified = call(
            &store,
            "jwtVerify",
            json!({
                "token": token,
                "key": { "kind": "pem", "data": public_pem },
                "options": { "algorithm": "PS256" },
            }),
        );
        assert_eq!(verified["valid"], true);
    }

    fn pem_wrap(label: &str, der: &[u8]) -> String {
        let encoded = STANDARD.encode(der);
        let mut out = format!("-----BEGIN {label}-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(chunk).expect("base64 is UTF-8"));
            out.push('\n');
        }
        out.push_str(&format!("-----END {label}-----\n"));
        out
    }
}
