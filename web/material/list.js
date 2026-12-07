import { $, node } from "/assets/shared/dom.js";
import { objects, current, kinds, validateMaterial, fileSize, validId } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { createReferenceList } from "/assets/domains.js";
const byId = (a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
const lower = (value) => value.replace(/[A-Z]/g, (character) => character.toLowerCase());
const allMaterials = { kind: "", collection: null, tag: "", q: "" };
export function createMaterialList({ io, edit }) {
  let selected = null,
    applied = allMaterials,
    next = null,
    serial = 0,
    detailSerial = 0,
    busy = false,
    downloadBusy = false;
  const references = createReferenceList({ io, container: $("detail-links") });
  function reset() {
    serial++;
    detailSerial++;
    selected = null;
    applied = allMaterials;
    renderConditions();
    $("material-filter-options").open = false;
    next = null;
    busy = false;
    downloadBusy = false;
    references.reset();
    $("materials").replaceChildren();
    $("material-detail").hidden = true;
    $("material-workspace").classList.remove("has-detail");
    for (const id of [
      "detail-title",
      "detail-meta",
      "detail-content",
      "detail-tags",
      "detail-source",
      "detail-links",
      "list-status",
      "collection-count",
      "material-collections",
      "material-tags",
    ])
      $(id).replaceChildren();
    $("filter-collection").replaceChildren(new Option("全部分类", ""));
    for (const id of ["filter-kind", "filter-tag", "query"]) $(id).value = "";
    $("more-materials").hidden = true;
  }
  function controls() {
    const enabled = io.available?.();
    for (const id of [
      "apply-search", "more-materials", "clear-material-filters",
    ]) $(id).setAttribute("aria-disabled", String(!enabled || busy));
    $("edit-material").setAttribute("aria-disabled", String(!enabled || !selected));
    $("delete-material").setAttribute("aria-disabled", String(!io.online?.() || !selected));
    for (const b of $("materials").querySelectorAll("button"))
      b.setAttribute("aria-disabled", String(!enabled || busy));
    for (const b of $("detail-source").querySelectorAll("button"))
      b.disabled = !io.online?.() || downloadBusy;
  }
  function choices() {
    const all = objects(io),
      collections = [...new Set(all.map((s) => s.data.collection).filter(Boolean))].sort(),
      tags = [...new Set(all.flatMap((s) => s.data.tags))].sort(),
      chosen = $("filter-collection").value;
    $("filter-collection").replaceChildren(
      new Option("全部分类", ""),
      new Option("未分类", "__unfiled__"),
    );
    const selectedCollection = chosen.startsWith("collection:") ? chosen.slice(11) : "";
    for (const c of new Set([...collections, selectedCollection, applied.collection].filter(Boolean)))
      $("filter-collection").append(new Option(c, "collection:" + c));
    $("filter-collection").value = chosen;
    $("material-collections").replaceChildren(...collections.map((v) => new Option(v, v)));
    $("material-tags").replaceChildren(...tags.map((v) => new Option(v, v)));
    $("collection-count").textContent = all.length + " 项资料 · " + collections.length + " 个分类";
  }
  function filter() {
    const collection = $("filter-collection").value;
    return {
      kind: $("filter-kind").value,
      collection:
        collection === "__unfiled__"
          ? ""
          : collection.startsWith("collection:")
            ? collection.slice(11)
            : null,
      tag: $("filter-tag").value.trim(),
      q: $("query").value.trim(),
    };
  }
  function renderConditions() {
    const labels = [];
    if (applied.q) labels.push("关键词 " + applied.q);
    if (applied.kind) labels.push("类型 " + kinds[applied.kind]);
    if (applied.collection !== null) labels.push("分类 " + (applied.collection || "未分类"));
    if (applied.tag) labels.push("标签 " + applied.tag);
    $("material-conditions").replaceChildren(...labels.map((label) => node("li", label)));
    $("material-applied").hidden = !labels.length;
  }
  function rowButton(id) {
    return [...$("materials").children].find((row) => row.dataset.materialId === id)
      ?.querySelector("button");
  }
  function offlineList(f, after) {
    const q = lower(f.q);
    return objects(io)
      .filter(
        (s) =>
          (!f.kind || s.kind === f.kind) &&
          (f.collection === null || s.data.collection === f.collection) &&
          (!f.tag || s.data.tags.includes(f.tag)) &&
          (!q ||
            lower(
              [
                s.data.title,
                s.data.collection,
                s.data.content,
                s.data.url || "",
                s.data.file?.filename || "",
              ].join(" "),
            ).includes(q) ||
            s.data.tags.some((tag) => lower(tag).includes(q))) &&
          (!after || s.id > after),
      )
      .sort(byId);
  }
  async function load({ append = false, conditions = applied } = {}) {
    const own = io.session;
    if (!own) return;
    const ticket = ++serial;
    busy = true;
    controls();
    try {
      choices();
      const f = conditions, after = append ? next : null;
      let items, hasMore, nextAfter;
      if (own.offline) {
        const matches = offlineList(f, after);
        items = matches.slice(0, 25);
        hasMore = matches.length > 25;
        nextAfter = hasMore ? items.at(-1).id : null;
      } else {
        const query = new URLSearchParams({ limit: "25" });
        for (const key of ["kind", "tag", "q"]) if (f[key]) query.set(key, f[key]);
        if (f.collection !== null) query.set("collection", f.collection);
        if (after) query.set("after", after);
        const response = await io.api("/materials/entries?" + query);
        items = response.items;
        hasMore = response.has_more;
        nextAfter = response.next_after;
        if (
          !Array.isArray(items) ||
          items.length > 25 ||
          typeof hasMore !== "boolean" ||
          (hasMore && !validId(nextAfter))
        )
          throw new Error("资料列表格式无效。");
        for (const item of items) validateMaterial(item);
      }
      if (own !== io.session || ticket !== serial) return;
      const active = document.activeElement;
      const focusedRow = active.closest("#materials [data-material-id]")?.dataset.materialId;
      const focusedMore = active === $("more-materials");
      const focusedClear = active === $("clear-material-filters");
      if (!append) $("materials").replaceChildren();
      for (const s of items) {
        if (s.deleted) continue;
        const row = node("li"),
          button = node("button", s.data.title);
        row.dataset.materialId = s.id;
        row.classList.toggle("is-selected", selected?.id === s.id);
        if (selected?.id === s.id) button.setAttribute("aria-current", "true");
        button.onclick = () => open(s.id, s).catch(show);
        row.append(
          button,
          node(
            "span",
            kinds[s.kind] +
              " · " +
              (s.data.collection || "未分类") +
              (s.data.file ? " · " + fileSize(s.data.file.bytes) : ""),
          ),
          node("small", s.data.tags.map((t) => "#" + t).join(" ")),
        );
        $("materials").append(row);
      }
      if (!$("materials").children.length)
        $("materials").append(
          node("li", "没有符合条件的资料。可调整筛选，或创建新的笔记、文件、书签。"),
        );
      next = hasMore ? nextAfter : null;
      $("more-materials").hidden = !hasMore;
      applied = f;
      renderConditions();
      $("list-status").textContent = [
        own.offline ? "离线副本" : "",
        $("materials").querySelectorAll("[data-material-id]").length + " 项结果",
        hasMore ? "还有下一页" : "",
      ].filter(Boolean).join(" · ");
      if (focusedRow && !append) (rowButton(focusedRow) || $("query")).focus();
      if (focusedMore && !hasMore) (rowButton(items[0]?.id) || $("query")).focus();
      if (focusedClear && $("material-applied").hidden) $("query").focus();
      if (selected) {
        const latest = current(io, selected.id);
        if (latest?.deleted) {
          closeDetail($("material-detail").contains(document.activeElement));
        } else if (latest && latest.version !== selected.version) {
          selected = structuredClone(latest);
          renderDetail();
        }
      }
    } catch (error) {
      if (own === io.session && ticket === serial)
        $("list-status").textContent = "查找未完成，请重试。" + error.message;
      throw error;
    } finally {
      if (own === io.session && ticket === serial) {
        busy = false;
        controls();
      }
    }
  }
  async function open(id, fallback = null) {
    if (!io.available() || busy) return;
    const own = io.session,
      ticket = ++detailSerial;
    let s;
    if (own.offline) s = current(io, id) || fallback;
    else s = (await io.api("/materials/entries/" + encodeURIComponent(id))).material;
    if (own !== io.session || ticket !== detailSerial) return;
    if (!s || s.deleted) {
      status("这项资料已删除或尚未同步到本机。", true);
      return;
    }
    validateMaterial(s);
    selected = structuredClone(s);
    renderDetail();
    $("material-detail").scrollTop = 0;
    $("detail-title").focus({ preventScroll: true });
    if (window.matchMedia("(max-width: 900px)").matches)
      $("material-workspace").scrollIntoView({ block: "start" });
  }
  function closeDetail(focus = true) {
    const previous = selected?.id;
    detailSerial++;
    selected = null;
    references.reset();
    $("material-detail").hidden = true;
    $("material-workspace").classList.remove("has-detail");
    for (const row of $("materials").children) {
      row.classList.remove("is-selected");
      row.querySelector("button")?.removeAttribute("aria-current");
    }
    if (focus) (rowButton(previous) || $("query")).focus();
  }
  function renderDetail() {
    const s = selected;
    if (!s) return;
    $("material-detail").hidden = false;
    $("material-workspace").classList.add("has-detail");
    for (const row of $("materials").children) {
      const active = row.dataset.materialId === s.id;
      row.classList.toggle("is-selected", active);
      const button = row.querySelector("button");
      if (active) button?.setAttribute("aria-current", "true");
      else button?.removeAttribute("aria-current");
    }
    $("detail-title").textContent = s.data.title;
    $("detail-meta").textContent =
      kinds[s.kind] +
      " · " +
      (s.data.collection || "未分类") +
      " · 版本 " +
      s.version +
      " · " +
      s.id;
    $("detail-content").textContent =
      s.data.content || "（暂无" + (s.kind === "note" ? "正文" : "备注") + "）";
    $("detail-tags").replaceChildren(...s.data.tags.map((v) => node("span", v)));
    const source = $("detail-source");
    source.replaceChildren();
    if (s.kind === "bookmark") {
      const a = node("a", s.data.url);
      a.href = s.data.url;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      source.append(a, node("p", "仅保存书签网址和备注；链接内容未抓取或归档。", "meta"));
    }
    if (s.kind === "file") {
      source.append(
        node(
          "p",
          s.data.file.filename +
            " · " +
            fileSize(s.data.file.bytes) +
            " · " +
            s.data.file.content_type,
        ),
      );
      const button = node("button", "下载文件");
      button.onclick = () => download(s).catch(show);
      source.append(
        button,
        node("p", "下载为附件，不在页面执行或预览文件。离线不提供文件字节。", "meta"),
      );
    }
    references.render(s.data.links);
    controls();
  }
  async function download(s) {
    if (!io.online() || downloadBusy) return;
    const own = io.session;
    downloadBusy = true;
    controls();
    try {
      const response = await io.binary("/materials/blobs/" + s.data.file.hash),
        blob = await response.blob();
      if (own !== io.session) return;
      if (blob.size !== s.data.file.bytes) throw new Error("下载文件大小与保存记录不符。");
      const url = URL.createObjectURL(new Blob([blob], { type: "application/octet-stream" })),
        anchor = node("a");
      anchor.href = url;
      anchor.download = s.data.file.filename.replace(/[\\/\u0000-\u001f]/g, "_");
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      status("文件已交给浏览器下载。");
    } finally {
      if (own === io.session) {
        downloadBusy = false;
        controls();
      }
    }
  }
  on("search-form", "submit", (event) => {
    event.preventDefault();
    if (io.available() && !busy) return load({ conditions: filter() });
  });
  on("more-materials", "click", () => {
    if (io.available() && !busy && next) return load({ append: true });
  });
  on("clear-material-filters", "click", () => {
    if (!io.available() || busy) return;
    for (const id of ["filter-kind", "filter-collection", "filter-tag", "query"]) $(id).value = "";
    return load({ conditions: allMaterials });
  });
  on("close-material", "click", () => closeDetail());
  on("edit-material", "click", (event) => selected && edit(selected.kind, selected, event.currentTarget));
  on("delete-material", "click", async () => {
    if (!io.online() || !selected) return;
    const s = selected;
    if (
      !confirm(
        "删除“" + s.data.title + "”？已保存的旧版本与冲突候选保留；此操作不会删除本机独立草稿。",
      )
    )
      return;
    return io.command(s.id, s.version, { type: "delete" });
  });
  return { reset, controls, load, open };
}
