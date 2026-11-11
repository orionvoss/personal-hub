// Secrets stay in browser memory. Persist only authenticated envelopes.
const enc = new TextEncoder(),
  dec = new TextDecoder("utf-8", { fatal: true });
export const MAX_PLAIN_BYTES = 65536;
const error = () => new Error("密码库数据格式无效或已损坏。");
function object(value, keys) {
  if (
    !value ||
    typeof value !== "object" ||
    Array.isArray(value) ||
    Object.keys(value).sort().join("|") !== [...keys].sort().join("|")
  )
    throw error();
}
export function bytesToBase64(value) {
  let text = "";
  for (let i = 0; i < value.length; i += 8192)
    text += String.fromCharCode(...value.subarray(i, i + 8192));
  return btoa(text);
}
export function base64ToBytes(value, minimum, maximum = minimum) {
  if (
    typeof value !== "string" ||
    value.length > Math.ceil(maximum / 3) * 4 ||
    !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value)
  )
    throw error();
  let bytes;
  try {
    bytes = Uint8Array.from(atob(value), (c) => c.charCodeAt(0));
  } catch (_) {
    throw error();
  }
  if (bytes.length < minimum || bytes.length > maximum || bytesToBase64(bytes) !== value)
    throw error();
  return bytes;
}
export function validId(value) {
  return typeof value === "string" && /^[\w-]{1,64}$/.test(value);
}
function identifiers(data) {
  if (data.format !== 1 || !validId(data.vault_id) || !validId(data.key_id)) throw error();
}
export function validateHeader(data) {
  object(data, ["format", "vault_id", "key_id", "kdf", "wrap"]);
  identifiers(data);
  object(data.kdf, ["name", "hash", "iterations", "salt"]);
  object(data.wrap, ["iv", "ciphertext"]);
  if (data.kdf.name !== "PBKDF2" || data.kdf.hash !== "SHA-256" || data.kdf.iterations !== 600000)
    throw error();
  base64ToBytes(data.kdf.salt, 16);
  base64ToBytes(data.wrap.iv, 12);
  base64ToBytes(data.wrap.ciphertext, 48);
  return data;
}
export function validateItem(data) {
  object(data, ["format", "vault_id", "key_id", "revision_id", "iv", "ciphertext"]);
  identifiers(data);
  if (!validId(data.revision_id)) throw error();
  base64ToBytes(data.iv, 12);
  base64ToBytes(data.ciphertext, 17, MAX_PLAIN_BYTES + 16);
  return data;
}
function text(value, bytes, empty = true) {
  if (typeof value !== "string" || (!empty && !value.trim()) || enc.encode(value).length > bytes)
    throw error();
}
export function validatePlain(value) {
  object(value, ["format", "title", "username", "password", "url", "note", "tags", "links"]);
  if (value.format !== 1) throw error();
  text(value.title, 512);
  text(value.username, 2048);
  text(value.password, 8192);
  text(value.url, 2048);
  text(value.note, 49152);
  if (value.url) {
    let parsed;
    try {
      parsed = new URL(value.url);
    } catch (_) {
      throw error();
    }
    if (!["https:", "http:"].includes(parsed.protocol) || parsed.username || parsed.password)
      throw error();
  }
  if (
    !Array.isArray(value.tags) ||
    value.tags.length > 32 ||
    new Set(value.tags).size !== value.tags.length
  )
    throw error();
  for (const tag of value.tags) text(tag, 128, false);
  if (!Array.isArray(value.links) || value.links.length > 32) throw error();
  const seen = new Set();
  for (const link of value.links) {
    object(link, ["kind", "id"]);
    if (
      !["todo", "event", "project", "finance", "material", "mail"].includes(link.kind) ||
      !validId(link.id)
    )
      throw error();
    const key = link.kind + ":" + link.id;
    if (seen.has(key)) throw error();
    seen.add(key);
  }
  if (enc.encode(JSON.stringify(value)).length > MAX_PLAIN_BYTES) throw error();
  return value;
}
export function requireCrypto() {
  if (
    globalThis.isSecureContext === false ||
    !globalThis.crypto?.subtle ||
    !globalThis.crypto?.getRandomValues
  )
    throw new Error("密码库需要 HTTPS 安全环境及浏览器原生 Web Crypto。");
}
function random(size) {
  requireCrypto();
  return crypto.getRandomValues(new Uint8Array(size));
}
function passwordBytes(password) {
  if (typeof password !== "string") throw error();
  const bytes = enc.encode(password);
  if (!bytes.length || bytes.length > 1024) {
    bytes.fill(0);
    throw new Error("主密码需为 1–1024 个 UTF-8 字节，建议使用长且独立的口令。");
  }
  return bytes;
}
async function kek(password, salt) {
  requireCrypto();
  const bytes = passwordBytes(password);
  try {
    const material = await crypto.subtle.importKey("raw", bytes, "PBKDF2", false, ["deriveKey"]);
    return await crypto.subtle.deriveKey(
      { name: "PBKDF2", hash: "SHA-256", iterations: 600000, salt: base64ToBytes(salt, 16) },
      material,
      { name: "AES-GCM", length: 256 },
      false,
      ["wrapKey", "unwrapKey"],
    );
  } finally {
    bytes.fill(0);
  }
}
function wrapAlgorithm(header) {
  return {
    name: "AES-GCM",
    iv: base64ToBytes(header.wrap.iv, 12),
    tagLength: 128,
    additionalData: enc.encode(
      JSON.stringify([
        "personal-hub-vault-wrap",
        1,
        header.vault_id,
        header.key_id,
        "PBKDF2",
        "SHA-256",
        600000,
        header.kdf.salt,
      ]),
    ),
  };
}
function itemAlgorithm(id, data) {
  if (!validId(id) || id === "vault-header") throw error();
  return {
    name: "AES-GCM",
    iv: base64ToBytes(data.iv, 12),
    tagLength: 128,
    additionalData: enc.encode(
      JSON.stringify([
        "personal-hub-vault-item",
        1,
        data.vault_id,
        data.key_id,
        id,
        data.revision_id,
      ]),
    ),
  };
}
function newHeader(vaultId, keyId) {
  return {
    format: 1,
    vault_id: vaultId,
    key_id: keyId,
    kdf: { name: "PBKDF2", hash: "SHA-256", iterations: 600000, salt: bytesToBase64(random(16)) },
    wrap: { iv: bytesToBase64(random(12)), ciphertext: "" },
  };
}
export async function initializeVault(password) {
  requireCrypto();
  const header = newHeader(crypto.randomUUID(), crypto.randomUUID()),
    bytes = random(32);
  let exportable;
  try {
    exportable = await crypto.subtle.importKey("raw", bytes, "AES-GCM", true, [
      "encrypt",
      "decrypt",
    ]);
    const wrappingKey = await kek(password, header.kdf.salt);
    header.wrap.ciphertext = bytesToBase64(
      new Uint8Array(
        await crypto.subtle.wrapKey("raw", exportable, wrappingKey, wrapAlgorithm(header)),
      ),
    );
    return validateHeader(header);
  } finally {
    bytes.fill(0);
    exportable = null;
  }
}
export async function unlockVault(password, header) {
  validateHeader(header);
  try {
    const wrappingKey = await kek(password, header.kdf.salt);
    return await crypto.subtle.unwrapKey(
      "raw",
      base64ToBytes(header.wrap.ciphertext, 48),
      wrappingKey,
      wrapAlgorithm(header),
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt", "decrypt"],
    );
  } catch (_) {
    throw new Error("主密码不正确或密码库数据已损坏。");
  }
}
export async function rewrapVault(currentPassword, nextPassword, current) {
  validateHeader(current);
  let exportable;
  try {
    const oldKey = await kek(currentPassword, current.kdf.salt);
    try {
      exportable = await crypto.subtle.unwrapKey(
        "raw",
        base64ToBytes(current.wrap.ciphertext, 48),
        oldKey,
        wrapAlgorithm(current),
        { name: "AES-GCM", length: 256 },
        true,
        ["encrypt", "decrypt"],
      );
    } catch (_) {
      throw new Error("主密码不正确或密码库数据已损坏。");
    }
    const next = newHeader(current.vault_id, current.key_id),
      nextKey = await kek(nextPassword, next.kdf.salt);
    next.wrap.ciphertext = bytesToBase64(
      new Uint8Array(await crypto.subtle.wrapKey("raw", exportable, nextKey, wrapAlgorithm(next))),
    );
    return validateHeader(next);
  } finally {
    exportable = null;
  }
}
export async function encryptItem(key, header, id, value) {
  validateHeader(header);
  validatePlain(value);
  const bytes = enc.encode(JSON.stringify(value));
  const data = {
    format: 1,
    vault_id: header.vault_id,
    key_id: header.key_id,
    revision_id: crypto.randomUUID(),
    iv: bytesToBase64(random(12)),
    ciphertext: "",
  };
  try {
    data.ciphertext = bytesToBase64(
      new Uint8Array(await crypto.subtle.encrypt(itemAlgorithm(id, data), key, bytes)),
    );
    return validateItem(data);
  } finally {
    bytes.fill(0);
  }
}
export async function decryptItem(key, header, id, data) {
  validateHeader(header);
  validateItem(data);
  if (data.vault_id !== header.vault_id || data.key_id !== header.key_id) throw error();
  let bytes;
  try {
    bytes = new Uint8Array(
      await crypto.subtle.decrypt(
        itemAlgorithm(id, data),
        key,
        base64ToBytes(data.ciphertext, 17, MAX_PLAIN_BYTES + 16),
      ),
    );
    if (bytes.length > MAX_PLAIN_BYTES) throw error();
    return validatePlain(JSON.parse(dec.decode(bytes)));
  } catch (_) {
    throw new Error("此条目无法认证解密，请保留密文并核对备份。");
  } finally {
    bytes?.fill(0);
  }
}
export function generatePassword(
  length = 24,
  alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*+-=?",
) {
  requireCrypto();
  if (
    !Number.isInteger(length) ||
    length < 12 ||
    length > 128 ||
    typeof alphabet !== "string" ||
    alphabet.length < 2 ||
    alphabet.length > 128 ||
    new Set(alphabet).size !== alphabet.length ||
    !/^[\x21-\x7e]+$/.test(alphabet)
  )
    throw new Error("密码长度需为 12–128，字符集需包含至少两个不同的可见 ASCII 字符。");
  const cutoff = 256 - (256 % alphabet.length);
  let value = "";
  while (value.length < length) {
    const bytes = random(128);
    for (const byte of bytes) {
      if (byte < cutoff) value += alphabet[byte % alphabet.length];
      if (value.length === length) break;
    }
    bytes.fill(0);
  }
  return value;
}
