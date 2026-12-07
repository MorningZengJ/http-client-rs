// IDEA HTTP Client crypto facade. Rust performs the actual hashing,
// signing, and key handling through `__httpcCrypto(op, argsJson)`;
// this file only shapes the synchronous API and converts binary data
// between typed arrays and the Base64 strings used at the host boundary.

const __httpcCryptoOps = (op, args) => {
  const envelope = JSON.parse(__httpcCrypto(op, JSON.stringify(args)));
  if (envelope.error) throw new Error(envelope.error);
  return envelope;
};

const __httpcB64ToBytes = (text) => {
  const raw = atob(String(text));
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
};

const __httpcBytesToB64 = (bytes) => {
  let raw = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    raw += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(raw);
};

const __httpcUtf8Encode = (text) => {
  const out = [];
  for (let i = 0; i < text.length; i++) {
    let code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
      const low = text.charCodeAt(i + 1);
      if (low >= 0xdc00 && low <= 0xdfff) {
        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
        i++;
      }
    }
    if (code < 0x80) {
      out.push(code);
    } else if (code < 0x800) {
      out.push(0xc0 | (code >> 6), 0x80 | (code & 63));
    } else if (code < 0x10000) {
      out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
    } else {
      out.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 63),
        0x80 | ((code >> 6) & 63),
        0x80 | (code & 63),
      );
    }
  }
  return Uint8Array.from(out);
};

const __httpcUtf8Decode = (bytes) => {
  let out = "";
  for (let i = 0; i < bytes.length; ) {
    const first = bytes[i++];
    let code;
    if (first < 0x80) {
      code = first;
    } else if ((first & 0xe0) === 0xc0) {
      code = ((first & 0x1f) << 6) | (bytes[i++] & 63);
    } else if ((first & 0xf0) === 0xe0) {
      code = ((first & 0x0f) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
    } else {
      code =
        ((first & 0x07) << 18) |
        ((bytes[i++] & 63) << 12) |
        ((bytes[i++] & 63) << 6) |
        (bytes[i++] & 63);
    }
    out += String.fromCodePoint(code);
  }
  return out;
};

const __httpcToBytes = (data, what) => {
  if (data instanceof Uint8Array) return data;
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  if (typeof data === "string") return __httpcUtf8Encode(data);
  if (Array.isArray(data)) return Uint8Array.from(data);
  throw new Error(`${what}: expected an ArrayBuffer, TypedArray, or string`);
};

const __httpcToArrayBuffer = (bytes) =>
  bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);

const __httpcHashName = (hash) => {
  if (typeof hash === "string") return hash;
  if (hash && typeof hash === "object" && hash.name !== undefined) return String(hash.name);
  return "";
};

const __httpcSha3Bits = (bits) => {
  if (bits === undefined || bits === null) return "256";
  const text = String(bits);
  if (text === "256" || text === "384" || text === "512") return text;
  throw new Error(`crypto: unsupported SHA-3 bit length: ${text}`);
};

const __httpcDigestResult = (envelope) => ({
  toHex: () => envelope.hex,
  toBase64: (urlSafe) => (urlSafe ? envelope.urlSafe : envelope.base64),
  bytes: __httpcB64ToBytes(envelope.base64),
});

const __httpcHash = (algorithm) => {
  const chunks = [];
  const api = {
    updateWithText(text, encoding) {
      chunks.push({ kind: "text", data: String(text), encoding: encoding || "UTF8" });
      return api;
    },
    updateWithHex(hex) {
      chunks.push({ kind: "hex", data: String(hex) });
      return api;
    },
    updateWithBase64(base64, urlSafe) {
      chunks.push({ kind: "base64", data: String(base64), urlSafe: Boolean(urlSafe) });
      return api;
    },
    digest() {
      return __httpcDigestResult(
        __httpcCryptoOps("hash", { algorithm, chunks }),
      );
    },
  };
  return api;
};

const __httpcHmac = (algorithm) => {
  let secret = null;
  const chunks = [];
  const api = {
    withTextSecret(text, encoding) {
      secret = { kind: "text", data: String(text), encoding: encoding || "UTF8" };
      return api;
    },
    withHexSecret(hex) {
      secret = { kind: "hex", data: String(hex) };
      return api;
    },
    withBase64Secret(base64, urlSafe) {
      secret = { kind: "base64", data: String(base64), urlSafe: Boolean(urlSafe) };
      return api;
    },
    updateWithText(text, encoding) {
      chunks.push({ kind: "text", data: String(text), encoding: encoding || "UTF8" });
      return api;
    },
    updateWithHex(hex) {
      chunks.push({ kind: "hex", data: String(hex) });
      return api;
    },
    updateWithBase64(base64, urlSafe) {
      chunks.push({ kind: "base64", data: String(base64), urlSafe: Boolean(urlSafe) });
      return api;
    },
    digest() {
      if (secret === null) {
        throw new Error("crypto.hmac: set a secret with withTextSecret/withHexSecret/withBase64Secret");
      }
      return __httpcDigestResult(
        __httpcCryptoOps("hmac", { algorithm, secret, chunks }),
      );
    },
  };
  return api;
};

class CryptoKey {
  constructor(meta) {
    this.type = meta.type;
    this.extractable = meta.extractable;
    this.algorithm = meta.algorithm;
    this.usages = meta.usages;
    this.__id = meta.id;
  }
}

const __httpcKeyFromMeta = (meta) => {
  const algorithm = Object.assign({}, meta.algorithm);
  if (Array.isArray(algorithm.publicExponent)) {
    algorithm.publicExponent = Uint8Array.from(algorithm.publicExponent);
  }
  return new CryptoKey(Object.assign({}, meta, { algorithm }));
};

const __httpcCryptoKey = (key, what) => {
  if (key instanceof CryptoKey) return key;
  throw new Error(`${what}: expected a CryptoKey`);
};

const __httpcAlgorithmParams = (algorithm) => {
  if (typeof algorithm === "string") return { name: algorithm };
  if (algorithm === null || typeof algorithm !== "object") {
    throw new Error("algorithm must be a string or an object");
  }
  if (algorithm.name === undefined) throw new Error("algorithm.name is required");
  const out = { name: String(algorithm.name) };
  if (algorithm.hash !== undefined) out.hash = __httpcHashName(algorithm.hash);
  if (algorithm.namedCurve !== undefined) out.namedCurve = String(algorithm.namedCurve);
  if (algorithm.modulusLength !== undefined) {
    out.modulusLength = Number(algorithm.modulusLength);
  }
  if (algorithm.publicExponent !== undefined) {
    out.publicExponent = __httpcBytesToB64(
      __httpcToBytes(algorithm.publicExponent, "publicExponent"),
    );
  }
  if (algorithm.saltLength !== undefined) out.saltLength = Number(algorithm.saltLength);
  if (algorithm.length !== undefined) out.length = Number(algorithm.length);
  return out;
};

const __httpcSubtle = {
  digest(algorithm, data) {
    const name = typeof algorithm === "string" ? algorithm : algorithm && algorithm.name;
    const bytes = __httpcToBytes(data, "crypto.subtle.digest data");
    const envelope = __httpcCryptoOps("hash", {
      algorithm: String(name),
      chunks: [{ kind: "bytes", data: __httpcBytesToB64(bytes) }],
    });
    return __httpcToArrayBuffer(__httpcB64ToBytes(envelope.base64));
  },

  generateKey(algorithm, extractable, keyUsages) {
    const envelope = __httpcCryptoOps("generateKey", {
      algorithm: __httpcAlgorithmParams(algorithm),
      extractable: Boolean(extractable),
      keyUsages: keyUsages || [],
    });
    if (envelope.privateKey) {
      return {
        privateKey: __httpcKeyFromMeta(envelope.privateKey),
        publicKey: __httpcKeyFromMeta(envelope.publicKey),
      };
    }
    return __httpcKeyFromMeta(envelope.key);
  },

  importKey(format, keyData, algorithm, extractable, keyUsages) {
    const fmt = String(format).toLowerCase();
    const args = {
      format: fmt,
      algorithm: __httpcAlgorithmParams(algorithm),
      extractable: Boolean(extractable),
      keyUsages: keyUsages || [],
    };
    if (fmt === "jwk") {
      if (keyData === null || typeof keyData !== "object" || Array.isArray(keyData)) {
        throw new Error("crypto.subtle.importKey: JWK keyData must be an object");
      }
      args.jwk = keyData;
    } else {
      args.keyData = __httpcBytesToB64(
        __httpcToBytes(keyData, "crypto.subtle.importKey keyData"),
      );
    }
    const envelope = __httpcCryptoOps("importKey", args);
    return __httpcKeyFromMeta(envelope.key);
  },

  exportKey(format, key) {
    const fmt = String(format).toLowerCase();
    const envelope = __httpcCryptoOps("exportKey", {
      format: fmt,
      keyId: __httpcCryptoKey(key, "crypto.subtle.exportKey").__id,
    });
    if (fmt === "jwk") return envelope.jwk;
    return __httpcToArrayBuffer(__httpcB64ToBytes(envelope.data));
  },

  encrypt(algorithm, key, data) {
    const envelope = __httpcCryptoOps("encrypt", {
      algorithm: __httpcAlgorithmParams(algorithm),
      keyId: __httpcCryptoKey(key, "crypto.subtle.encrypt").__id,
      data: __httpcBytesToB64(__httpcToBytes(data, "crypto.subtle.encrypt data")),
    });
    return __httpcToArrayBuffer(__httpcB64ToBytes(envelope.data));
  },

  decrypt(algorithm, key, data) {
    const envelope = __httpcCryptoOps("decrypt", {
      algorithm: __httpcAlgorithmParams(algorithm),
      keyId: __httpcCryptoKey(key, "crypto.subtle.decrypt").__id,
      data: __httpcBytesToB64(__httpcToBytes(data, "crypto.subtle.decrypt data")),
    });
    return __httpcToArrayBuffer(__httpcB64ToBytes(envelope.data));
  },

  sign(algorithm, key, data) {
    const envelope = __httpcCryptoOps("sign", {
      algorithm: __httpcAlgorithmParams(algorithm),
      keyId: __httpcCryptoKey(key, "crypto.subtle.sign").__id,
      data: __httpcBytesToB64(__httpcToBytes(data, "crypto.subtle.sign data")),
    });
    return __httpcToArrayBuffer(__httpcB64ToBytes(envelope.signature));
  },

  verify(algorithm, key, signature, data) {
    const envelope = __httpcCryptoOps("verify", {
      algorithm: __httpcAlgorithmParams(algorithm),
      keyId: __httpcCryptoKey(key, "crypto.subtle.verify").__id,
      signature: __httpcBytesToB64(
        __httpcToBytes(signature, "crypto.subtle.verify signature"),
      ),
      data: __httpcBytesToB64(__httpcToBytes(data, "crypto.subtle.verify data")),
    });
    return Boolean(envelope.valid);
  },

  wrapKey(format, key, wrappingKey, wrapAlgorithm) {
    const fmt = String(format).toLowerCase();
    const exported = __httpcCryptoOps("exportKey", {
      format: fmt,
      keyId: __httpcCryptoKey(key, "crypto.subtle.wrapKey").__id,
    });
    // JWK is wrapped as its UTF-8 JSON representation, matching the
    // Web Crypto "export then encrypt" definition.
    const bytes =
      fmt === "jwk"
        ? __httpcUtf8Encode(JSON.stringify(exported.jwk))
        : __httpcB64ToBytes(exported.data);
    return __httpcSubtle.encrypt(wrapAlgorithm, wrappingKey, bytes);
  },

  unwrapKey(
    format,
    wrappedKey,
    unwrappingKey,
    unwrapAlgorithm,
    unwrappedKeyAlgorithm,
    extractable,
    keyUsages,
  ) {
    const fmt = String(format).toLowerCase();
    const plaintext = new Uint8Array(
      __httpcSubtle.decrypt(unwrapAlgorithm, unwrappingKey, wrappedKey),
    );
    const keyData =
      fmt === "jwk" ? JSON.parse(__httpcUtf8Decode(plaintext)) : plaintext;
    return __httpcSubtle.importKey(
      fmt,
      keyData,
      unwrappedKeyAlgorithm,
      extractable,
      keyUsages,
    );
  },
};

const __httpcCryptoApi = {
  md5: () => __httpcHash("MD5"),
  sha1: () => __httpcHash("SHA-1"),
  sha256: () => __httpcHash("SHA-256"),
  sha384: () => __httpcHash("SHA-384"),
  sha512: () => __httpcHash("SHA-512"),
  sha3: (bits) => __httpcHash(`SHA3-${__httpcSha3Bits(bits)}`),
  hmac: {
    md5: () => __httpcHmac("MD5"),
    sha1: () => __httpcHmac("SHA-1"),
    sha256: () => __httpcHmac("SHA-256"),
    sha384: () => __httpcHmac("SHA-384"),
    sha512: () => __httpcHmac("SHA-512"),
    sha3: (bits) => __httpcHmac(`SHA3-${__httpcSha3Bits(bits)}`),
  },
  subtle: __httpcSubtle,
  getRandomValues(array) {
    if (!ArrayBuffer.isView(array) || array instanceof DataView) {
      throw new TypeError("crypto.getRandomValues: expected an integer TypedArray");
    }
    const bytes = new Uint8Array(array.buffer, array.byteOffset, array.byteLength);
    const random = __httpcB64ToBytes(
      __httpcCryptoOps("random", { length: bytes.length }).data,
    );
    bytes.set(random);
    return array;
  },
  randomUUID() {
    const bytes = new Uint8Array(16);
    __httpcCryptoApi.getRandomValues(bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = "";
    for (let i = 0; i < bytes.length; i++) {
      hex += (bytes[i] < 16 ? "0" : "") + bytes[i].toString(16);
    }
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  },
};

globalThis.CryptoKey = CryptoKey;
globalThis.crypto = __httpcCryptoApi;
globalThis.string2byteArray = (text) => __httpcUtf8Encode(String(text));

const __httpcJwtKey = (key) => {
  if (key instanceof CryptoKey) return { kind: "key", id: key.__id };
  if (typeof key === "string") {
    if (key.indexOf("-----BEGIN ") !== -1) return { kind: "pem", data: key };
    return { kind: "text", data: key };
  }
  if (key instanceof ArrayBuffer || ArrayBuffer.isView(key) || Array.isArray(key)) {
    return { kind: "bytes", data: __httpcBytesToB64(__httpcToBytes(key, "jwt key")) };
  }
  throw new Error("jwt: key must be a string, byte array, or CryptoKey");
};

const __httpcJwtPayload = (payload) => {
  if (typeof payload === "string") return payload;
  if (payload instanceof ArrayBuffer || ArrayBuffer.isView(payload)) {
    return __httpcUtf8Decode(__httpcToBytes(payload, "jwt payload"));
  }
  if (payload !== null && typeof payload === "object") return JSON.stringify(payload);
  throw new Error("jwt.sign: payload must be an object, JSON string, or byte array");
};

globalThis.jwt = {
  sign(payload, key, options) {
    const envelope = __httpcCryptoOps("jwtSign", {
      payload: __httpcJwtPayload(payload),
      key: __httpcJwtKey(key),
      options: options || {},
    });
    return envelope.token;
  },
  verify(token, key, options) {
    const envelope = __httpcCryptoOps("jwtVerify", {
      token: String(token),
      key: __httpcJwtKey(key),
      options: options || {},
    });
    if (!envelope.valid) throw new Error(envelope.message || "invalid token");
    return envelope.payload;
  },
  decode(token) {
    const envelope = __httpcCryptoOps("jwtDecode", { token: String(token) });
    return {
      header: envelope.header,
      payload: envelope.payload,
      signature: envelope.signature,
    };
  },
};
