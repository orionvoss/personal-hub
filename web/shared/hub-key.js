// The complete canonical ASCII key is the HKDF input, also used by the owner CLI and MCP.
const encoder = new TextEncoder();
async function importRoot(value) {
  if (!/^phubk2_[0-9a-f]{64}$/.test(value))
    throw new Error("请输入完整的 Hub 访问密钥（phubk2_ 开头）。");
  if (!globalThis.crypto?.subtle)
    throw new Error("请使用 HTTPS 或本机回环地址登录。浏览器需要支持 Web Crypto。");
  const bytes = encoder.encode(value);
  try {
    return await crypto.subtle.importKey("raw", bytes, "HKDF", false, ["deriveBits"]);
  } finally {
    bytes.fill(0);
  }
}

async function derive(root, purpose) {
  return new Uint8Array(await crypto.subtle.deriveBits({
    name: "HKDF", hash: "SHA-256", salt: new Uint8Array(),
    info: encoder.encode("personal-hub/" + purpose + "/v1"),
  }, root, 256));
}

async function vaultMaterial(root) {
  const bytes = await derive(root, "vault");
  try {
    // Feed the existing per-vault, salted wrapping scheme without a second password.
    return await crypto.subtle.importKey("raw", bytes, "PBKDF2", false, ["deriveKey"]);
  } finally {
    bytes.fill(0);
  }
}

export async function deriveVaultKey(value) {
  return vaultMaterial(await importRoot(value));
}

export async function deriveLoginKeys(value) {
  const root = await importRoot(value);
  const bytes = await derive(root, "auth");
  try {
    const authKey = "phuba1_" + Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
    return { authKey, vaultKey: await vaultMaterial(root) };
  } finally {
    bytes.fill(0);
  }
}
