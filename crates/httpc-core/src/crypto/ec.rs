use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

use super::*;

// ---------------------------------------------------------------------------
// ECDSA curve helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EcCurve {
    P256,
    P384,
    P521,
}

impl EcCurve {
    pub(crate) fn parse(name: &str) -> Result<Self, String> {
        match name.to_ascii_uppercase().replace('_', "-").as_str() {
            "P-256" | "P256" | "SECP256R1" | "PRIME256V1" => Ok(Self::P256),
            "P-384" | "P384" | "SECP384R1" => Ok(Self::P384),
            "P-521" | "P521" | "SECP521R1" => Ok(Self::P521),
            _ => Err(format!("unsupported named curve: {name}")),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::P256 => "P-256",
            Self::P384 => "P-384",
            Self::P521 => "P-521",
        }
    }
}

pub(crate) fn import_ec_private(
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

pub(crate) fn import_ec_public(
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

pub(crate) fn ec_sign(
    key: &EcPrivateKey,
    hash: HashAlgorithm,
    data: &[u8],
) -> Result<Vec<u8>, String> {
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

pub(crate) fn ec_verify(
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
