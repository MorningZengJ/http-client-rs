use std::sync::Mutex;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BoxedUint, PrivateKey, PublicKey};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};

use super::*;

// JSON argument shapes
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HashArgs {
    algorithm: String,
    chunks: Vec<ChunkInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HmacArgs {
    algorithm: String,
    secret: ChunkInput,
    chunks: Vec<ChunkInput>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RandomArgs {
    length: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AlgorithmParams {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) hash: Option<String>,
    #[serde(default)]
    pub(crate) named_curve: Option<String>,
    #[serde(default)]
    pub(crate) modulus_length: Option<usize>,
    /// Base64 big-endian public exponent.
    #[serde(default)]
    pub(crate) public_exponent: Option<String>,
    #[serde(default)]
    pub(crate) salt_length: Option<usize>,
    /// HMAC key length in bits.
    #[serde(default)]
    pub(crate) length: Option<usize>,
}

impl AlgorithmParams {
    pub(crate) fn canonical_name(&self) -> Result<&'static str, String> {
        canonical_algorithm_name(&self.name)
    }

    pub(crate) fn hash_algorithm(&self) -> Result<Option<HashAlgorithm>, String> {
        self.hash.as_deref().map(HashAlgorithm::parse).transpose()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GenerateKeyArgs {
    algorithm: AlgorithmParams,
    #[serde(default)]
    extractable: bool,
    #[serde(default)]
    key_usages: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportKeyArgs {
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
pub(crate) struct ExportKeyArgs {
    format: String,
    key_id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeyOpArgs {
    pub(crate) algorithm: AlgorithmParams,
    pub(crate) key_id: u64,
    #[serde(default)]
    pub(crate) data: Option<String>,
    #[serde(default)]
    pub(crate) signature: Option<String>,
}

pub(crate) fn canonical_algorithm_name(name: &str) -> Result<&'static str, String> {
    match name.to_ascii_uppercase().replace(['_', ' '], "-").as_str() {
        "RSA-OAEP" => Ok("RSA-OAEP"),
        "RSA-PSS" => Ok("RSA-PSS"),
        "RSASSA-PKCS1-V1-5" | "RSASSA-PKCS1-V1_5" => Ok("RSASSA-PKCS1-v1_5"),
        "ECDSA" => Ok("ECDSA"),
        "HMAC" => Ok("HMAC"),
        _ => Err(format!("unsupported algorithm: {name}")),
    }
}

pub(crate) fn canonical_hash_name(name: &str) -> Result<String, String> {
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

pub(crate) fn parse_args<T: for<'de> Deserialize<'de>>(args: &str) -> Result<T, String> {
    serde_json::from_str(args).map_err(|err| format!("invalid crypto arguments: {err}"))
}

// ---------------------------------------------------------------------------
// Key generation / import / export
// ---------------------------------------------------------------------------

pub(crate) fn generate_key(
    args: GenerateKeyArgs,
    store: &mut CryptoStore,
) -> Result<JsonValue, String> {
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

pub(crate) fn filter_usages(requested: &[String], allowed: &[String]) -> Vec<String> {
    requested
        .iter()
        .filter(|usage| allowed.iter().any(|candidate| candidate == *usage))
        .cloned()
        .collect()
}

pub(crate) fn generate_ec_pair(curve: EcCurve) -> Result<(EcPrivateKey, EcPublicKey), String> {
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

pub(crate) fn import_key(
    args: ImportKeyArgs,
    store: &mut CryptoStore,
) -> Result<JsonValue, String> {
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

pub(crate) fn import_key_bytes(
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

pub(crate) fn import_jwk(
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

pub(crate) fn jwk_field(
    object: &serde_json::Map<String, JsonValue>,
    name: &str,
) -> Result<Vec<u8>, String> {
    let value = object
        .get(name)
        .ok_or_else(|| format!("importKey: JWK is missing '{name}'"))?;
    let text = value
        .as_str()
        .ok_or_else(|| format!("importKey: JWK '{name}' must be a string"))?;
    b64url_decode(text).map_err(|err| format!("importKey: JWK '{name}': {err}"))
}

pub(crate) fn jwk_optional_field(
    object: &serde_json::Map<String, JsonValue>,
    name: &str,
) -> Result<Option<Vec<u8>>, String> {
    if object.contains_key(name) {
        jwk_field(object, name).map(Some)
    } else {
        Ok(None)
    }
}

pub(crate) fn ec_private_from_scalar(
    curve: EcCurve,
    scalar: &[u8],
) -> Result<EcPrivateKey, String> {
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

pub(crate) fn rsa_modulus_bits(material: &KeyMaterial) -> usize {
    match material {
        KeyMaterial::RsaPrivate(key) => key.as_public_key().n().bit_width() as usize,
        KeyMaterial::RsaPublic(key) => key.n().bit_width() as usize,
        _ => 0,
    }
}

pub(crate) fn export_key(args: ExportKeyArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn export_key_bytes(key: &StoredKey, format: &str) -> Result<Vec<u8>, String> {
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

pub(crate) fn export_jwk(key: &StoredKey) -> Result<JsonValue, String> {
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

pub(crate) fn ec_public_jwk_fields(
    public: &EcPublicKey,
) -> Result<(EcCurve, Vec<u8>, Vec<u8>), String> {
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

pub(crate) fn b64url_uint(value: &BoxedUint) -> String {
    b64url_encode(&value.to_be_bytes_trimmed_vartime())
}

pub(crate) fn export_ec_private_pkcs8(key: &EcPrivateKey) -> Result<Vec<u8>, String> {
    let document = match key {
        EcPrivateKey::P256(key) => key.to_pkcs8_der(),
        EcPrivateKey::P384(key) => key.to_pkcs8_der(),
        EcPrivateKey::P521(key) => key.to_pkcs8_der(),
    }
    .map_err(|err| format!("EC PKCS#8 export failed: {err}"))?;
    Ok(document.as_bytes().to_vec())
}

pub(crate) fn export_ec_public_spki(key: &EcPublicKey) -> Result<Vec<u8>, String> {
    let document = match key {
        EcPublicKey::P256(key) => key.to_public_key_der(),
        EcPublicKey::P384(key) => key.to_public_key_der(),
        EcPublicKey::P521(key) => key.to_public_key_der(),
    }
    .map_err(|err| format!("EC SPKI export failed: {err}"))?;
    Ok(document.as_bytes().to_vec())
}

pub(crate) fn export_ec_public_raw(key: &EcPublicKey) -> Vec<u8> {
    match key {
        EcPublicKey::P256(key) => key.to_sec1_point(false).as_bytes().to_vec(),
        EcPublicKey::P384(key) => key.to_sec1_point(false).as_bytes().to_vec(),
        EcPublicKey::P521(key) => key.to_sec1_point(false).as_bytes().to_vec(),
    }
}
