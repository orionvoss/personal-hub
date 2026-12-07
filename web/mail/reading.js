import { $, node } from "/assets/shared/dom.js";
import { readHtml } from "./content.js";
import { failure, on } from "./session.js";

export function createMailReading(io) {
  const textPane = $("message-text"), htmlPane = $("message-html"),
    preview = $("read-html"), plain = $("read-text"),
    external = $("preview-external"), choice = $("preview-external-choice"),
    links = $("message-links"), notice = $("preview-status");
  let detail = null, parsed = null, serial = 0, view = "text";

  function controls() {
    if (view !== "text" && (!io.session || io.session.offline || io.session.baseline)) return showText();
    const hasHtml = Boolean(detail?.content.html), canPreview = hasHtml && !parsed?.oversize;
    $("message-reading-modes").hidden = !hasHtml;
    preview.setAttribute("aria-disabled", String(!io.online?.() || !canPreview || view !== "text"));
    plain.setAttribute("aria-disabled", String(view === "text"));
    preview.setAttribute("aria-pressed", String(view !== "text"));
    plain.setAttribute("aria-pressed", String(view === "text"));
    choice.hidden = view !== "html";
    external.disabled = !io.online?.() || view !== "html";
  }

  function showText() {
    serial++;
    view = "text";
    external.checked = false;
    htmlPane.replaceChildren();
    htmlPane.hidden = true;
    textPane.hidden = false;
    notice.classList.remove("error");
    notice.textContent = parsed?.oversize ? "HTML 超过预览大小上限，可以阅读纯文本。" : "";
    controls();
  }

  function render(selected) {
    const same = selected?.mail.id === detail?.mail.id && selected?.mail.version === detail?.mail.version;
    if (selected?.content !== detail?.content) {
      const html = selected?.content.html || "";
      parsed = html ? { ...readHtml(html), oversize: new Blob([html]).size > 4 * 1024 * 1024 } : null;
      $("message-body").textContent = selected?.content.text || parsed?.text || "（空正文）";
      links.replaceChildren();
      for (const [href, label] of parsed?.links || []) {
        const row = node("li"), anchor = node("a", label && label !== href ? label + " · " + href : href);
        anchor.href = href;
        anchor.target = "_blank";
        anchor.rel = "noopener noreferrer";
        row.append(anchor);
        links.append(row);
      }
      links.closest("details").hidden = !links.childElementCount;
    }
    detail = selected;
    if (!same) showText(); else controls();
  }

  async function showHtml(images) {
    const own = io.session, selected = detail;
    if (!io.online?.() || !selected?.content.html || parsed?.oversize) return;
    const request = ++serial;
    view = "loading";
    htmlPane.replaceChildren();
    htmlPane.hidden = true;
    textPane.hidden = false;
    notice.textContent = "正在加载 HTML 预览…";
    controls();
    try {
      const value = await io.api("/mail/messages/" + selected.mail.id + "/preview-ticket", "POST", {
        version: selected.mail.version, external_images: images,
      });
      if (request !== serial || own !== io.session || selected !== detail) return;
      if (typeof value.ticket !== "string" || !/^[a-f0-9]{64}$/.test(value.ticket)) throw failure("invalid_response");
      const frame = node("iframe");
      frame.title = "邮件 HTML 预览";
      frame.setAttribute("sandbox", "allow-popups allow-popups-to-escape-sandbox");
      frame.referrerPolicy = "no-referrer";
      frame.src = "/mail/preview?ticket=" + value.ticket;
      htmlPane.replaceChildren(frame);
      htmlPane.hidden = false;
      textPane.hidden = true;
      external.checked = images;
      view = "html";
      notice.classList.remove("error");
      notice.textContent = "";
      controls();
      if (document.activeElement === document.body && plain.getClientRects().length) plain.focus();
    } catch (error) {
      if (request !== serial || own !== io.session || selected !== detail) return;
      showText();
      notice.textContent = "HTML 预览暂不可用。可继续阅读纯文本，或再次选择 HTML 预览。";
      notice.classList.add("error");
      if (document.activeElement === document.body && preview.getClientRects().length) preview.focus();
      throw error;
    }
  }

  on("read-text", "click", () => { if (view !== "text") showText(); });
  on("read-html", "click", () => { if (view === "text") return showHtml(false); });
  on("preview-external", "change", () => showHtml(external.checked));
  return { controls, render, showText };
}
