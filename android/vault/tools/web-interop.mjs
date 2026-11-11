// Development-only oracle. This file never reads the user's password database.
import assert from 'node:assert/strict';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { webcrypto } from 'node:crypto';
if (!globalThis.crypto) globalThis.crypto = webcrypto;
const source = await readFile(new URL('../../../web/vault/crypto.js', import.meta.url), 'utf8');
const vault = await import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'));
if (process.argv[2] === '--verify-jvm') {
  const value = JSON.parse(await readFile(process.argv[3], 'utf8'));
  const key = await vault.unlockVault(value.password, value.header);
  assert.deepEqual(await vault.decryptItem(key, value.header, value.id, value.cipher), value.plain);
  const changedKey = await vault.unlockVault(value.next_password, value.changed_header);
  assert.deepEqual(await vault.decryptItem(changedKey, value.changed_header, value.id, value.cipher), value.plain);
  await assert.rejects(() => vault.unlockVault(value.password, value.changed_header));
  const webKey = await vault.unlockVault(value.web_password, value.web_header);
  assert.deepEqual(await vault.decryptItem(webKey, value.web_header, value.web_id, value.android_edit), value.edited_plain);
  console.log('vault-jvm-to-web: passed (create, rewrap, edit)');
} else if (process.argv[2] === '--generate') {
  const password = '  模拟主密码🔐e\u0301  ';
  const plain = { format: 1, title: '仅供跨端验证', username: 'fixture-user', password: 'fixture-password-never-real', url: 'https://example.invalid/login', note: '中文与 emoji 🔐，组合字符 e\u0301，孤立代码单元 \uD800 / \uDC00', tags: ['测试', 'cross-platform'], links: [{ kind: 'todo', id: 'fixture-todo' }] };
  const header = await vault.initializeVault(password);
  const key = await vault.unlockVault(password, header);
  const id = 'fixture-web-entry';
  const cipher = await vault.encryptItem(key, header, id, plain);
  const destination = new URL('../src/test/resources/web-vault-vector.json', import.meta.url);
  await mkdir(new URL('.', destination), { recursive: true });
  await writeFile(destination, JSON.stringify({ password, header, id, cipher, plain }, null, 2) + '\n');
  const deviceDestination = new URL('../src/androidTest/assets/web-vault-vector.json', import.meta.url);
  await mkdir(new URL('.', deviceDestination), { recursive: true });
  await writeFile(deviceDestination, JSON.stringify({ password, header, id, cipher, plain }, null, 2) + '\n');
  console.log('vault-web-vector: generated synthetic test fixture');
} else {
  throw new Error('Use --generate or --verify-jvm <synthetic-result.json>');
}
