import { offlineChanged } from "/assets/shared/offline.js";
import { validateMail } from "./snapshot.js";
import { failure, status } from "./session.js";

export function readHtml(html) {
  const template = document.createElement("template");
  template.innerHTML = html;
  template.content
    .querySelectorAll(
      "script,style,template,head,noscript,form,iframe,object,embed,svg,math,link,meta,base",
    )
    .forEach((n) => n.remove());
  const links = new Map();
  for (const anchor of template.content.querySelectorAll("a[href]")) {
    const href = anchor.getAttribute("href");
    if (href.length > 4096 || /[\u0000-\u001f\u007f]/.test(href)) continue;
    let url;
    try { url = new URL(href.trim()); } catch { continue; }
    if (!["http:", "https:", "mailto:"].includes(url.protocol) || url.username || url.password) continue;
    if (!links.has(url.href)) links.set(url.href, anchor.textContent.trim().slice(0, 160));
  }
  template.content
    .querySelectorAll("img")
    .forEach((n) => n.replaceWith(document.createTextNode(n.getAttribute("alt") || "")));
  template.content
    .querySelectorAll("br")
    .forEach((n) => n.replaceWith(document.createTextNode("\n")));
  template.content
    .querySelectorAll("p,div,li,tr,section,article,h1,h2,h3,h4,blockquote,pre")
    .forEach((n) => {
      n.before(document.createTextNode("\n"));
      n.after(document.createTextNode("\n"));
    });
  return {
    text: (template.content.textContent || "").replace(/\n[\t ]*\n(?:[\t ]*\n)+/g, "\n\n").trim(),
    links,
  };
}
export const htmlText = (html) => readHtml(html).text;
export function saveFile(blob, name) {
  const anchor = document.createElement("a"),
    url = URL.createObjectURL(blob);
  anchor.href = url;
  anchor.download = (name || "attachment").replace(/[\\/\u0000-\u001f]/g, "_");
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// Cache an immutable body within the owning generation, even across local edits.
export function createMessageContent({ io }) {
  async function cached(own = io.session) {
    if (!own) throw failure("cancelled");
    const entries = await io.access.loadCache("mailDetails", own);
    if (own !== io.session) throw failure("cancelled");
    return entries.filter((e) => e.generation === own.generation);
  }
  async function content(snapshot) {
    const own = io.session;
    if (!own) throw failure("cancelled");
    const local = async () => {
      const hit = (await cached(own)).find(
        (e) => e.id === snapshot.id && (e.version === snapshot.version || (e.bodyHash && e.bodyHash === snapshot.data.body?.hash)),
      );
      if (!hit) throw failure("mail_content_not_cached");
      return { mail: snapshot, content: structuredClone(hit.content) };
    };
    if (own.offline) return local();
    let result;
    try {
      result = await io.api("/mail/messages/" + snapshot.id + "/content");
    } catch (error) {
      if (error.code !== "network") throw error;
      offlineChanged(own, true);
      return local();
    }
    if (own !== io.session) throw failure("cancelled");
    validateMail(result.mail);
    if (
      result.mail.id !== snapshot.id ||
      typeof result.content?.text !== "string" ||
      typeof result.content?.html !== "string"
    )
      throw failure("invalid_mail_content");
    const bytes = new TextEncoder().encode(JSON.stringify(result.content)).length;
    if (bytes <= 8388608) {
      const value = {
        id: snapshot.id,
        version: result.mail.version,
        generation: own.generation,
        bodyHash: result.mail.data.body?.hash ?? null,
        content: result.content,
        bytes,
      };
      try {
        await io.access.updateCache("mailDetails", own, () => own === io.session, (entries) => {
          const previous = entries.at(-1);
          if (previous?.id === value.id && previous.generation === value.generation
              && (previous.version === value.version || (value.bodyHash && previous.bodyHash === value.bodyHash))) return entries;
          const all = entries
            .filter((e) => e.id !== snapshot.id && e.generation === own.generation)
            .concat(value);
          let total = all.reduce((n, e) => n + e.bytes, 0);
          while (all.length > 20 || total > 8388608) total -= all.shift().bytes;
          return all;
        });
      } catch (error) {
        if (own !== io.session || error.code === "cancelled") throw error;
        status("已取得正文，本机缓存暂不可用。", true);
      }
    } else status("此正文超过本机 8 MiB 缓存上限，仅在线展示，未截断服务器内容。", true);
    if (own !== io.session) throw failure("cancelled");
    return result;
  }
  async function download(hash, name) {
    const own = io.session,
      r = await io.binary("/mail/blobs/" + hash),
      blob = await r.blob();
    if (own !== io.session) return;
    saveFile(blob, name);
  }
  return { cached, content, download };
}
