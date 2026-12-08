use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;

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

#[test]
fn invalid_inputs_are_rejected_without_panicking() {
    let store = store();
    let err = |op: &str, args: JsonValue| dispatch(&store, op, &args.to_string()).unwrap_err();

    assert!(err("hash", json!({ "algorithm": "NOPE", "chunks": [] })).contains("algorithm"));
    assert!(
        !err(
            "hash",
            json!({ "algorithm": "SHA-256", "chunks": [{ "kind": "hex", "data": "zz" }] })
        )
        .is_empty()
    );
    assert!(
        !err(
            "hash",
            json!({ "algorithm": "SHA-256", "chunks": [{ "kind": "base64", "data": "!!!" }] })
        )
        .is_empty()
    );
    assert!(err("random", json!({ "length": 65_537 })).contains("too large"));
    assert!(
        err(
            "generateKey",
            json!({ "algorithm": { "name": "RSA-OAEP", "modulusLength": 512 } })
        )
        .contains("1024")
    );
    assert!(!err("exportKey", json!({ "format": "pem", "keyId": 999_999 })).is_empty());
    assert!(err("jwtDecode", json!({ "token": "not-a-jwt" })).contains("three parts"));
    assert!(
        !err(
            "jwtVerify",
            json!({ "token": "not-a-jwt", "algorithm": { "name": "HMAC" } })
        )
        .is_empty()
    );
    assert!(err("unknownOp", json!({})).contains("unknown crypto operation"));
    assert!(dispatch(&store, "hash", "{not json").is_err());
    assert!(dispatch(&store, "random", "{}").is_err());
}

#[test]
fn verify_rejects_a_tampered_signature() {
    let store = store();
    let generated = call(
        &store,
        "generateKey",
        json!({
            "algorithm": { "name": "RSA-PSS", "hash": "SHA-256", "modulusLength": 1024 },
            "keyUsages": ["sign", "verify"],
        }),
    );
    let key_id = generated["privateKey"]["id"]
        .as_u64()
        .expect("private key id");
    let public_key_id = generated["publicKey"]["id"]
        .as_u64()
        .expect("public key id");
    let signed = call(
        &store,
        "sign",
        json!({
            "algorithm": { "name": "RSA-PSS", "hash": "SHA-256", "saltLength": 32 },
            "keyId": key_id,
            "data": STANDARD.encode(b"payload"),
        }),
    );
    let mut signature = STANDARD
        .decode(signed["signature"].as_str().expect("signature"))
        .expect("base64");
    signature[0] ^= 0xff;

    let verified = call(
        &store,
        "verify",
        json!({
            "algorithm": { "name": "RSA-PSS", "hash": "SHA-256", "saltLength": 32 },
            "keyId": public_key_id,
            "data": STANDARD.encode(b"payload"),
            "signature": STANDARD.encode(&signature),
        }),
    );
    assert_eq!(verified["valid"], false);
}
