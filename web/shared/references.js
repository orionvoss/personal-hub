import { node } from "/assets/shared/dom.js";

const validId = (id) => typeof id === "string" && /^[\w-]{1,64}$/.test(id);
const available = (io) =>
  !!io.session &&
  !io.busy &&
  !io.accessing &&
  !io.preparing &&
  !io.loading &&
  !io.pending &&
  !io.session.syncing &&
  !io.session.syncIncomplete;

export function createReferenceTools(domains, { defaultKind } = {}) {
  const byKind = Object.fromEntries(domains.map((domain) => [domain.kind, domain]));
  const referenceKinds = Object.fromEntries(domains.map((domain) => [domain.kind, domain.label]));
  const validLink = (link) => link && Object.hasOwn(byKind, link.kind) && validId(link.id);

  function referenceHref(kind, id) {
    if (!validLink({ kind, id })) return null;
    return byKind[kind].href(id);
  }

  function validItem(item) {
    return (
      validLink(item) &&
      typeof item.title === "string" &&
      typeof item.detail === "string" &&
      item.href === referenceHref(item.kind, item.id)
    );
  }

  async function searchReferences(io, { kind = "", q = "", limit = 20 } = {}) {
    const own = io.session;
    if (!own || own.offline) throw new Error("关联查找和全局搜索需要联网。");
    if (kind && !Object.hasOwn(referenceKinds, kind)) throw new Error("请选择支持的对象类型。");
    q = q.trim();
    if (!kind && !q) throw new Error("请输入关键词，或先选择一种对象类型。");
    if (new TextEncoder().encode(q).length > 256)
      throw new Error("搜索关键词最多 256 字节，请缩短关键词。");
    const query = new URLSearchParams({ q, limit: String(limit) });
    if (kind) query.set("kind", kind);
    const result = await io.api("/search?" + query);
    if (own !== io.session) throw new Error("会话已改变。");
    if (
      !Array.isArray(result.items) ||
      result.items.length > limit ||
      !result.items.every(validItem) ||
      typeof result.has_more !== "boolean"
    )
      throw new Error("搜索结果格式无效。");
    return result;
  }

  function cachedReference(io, link) {
    const snapshot = io.session?.state.get(link.kind + ":" + link.id);
    if (!snapshot || snapshot.deleted) return null;
    const title = byKind[link.kind]?.cachedTitle?.(snapshot) || referenceKinds[link.kind];
    return {
      ...link,
      title,
      detail: "离线副本 · 版本 " + snapshot.version,
      href: referenceHref(link.kind, link.id),
    };
  }

  async function resolve(io, link) {
    if (io.session.offline) return cachedReference(io, link);
    const result = await io.api("/references?" + new URLSearchParams(link));
    if (
      result.item !== null &&
      (!validItem(result.item) || result.item.kind !== link.kind || result.item.id !== link.id)
    )
      throw new Error("关联结果格式无效。");
    return result.item;
  }

  function createReferenceList({ io, container }) {
    let serial = 0;
    function reset() {
      serial++;
      container.replaceChildren();
    }
    async function render(links, remove) {
      const own = io.session,
        ticket = ++serial;
      container.replaceChildren();
      if (!own) return;
      const selected = Array.isArray(links) ? links.slice(0, 32) : [];
      if (!selected.length) {
        container.append(node("li", "暂无关联。"));
        return;
      }
      const rows = selected.map((link, index) => {
        const row = node("li"),
          text = node(
            "span",
            validLink(link)
              ? referenceKinds[link.kind] + " · " + link.id + " · 正在核对…"
              : "关联格式待核对：" + (link?.kind || "") + ":" + (link?.id || ""),
          );
        row.append(text);
        if (remove) {
          const drop = node("button", "移除引用");
          drop.type = "button";
          drop.onclick = () => {
            if (available(io)) remove(index);
          };
          drop.disabled = !available(io);
          row.append(" ", drop);
        }
        container.append(row);
        return { text, link };
      });
      await Promise.all(
        rows.map(async ({ text, link }) => {
          if (!validLink(link)) return;
          try {
            const item = await resolve(io, link);
            if (own !== io.session || ticket !== serial) return;
            text.replaceChildren();
            if (item) {
              const anchor = node("a", item.title || "未命名对象");
              anchor.href = item.href;
              text.append(
                anchor,
                node(
                  "small",
                  " · " + referenceKinds[link.kind] + " · " + item.detail + " · " + link.id,
                ),
              );
            } else
              text.textContent =
                referenceKinds[link.kind] +
                ":" +
                link.id +
                (own.offline
                  ? " · 本机未缓存或已删除，联网后核对"
                  : " · 目标已删除或不可用，原引用仍保留");
          } catch (error) {
            if (own === io.session && ticket === serial)
              text.textContent =
                referenceKinds[link.kind] + ":" + link.id + " · 暂无法核对，原引用仍保留";
          }
        }),
      );
    }
    return { reset, render };
  }

  function createReferencePicker({ io, target }) {
    const section = node("section", undefined, "reference-picker"),
      heading = node("h3", "选择关联"),
      controlsRow = node("div", undefined, "reference-controls"),
      kindLabel = node("label", "对象类型"),
      kind = node("select"),
      queryLabel = node("label", "关键词"),
      query = node("input"),
      search = node("button", "查找对象"),
      message = node("p", "联网可按类型和关键词查找；离线可保留或编辑已有引用。", "meta"),
      results = node("ul", undefined, "reference-results"),
      selected = node("ul", undefined, "reference-selected");
    query.type = "search";
    query.maxLength = 256;
    search.type = "button";
    for (const [value, label] of Object.entries(referenceKinds))
      kind.append(new Option(label, value));
    kind.value = defaultKind && Object.hasOwn(referenceKinds, defaultKind)
      ? defaultKind
      : (domains[0]?.kind || "");
    kindLabel.append(kind);
    queryLabel.append(query);
    controlsRow.append(kindLabel, queryLabel, search);
    section.append(heading, controlsRow, message, results, selected);
    const label = target.closest("label"),
      advanced = node("details"),
      summary = node("summary", "高级：直接编辑类型与 ID");
    label.before(section);
    label.replaceWith(advanced);
    advanced.append(summary, label);
    const selectedView = createReferenceList({ io, container: selected });
    let serial = 0,
      busy = false,
      timer = null,
      lastValue = null,
      lastOwner = null;
    const raw = () =>
      target.value
        .split(/\r?\n/)
        .map((value) => value.trim())
        .filter(Boolean);
    function values() {
      return raw().map((value) => {
        const i = value.indexOf(":");
        return { kind: value.slice(0, i), id: value.slice(i + 1) };
      });
    }
    function changed() {
      target.dispatchEvent(new Event("input", { bubbles: true }));
      refresh();
    }
    function refresh() {
      clearTimeout(timer);
      lastValue = target.value;
      lastOwner = io.session;
      selectedView.render(values(), (index) => {
        const lines = raw();
        lines.splice(index, 1);
        target.value = lines.join("\n");
        changed();
      });
      controls();
    }
    function controls() {
      const enabled = available(io) && !target.disabled;
      kind.disabled = query.disabled = search.disabled = !enabled || !!io.session?.offline || busy;
      for (const button of results.querySelectorAll("button")) button.disabled = !enabled || busy;
      for (const button of selected.querySelectorAll("button")) button.disabled = !enabled;
      if (lastValue !== target.value || lastOwner !== io.session) {
        clearTimeout(timer);
        timer = setTimeout(refresh, 0);
      }
    }
    function reset() {
      serial++;
      busy = false;
      clearTimeout(timer);
      lastValue = null;
      lastOwner = null;
      query.value = "";
      results.replaceChildren();
      selectedView.reset();
      message.textContent = "联网可按类型和关键词查找；离线可保留或编辑已有引用。";
    }
    async function find() {
      if (!available(io) || io.session.offline || target.disabled || busy) return;
      const own = io.session,
        ticket = ++serial;
      busy = true;
      controls();
      message.textContent = "正在查找…";
      try {
        const found = await searchReferences(io, { kind: kind.value, q: query.value });
        if (own !== io.session || ticket !== serial) return;
        results.replaceChildren();
        for (const item of found.items) {
          const row = node("li"),
            add = node("button", "添加关联");
          add.type = "button";
          add.onclick = () => {
            if (!available(io) || target.disabled) return;
            const lines = raw(),
              key = item.kind + ":" + item.id;
            if (lines.includes(key)) {
              message.textContent = "此对象已关联。";
              return;
            }
            if (lines.length >= 32) {
              message.textContent = "每个对象最多 32 条关联。";
              return;
            }
            target.value = [...lines, key].join("\n");
            changed();
            message.textContent = "已加入表单，保存后生效。";
          };
          row.append(node("strong", item.title || "未命名对象"), node("p", item.detail, "meta"), add);
          results.append(row);
        }
        message.textContent = found.has_more
          ? "只显示前 20 项，请缩小关键词。"
          : found.items.length
            ? "选择对象将添加引用，不修改目标对象。"
            : "没有符合条件的对象。";
      } catch (error) {
        if (own === io.session && ticket === serial) message.textContent = error.message;
      } finally {
        if (ticket === serial) {
          busy = false;
          controls();
        }
      }
    }
    search.addEventListener("click", find);
    query.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        find();
      }
    });
    for (const field of [query, kind])
      field.addEventListener("input", () => {
        serial++;
        busy = false;
        results.replaceChildren();
        controls();
      });
    target.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(refresh, 250);
    });
    return { controls, reset, refresh };
  }

  return { referenceKinds, referenceHref, searchReferences, createReferenceList, createReferencePicker };
}
// Known navigation state is consumed once and removed before the offline shell is reloaded.
export function mountDeepLink(io, { allowed, open, show = () => {} }) {
  const url = new URL(window.location.href),
    type = url.searchParams.get("open");
  if (!allowed.includes(type)) return;
  const id = url.searchParams.get("id"),
    valid =
      validId(id) &&
      url.searchParams.getAll("id").length === 1 &&
      url.searchParams.getAll("open").length === 1;
  url.searchParams.delete("open");
  url.searchParams.delete("id");
  history.replaceState(history.state, "", url.pathname + url.search + url.hash);
  let pending = true;
  const original = io.lock;
  io.lock = (...args) => {
    const result = original(...args);
    if (pending && available(io)) {
      pending = false;
      const own = io.session;
      queueMicrotask(async () => {
        if (own !== io.session) return;
        try {
          if (!valid) throw new Error("关联入口的对象身份无效。");
          await open(type, id);
        } catch (error) {
          if (own === io.session) show(error);
        }
      });
    }
    return result;
  };
}
