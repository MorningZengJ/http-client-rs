use base64::engine::general_purpose::STANDARD;
use rsa::{PrivateKey, PublicKey};
use serde_json::{Value as JsonValue, json};
use sha1::Sha1;
use sha2::{Sha256, Sha384, Sha512};

use super::*;

// ---------------------------------------------------------------------------
// RSA helpers
// ---------------------------------------------------------------------------

pub(crate) fn rsa_key_hash(key: &StoredKey) -> Result<HashAlgorithm, String> {
    let name = key
        .meta
        .algorithm
        .get("hash")
        .and_then(|hash| hash.get("name"))
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "RSA key has no hash algorithm".to_string())?;
    HashAlgorithm::parse(name)
}

pub(crate) fn rsa_oaep_encrypt(
    key: &PublicKey,
    hash: HashAlgorithm,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.oaep_encrypt::<Sha1>(data),
        HashAlgorithm::Sha256 => key.oaep_encrypt::<Sha256>(data),
        HashAlgorithm::Sha384 => key.oaep_encrypt::<Sha384>(data),
        HashAlgorithm::Sha512 => key.oaep_encrypt::<Sha512>(data),
        other => return Err(format!("RSA-OAEP does not support {}", other.name())),
    };
    result.map_err(|err| format!("RSA-OAEP encryption failed: {err}"))
}

pub(crate) fn rsa_oaep_decrypt(
    key: &PrivateKey,
    hash: HashAlgorithm,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    let result = match hash {
        HashAlgorithm::Sha1 => key.oaep_decrypt::<Sha1>(data),
        HashAlgorithm::Sha256 => key.oaep_decrypt::<Sha256>(data),
        HashAlgorithm::Sha384 => key.oaep_decrypt::<Sha384>(data),
        HashAlgorithm::Sha512 => key.oaep_decrypt::<Sha512>(data),
        other => return Err(format!("RSA-OAEP does not support {}", other.name())),
    };
    result.map_err(|err| format!("RSA-OAEP decryption failed: {err}"))
}

pub(crate) fn rsa_pkcs1_sign(
    key: &PrivateKey,
    hash: HashAlgorithm,
    data: &[u8],
) -> Result<Vec<u8>, String> {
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

pub(crate) fn rsa_pkcs1_verify(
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

pub(crate) fn rsa_pss_sign(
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

pub(crate) fn rsa_pss_verify(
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

pub(crate) fn encrypt(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn decrypt(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn sign(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn verify(args: KeyOpArgs, store: &CryptoStore) -> Result<JsonValue, String> {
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

pub(crate) fn rsa_public_for_verify(material: &KeyMaterial) -> Option<PublicKey> {
    match material {
        KeyMaterial::RsaPublic(public) => Some(public.clone()),
        KeyMaterial::RsaPrivate(private) => Some(private.to_public_key()),
        _ => None,
    }
}

pub(crate) fn ec_public_for_verify(material: &KeyMaterial) -> Option<EcPublicKey> {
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
