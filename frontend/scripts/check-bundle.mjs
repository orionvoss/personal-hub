import { readdir, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dist = path.join(root, "dist");

const ALLOWED_URLS = [
  "http://www.w3.org/2000/svg",
  "http://www.w3.org/1999/xhtml",
  "http://www.w3.org/1998/Math/MathML",
  "http://www.w3.org/1999/xlink",
  "http://www.w3.org/XML/1998/namespace",
  "https://react.dev/errors/",
  "https://tailwindcss.com",
];

const URL_PATTERN = /https?:\/\/[^\s"'`<>)]+/g;
const DATA_URL_PATTERN = /(?:data:(?:image|font|text|application)\/|url\(\s*["']?data:)/i;
const JS_FORBIDDEN = [
  [/\beval\s*\(/, "eval()"],
  [/\bnew\s+Function\s*\(/, "new Function()"],
  [/createElement\(\s*["']style["']\s*\)/, 'createElement("style")'],
];
const CSS_FORBIDDEN = [
  [/@import\b/i, "@import"],
  [/url\(\s*["']?(?:https?:)?\/\//i, "external CSS url()"],
];

async function walk(dir) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...(await walk(full)));
    else if (entry.isFile()) files.push(full);
  }
  return files.sort();
}

function fail(message) {
  console.error(`bundle-check failed: ${message}`);
  process.exit(1);
}

const files = await walk(dist);
const relativeFiles = files.map((file) => path.relative(dist, file).split(path.sep).join("/"));

if (!relativeFiles.includes("index.html")) fail("missing dist/index.html");
const jsFiles = relativeFiles.filter((file) => file.startsWith("assets/app/") && file.endsWith(".js"));
const cssFiles = relativeFiles.filter((file) => file.startsWith("assets/app/") && file.endsWith(".css"));
if (!jsFiles.length) fail("missing built JS under dist/assets/app/");
if (!cssFiles.length) fail("missing built CSS under dist/assets/app/");

for (const rel of relativeFiles) {
  if (rel !== "index.html" && !rel.startsWith("assets/app/")) {
    fail(`unexpected file outside index.html and assets/app/: ${rel}`);
  }
  const content = await readFile(path.join(dist, rel), "utf8");

  if (DATA_URL_PATTERN.test(content)) {
    fail(`${rel}: contains forbidden data: URL`);
  }

  for (const match of content.matchAll(URL_PATTERN)) {
    const url = match[0];
    if (!ALLOWED_URLS.some((prefix) => url.startsWith(prefix))) {
      fail(`${rel}: contains disallowed external URL: ${url}`);
    }
  }

  if (rel === "index.html") {
    if (/<style[\s>]/i.test(content)) fail("index.html contains inline <style>");
    if (/\sstyle\s*=/i.test(content)) fail("index.html contains inline style= attribute");
    if (/\son[a-z]+\s*=/i.test(content)) fail("index.html contains inline event handler");
    for (const match of content.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)) {
      const attrs = match[1] ?? "";
      const body = (match[2] ?? "").trim();
      if (body.length > 0) fail("index.html contains inline <script> body");
      const src = /\bsrc\s*=\s*["']([^"']+)["']/i.exec(attrs)?.[1] ?? "";
      if (!src.startsWith("/assets/app/")) {
        fail(`index.html <script> src must live under /assets/app/: ${src || "(missing)"}`);
      }
    }
    for (const match of content.matchAll(/<link\b([^>]*)>/gi)) {
      const attrs = match[1] ?? "";
      const href = /\bhref\s*=\s*["']([^"']+)["']/i.exec(attrs)?.[1] ?? "";
      if (!href.startsWith("/assets/app/")) {
        fail(`index.html <link> href must live under /assets/app/: ${href || "(missing)"}`);
      }
    }
  }

  if (rel.endsWith(".js")) {
    for (const [pattern, label] of JS_FORBIDDEN) {
      if (pattern.test(content)) fail(`${rel}: contains forbidden ${label}`);
    }
  }

  if (rel.endsWith(".css")) {
    for (const [pattern, label] of CSS_FORBIDDEN) {
      if (pattern.test(content)) fail(`${rel}: contains forbidden ${label}`);
    }
  }
}

console.log(`bundle-check=passed; files=${relativeFiles.length}; js=${jsFiles.length}; css=${cssFiles.length}`);
