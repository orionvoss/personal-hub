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

export async function deriveLoginKey(value) {
  const root = await importRoot(value);
  const bytes = new Uint8Array(await crypto.subtle.deriveBits({
    name: "HKDF", hash: "SHA-256", salt: new Uint8Array(),
    info: encoder.encode("personal-hub/auth/v1"),
  }, root, 256));
  try {
    return "phuba1_" + Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
  } finally {
    bytes.fill(0);
  }
}
