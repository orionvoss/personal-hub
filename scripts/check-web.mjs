// Native browser sources have no bundler. Check syntax plus the small number of
// shared persistence/security boundaries without a browser-framework dependency.
import { readdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { checkOfflineShell } from "./check-offline-shell.mjs";
import { checkOfflineState } from "./check-offline-state.mjs";
import { checkVaultCrypto } from "./check-vault-crypto.mjs";

async function sources(directory) {
  const files = [];
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = new URL(entry.name + (entry.isDirectory() ? "/" : ""), directory);
    if (entry.isDirectory()) files.push(...await sources(path));
    else if (entry.isFile() && entry.name.endsWith(".js")) files.push(path);
  }
  return files;
}
for (const file of await sources(new URL("../web/", import.meta.url))) {
  const checked = spawnSync(process.execPath, ["--check", fileURLToPath(file)], { encoding: "utf8", windowsHide: true });
  if (checked.error) throw checked.error;
  if (checked.status !== 0) throw new Error(checked.stderr || checked.stdout || "Browser source syntax check failed");
}
await checkOfflineShell();
await checkOfflineState();
await checkVaultCrypto();
console.log("web-check=passed; syntax, static shell, offline state and vault crypto boundaries");
