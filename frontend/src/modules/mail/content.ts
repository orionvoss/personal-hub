import { offlineChanged } from "@/core/offline";
import type { AccessClient } from "@/core/storage";
import type {
  CachedMailBodyEntry,
  HubError,
  SyncSession,
  WorkspaceIO,
} from "@/core/types";
import type {
  MailContentPayload,
  MailContentResponse,
  MailMessageSnapshot,
} from "./types";
import { mailFailure, validateMail } from "./validation";

export const MAX_PREVIEW_HTML_BYTES = 4 * 1024 * 1024;
export const MAX_BODY_CACHE_ENTRIES = 20;
export const MAX_BODY_CACHE_BYTES = 8 * 1024 * 1024;

// eslint-disable-next-line no-control-regex
const HREF_CTRL_RE = /[\u0000-\u001f\u007f]/;

export interface SafeHtmlSummary {
  text: string;
  links: { href: string; label: string }[];
  oversize: boolean;
}

// Linear single-pass stripper: drops only `style` attributes inside HTML start tags
// and `<style>...</style>` blocks before feeding inert `<template>.innerHTML`, so
// Blink's HTML parser does not emit `style-src 'self'` CSP violations on host document.
function stripInlineStylesForTemplate(html: string): string {
  const len = html.length;
  let out = "";
  let i = 0;

  const isSpace = (ch: string | undefined) =>
    ch === " " || ch === "\t" || ch === "\n" || ch === "\r" || ch === "\f";
  const isNameChar = (ch: string | undefined) =>
    ch !== undefined &&
    ((ch >= "a" && ch <= "z") ||
      (ch >= "A" && ch <= "Z") ||
      (ch >= "0" && ch <= "9") ||
      ch === "-" ||
      ch === "_" ||
      ch === ":");

  while (i < len) {
    const lt = html.indexOf("<", i);
    if (lt === -1) {
      out += html.slice(i);
      break;
    }
    out += html.slice(i, lt);

    // HTML comment: <!-- ... -->
    if (html.startsWith("<!--", lt)) {
      const start = lt + 4;
      const close = /--!?>/g;
      close.lastIndex = start;
      if (html[start] === ">") i = start + 1;
      else if (html.startsWith("->", start)) i = start + 2;
      else i = close.test(html) ? close.lastIndex : len;
      continue;
    }

    // Closing tag or declaration/PI: pass through verbatim.
    const nextChar = html[lt + 1] ?? "";
    if (nextChar === "/" || nextChar === "!" || nextChar === "?") {
      const gt = html.indexOf(">", lt + 1);
      const next = gt === -1 ? len : gt + 1;
      out += html.slice(lt, next);
      i = next;
      continue;
    }

    // Parse start tag name.
    let j = lt + 1;
    while (j < len && isNameChar(html[j])) j++;
    const tagName = html.slice(lt + 1, j).toLowerCase();
    if (!tagName) {
      out += "<";
      i = lt + 1;
      continue;
    }

    // Rebuild start tag preserving every attribute except `style`.
    let tagOut = html.slice(lt, j);
    i = len; // Truncated tags may end before the attribute loop runs.
    while (j < len) {
      const wsStart = j;
      while (j < len && isSpace(html[j])) j++;
      if (j >= len) {
        tagOut += html.slice(wsStart);
        i = len;
        break;
      }
      if (html[j] === ">") {
        tagOut += html.slice(wsStart, j + 1);
        i = j + 1;
        break;
      }
      if (html[j] === "/" && html[j + 1] === ">") {
        tagOut += html.slice(wsStart, j + 2);
        i = j + 2;
        break;
      }

      const attrStart = j;
      while (
        j < len &&
        !isSpace(html[j]) &&
        html[j] !== "=" &&
        html[j] !== ">" &&
        html[j] !== "/"
      ) {
        j++;
      }
      if (j === attrStart) {
        tagOut += html.slice(wsStart, j + 1);
        j++;
        continue;
      }
      const attrName = html.slice(attrStart, j).toLowerCase();
      let afterName = j;
      while (afterName < len && isSpace(html[afterName])) afterName++;

      if (html[afterName] === "=") {
        let valStart = afterName + 1;
        while (valStart < len && isSpace(html[valStart])) valStart++;
        const quote = html[valStart];
        if (quote === '"' || quote === "'") {
          const close = html.indexOf(quote, valStart + 1);
          j = close === -1 ? len : close + 1;
        } else {
          j = valStart;
          while (j < len && !isSpace(html[j]) && html[j] !== ">") j++;
        }
      }

      if (attrName !== "style") {
        tagOut += html.slice(wsStart, j);
      }
      if (j >= len) {
        i = len;
        break;
      }
    }
    // Match ASCII end tags on the original input. Unicode case conversion
    // can change string length. Title/textarea contents aren't markup.
    if (["style", "script", "title", "textarea"].includes(tagName)) {
      const close = new RegExp("</" + tagName + "(?=[\\t\\n\\f\\r />])[^>]*>", "ig");
      close.lastIndex = i;
      const end = close.exec(html);
      if (tagName === "style" || tagName === "script") {
        if (end) i = close.lastIndex;
        else if (!tagOut.endsWith("/>")) i = len;
        continue;
      }
      const next = end ? close.lastIndex : len;
      tagOut += html.slice(i, next);
      i = next;
    }
    out += tagOut;
  }

  return out;
}

export function readSafeHtml(html: string): SafeHtmlSummary {
  const oversize = new Blob([html]).size > MAX_PREVIEW_HTML_BYTES;
  const template = document.createElement("template");
  template.innerHTML = stripInlineStylesForTemplate(html);
  template.content
    .querySelectorAll(
      "script,style,template,head,title,noscript,form,iframe,object,embed,svg,math,link,meta,base",
    )
    .forEach((el) => el.remove());

  const linkMap = new Map<string, string>();
  for (const anchor of template.content.querySelectorAll("a[href]")) {
    const rawHref = anchor.getAttribute("href");
    if (!rawHref || rawHref.length > 4096 || HREF_CTRL_RE.test(rawHref)) {
      continue;
    }
    let parsed: URL;
    try {
      parsed = new URL(rawHref.trim());
    } catch {
      continue;
    }
    if (
      !["http:", "https:", "mailto:"].includes(parsed.protocol) ||
      parsed.username ||
      parsed.password
    ) {
      continue;
    }
    if (!linkMap.has(parsed.href)) {
      linkMap.set(
        parsed.href,
        (anchor.textContent || "").trim().slice(0, 160),
      );
    }
  }

  template.content
    .querySelectorAll("img")
    .forEach((el) =>
      el.replaceWith(document.createTextNode(el.getAttribute("alt") || "")),
    );
  template.content
    .querySelectorAll("br")
    .forEach((el) => el.replaceWith(document.createTextNode("\n")));
  template.content
    .querySelectorAll("p,div,li,tr,section,article,h1,h2,h3,h4,blockquote,pre")
    .forEach((el) => {
      el.before(document.createTextNode("\n"));
      el.after(document.createTextNode("\n"));
    });

  return {
    text: (template.content.textContent || "")
      .replace(/\n[\t ]*\n(?:[\t ]*\n)+/g, "\n\n")
      .trim(),
    links: [...linkMap.entries()].map(([href, label]) => ({ href, label })),
    oversize,
  };
}

export function saveDownloadedFile(blob: Blob, name: string): void {
  const anchor = document.createElement("a");
  const url = URL.createObjectURL(blob);
  anchor.href = url;
  // eslint-disable-next-line no-control-regex
  anchor.download = (name || "attachment").replace(/[\\/\u0000-\u001f]/g, "_");
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function loadCachedMailBodies(
  io: WorkspaceIO,
  access: AccessClient,
  own: SyncSession | null = io.session,
): Promise<CachedMailBodyEntry[]> {
  if (!own) throw mailFailure("cancelled");
  const entries = await access.loadCache("mailDetails", own);
  if (own !== io.session) throw mailFailure("cancelled");
  return entries.filter((entry) => entry.generation === own.generation);
}

export function findCachedMailBody(
  entries: CachedMailBodyEntry[],
  snapshot: MailMessageSnapshot,
): CachedMailBodyEntry | undefined {
  const bodyHash = snapshot.data?.body?.hash ?? null;
  return entries.find(
    (entry) =>
      entry.id === snapshot.id &&
      (entry.version === snapshot.version ||
        (Boolean(entry.bodyHash) && entry.bodyHash === bodyHash)),
  );
}

export async function fetchMailContent(
  io: WorkspaceIO,
  access: AccessClient,
  snapshot: MailMessageSnapshot,
  onNotice?: (message: string, isError: boolean) => void,
): Promise<{ mail: MailMessageSnapshot; content: MailContentPayload }> {
  const own = io.session;
  if (!own) throw mailFailure("cancelled");

  const readLocal = async () => {
    const entries = await loadCachedMailBodies(io, access, own);
    const hit = findCachedMailBody(entries, snapshot);
    if (!hit) throw mailFailure("mail_content_not_cached");
    return {
      mail: snapshot,
      content: structuredClone(hit.content),
    };
  };

  if (own.offline) return readLocal();

  let result: MailContentResponse;
  try {
    result = await io.api<MailContentResponse>(
      `/mail/messages/${encodeURIComponent(snapshot.id)}/content${snapshot.data?.trashed_at ? "?trash=true" : ""}`,
    );
  } catch (error) {
    const hubError = error as Partial<HubError> | null;
    if (hubError?.code !== "network") throw error;
    offlineChanged(own, true);
    return readLocal();
  }

  if (own !== io.session) throw mailFailure("cancelled");
  const validated = validateMail(result.mail);
  if (
    validated.kind !== "message" ||
    validated.id !== snapshot.id ||
    typeof result.content?.text !== "string" ||
    typeof result.content?.html !== "string"
  ) {
    throw mailFailure("invalid_mail_content");
  }

  const bytes = new TextEncoder().encode(JSON.stringify(result.content)).length;
  if (bytes <= MAX_BODY_CACHE_BYTES) {
    const value: CachedMailBodyEntry = {
      id: snapshot.id,
      version: validated.version,
      generation: own.generation,
      bodyHash: validated.data?.body?.hash ?? null,
      content: result.content,
      bytes,
    };
    try {
      await access.updateCache(
        "mailDetails",
        own,
        () => own === io.session && !own.state.get(`mail:${snapshot.id}`)?.deleted,
        (entries) => {
          const previous = entries.at(-1);
          if (
            previous?.id === value.id &&
            previous.generation === value.generation &&
            (previous.version === value.version ||
              (Boolean(value.bodyHash) && previous.bodyHash === value.bodyHash))
          ) {
            return entries;
          }
          const all = entries
            .filter(
              (entry) =>
                entry.id !== snapshot.id && entry.generation === own.generation,
            )
            .concat(value);
          let total = all.reduce((sum, entry) => sum + entry.bytes, 0);
          while (
            all.length > MAX_BODY_CACHE_ENTRIES ||
            total > MAX_BODY_CACHE_BYTES
          ) {
            const removed = all.shift();
            total -= removed?.bytes ?? 0;
          }
          return all;
        },
      );
    } catch (error) {
      const code = (error as Partial<HubError> | null)?.code;
      if (own !== io.session || code === "cancelled") throw error;
      onNotice?.("已取得正文，本机缓存暂不可用。", true);
    }
  } else {
    onNotice?.(
      "此正文超过本机 8 MiB 缓存上限，仅在线展示，未截断服务器内容。",
      true,
    );
  }

  if (own !== io.session) throw mailFailure("cancelled");
  return {
    mail: validated,
    content: result.content,
  };
}
