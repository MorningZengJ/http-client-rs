use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD, URL_SAFE_PAD_INDIFFERENT};
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::{PrivateKey, PublicKey};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};

use super::*;

// ---------------------------------------------------------------------------
// JWT
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JwtAlgorithm {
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
pub(crate) enum JwtKeyInput {
    Text { data: String },
    Bytes { data: String },
    Pem { data: String },
    Key { id: u64 },
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JwtOptions {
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
pub(crate) struct JwtSignArgs {
    /// JSON text of the payload object.
    payload: String,
    key: JwtKeyInput,
    #[serde(default)]
    options: JwtOptions,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JwtVerifyArgs {
    token: String,
    key: JwtKeyInput,
    #[serde(default)]
    options: JwtOptions,
}

#[derive(Debug, Deserialize)]
pub(crate) struct JwtDecodeArgs {
    token: String,
}

pub(crate) enum JwtKeyMaterial {
    Secret(Vec<u8>),
    RsaPrivate(PrivateKey),
    RsaPublic(PublicKey),
    EcPrivate(EcPrivateKey),
    EcPublic(EcPublicKey),
}

pub(crate) fn jwt_sign(args: JwtSignArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn parse_jwt_payload(text: &str) -> Result<JsonValue, String> {
    let value: JsonValue = serde_json::from_str(text)
        .map_err(|err| format!("jwt.sign: payload is not valid JSON: {err}"))?;
    if !value.is_object() {
        return Err("jwt.sign: payload must be a JSON object".to_string());
    }
    Ok(value)
}

pub(crate) fn apply_jwt_claims(
    payload: &mut JsonValue,
    options: &JwtOptions,
) -> Result<(), String> {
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

pub(crate) fn duration_seconds(value: &JsonValue, field: &str) -> Result<i64, String> {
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

pub(crate) fn parse_duration(text: &str) -> Option<i64> {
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

pub(crate) fn jwt_verify(args: JwtVerifyArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn jwt_decode(args: JwtDecodeArgs) -> Result<JsonValue, String> {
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

pub(crate) fn validate_jwt_claims(payload: &JsonValue, options: &JwtOptions) -> Result<(), String> {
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

pub(crate) fn audience_values(value: &JsonValue) -> Result<Vec<String>, String> {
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

pub(crate) fn resolve_jwt_key(
    input: &JwtKeyInput,
    store: &CryptoStore,
) -> Result<JwtKeyMaterial, String> {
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

pub(crate) fn parse_pem_key(pem: &str) -> Result<JwtKeyMaterial, String> {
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

pub(crate) fn decode_pem(pem: &str) -> Result<(String, Vec<u8>), String> {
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

pub(crate) fn jwt_sign_bytes(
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

pub(crate) fn jwt_verify_bytes(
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

pub(crate) fn check_jwt_ec_curve(algorithm: JwtAlgorithm, key: &EcPublicKey) -> Result<(), String> {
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

pub(crate) fn b64url_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn b64url_decode(text: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_PAD_INDIFFERENT
        .decode(text.trim_end_matches('='))
        .map_err(|err| format!("invalid base64url: {err}"))
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
