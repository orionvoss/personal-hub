import { $ } from "/assets/shared/dom.js";
import {
  kinds,
  current,
  validId,
  validData,
  validFile,
  parseTags,
  parseLinks,
  fileSize,
} from "./snapshot.js";
import { on, status } from "./session.js";
import { createReferencePicker } from "/assets/domains.js";
export function createMaterialEditor({ io }) {
  let editing = null,
    file = null,
    serial = 0;
  const fields = [
    "title",
    "collection",
    "tags",
    "content",
    "url",
    "links",
    "filename",
    "content-type",
  ];
  const references = createReferencePicker({ io, target: $("editor-links") });
  function reset() {
    serial++;
    editing = null;
    file = null;
    for (const name of fields) $("editor-" + name).value = "";
    references.reset();
    $("editor-upload").value = "";
    $("editor-upload-progress").hidden = true;
    $("editor-meta").textContent = "";
    $("editor-file-status").textContent = "";
    if ($("editor-dialog").open) $("editor-dialog").close();
  }
  function controls() {
    const enabled = io.available?.(),
      online = io.online?.();
    for (const kind of Object.keys(kinds)) $("new-" + kind).disabled = !enabled;
    for (const name of fields) $("editor-" + name).disabled = !enabled || !editing;
    $("editor-upload").disabled = !online || !editing;
    $("save-local").disabled = !enabled || !editing;
    $("save-material").disabled = !online || !editing;
    $("editor-close").disabled = !!io.preparing || !!io.busy;
    $("editor-url-row").hidden = editing?.kind !== "bookmark";
    $("editor-file-row").hidden = editing?.kind !== "file";
    references.controls();
  }
  function capture() {
    if (!editing) return null;
    return {
      id: editing.draftId,
      entityId: editing.id,
      createId: editing.id,
      snapshot: editing.snapshot,
      form: {
        kind: editing.kind,
        values: Object.fromEntries(fields.map((name) => [name, $("editor-" + name).value])),
        file: structuredClone(file),
      },
    };
  }
  function data() {
    const form = capture().form,
      v = form.values;
    const value = {
      title: v.title.trim(),
      collection: v.collection.trim(),
      tags: parseTags(v.tags),
      links: parseLinks(v.links),
      content: v.content,
      url: form.kind === "bookmark" ? v.url.trim() : null,
      file:
        form.kind === "file" && file
          ? { ...file, filename: v.filename.trim(), content_type: v["content-type"].trim() }
          : null,
    };
    if (!validData(form.kind, value))
      throw new Error(
        "请核对标题、网址、文件及字段限制：正文 64 KiB，分类 128 字节，最多 32 个标签或关联；文件须先上传。",
      );
    return value;
  }
  function install(kind, snapshot = null, record = null) {
    editing = {
      id: record?.entityId || snapshot?.id || crypto.randomUUID(),
      kind,
      snapshot: snapshot ? structuredClone(snapshot) : null,
      draftId: record?.id || crypto.randomUUID(),
      revision: 0,
    };
    const d = snapshot?.data || {
      title: "",
      collection: "",
      tags: [],
      content: "",
      url: null,
      links: [],
      file: null,
    };
    file = structuredClone(d.file);
    const values = {
      title: d.title,
      collection: d.collection,
      tags: d.tags.join(", "),
      content: d.content,
      url: d.url || "",
      links: d.links.map((v) => v.kind + ":" + v.id).join("\n"),
      filename: d.file?.filename || "",
      "content-type": d.file?.content_type || "application/octet-stream",
    };
    for (const name of fields)
      $("editor-" + name).value = record ? record.form.values[name] : values[name];
    $("material-editor-options").open = ["collection", "tags", "links"].some(
      (name) => $("editor-" + name).value.trim(),
    );
    if (record) file = structuredClone(record.form.file);
    $("editor-heading").textContent = (snapshot ? "编辑" : "新建") + kinds[kind];
    $("editor-content-label").textContent = kind === "note" ? "正文" : "备注";
    $("editor-upload").value = "";
    const latest = current(io, editing.id);
    $("editor-meta").textContent =
      kinds[kind] +
      " · " +
      editing.id +
      " · 原版本 " +
      (snapshot?.version || 0) +
      (latest && latest.version !== (snapshot?.version || 0)
        ? " · 服务器已有其他版本，提交时需手动处理冲突"
        : "");
    renderFile();
    if (!$("editor-dialog").open) $("editor-dialog").showModal();
    io.drafts.begin("material-entry");
    controls();
    $("editor-title").focus();
  }
  async function open(kind, snapshot = null) {
    if (!io.available()) return;
    const own = io.session,
      ticket = ++serial;
    io.preparing = true;
    io.lock();
    try {
      io.drafts.autoSave("material-entry");
      await io.drafts.flush();
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own === io.session && ticket === serial && io.available()) install(kind, snapshot);
  }
  function input() {
    if (editing) {
      editing.revision++;
      io.drafts.autoSave("material-entry");
    }
  }
  function renderFile() {
    $("editor-file-status").textContent = file
      ? "已上传文件内容 · " + fileSize(file.bytes) + " · " + file.hash
      : "尚未上传文件。文件字节不会保存到浏览器离线草稿。";
  }
  async function upload() {
    if (!io.online() || !editing) return;
    const selected = $("editor-upload").files[0];
    $("editor-upload").value = "";
    if (!selected) return;
    if (selected.size > 33554432) throw new Error("单文件最多 32 MiB。");
    const metadata = {
      hash: "0".repeat(64),
      bytes: selected.size,
      filename: selected.name,
      content_type: selected.type || "application/octet-stream",
    };
    if (!validFile(metadata))
      throw new Error("文件名须为有效名称，最多 255 字节，不能包含路径或控制字符。");
    const own = io.session,
      item = editing,
      ticket = serial,
      progress = $("editor-upload-progress");
    io.preparing = true;
    io.lock();
    progress.value = 0;
    progress.hidden = false;
    $("editor-file-status").textContent = "正在上传文件…";
    try {
      const response = await io.binary("/materials/blobs", {
        method: "POST", body: selected,
        progress(loaded, total) {
          if (own !== io.session || item !== editing || ticket !== serial) return;
          progress.value = total ? Math.min(100, Math.floor(100 * loaded / total)) : 100;
          $("editor-file-status").textContent = progress.value === 100 ? "已发送，正在校验保存…"
            : "已上传 " + progress.value + "%";
        },
      }),
        value = await response.json();
      if (own !== io.session || item !== editing || ticket !== serial) return;
      if (!/^[a-f0-9]{64}$/.test(value.hash) || value.bytes !== selected.size)
        throw new Error("文件保存回执无效。");
      file = { ...metadata, hash: value.hash };
      $("editor-filename").value = file.filename;
      $("editor-content-type").value = file.content_type;
      if (!$("editor-title").value) $("editor-title").value = file.filename;
      renderFile();
      input();
      await io.drafts.flush();
      if (own === io.session && item === editing)
        status("文件内容已上传。核对元数据后明确保存资料。");
    } catch (error) {
      if (own === io.session && item === editing && ticket === serial) renderFile();
      throw error;
    } finally {
      if (own === io.session) {
        progress.hidden = true;
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function save() {
    if (!io.available() || !editing) return;
    const own = io.session,
      item = editing,
      revision = item.revision,
      value = data();
    io.preparing = true;
    io.lock();
    let record;
    try {
      record = await io.drafts.saveCurrent("material-entry", { announce: false });
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own !== io.session || item !== editing || revision !== item.revision) return;
    if (own.offline) {
      status("资料已保存为本机草稿，联网后请核对并明确提交。");
      return;
    }
    return io.command(
      item.id,
      item.snapshot?.version || 0,
      item.snapshot
        ? { type: "replace", data: value }
        : { type: "create", kind: item.kind, data: value },
      { draftId: record.id, draftRevision: record.revision },
    );
  }
  function confirmed(result, item) {
    if (editing && result.material?.id === editing.id && item.draftId === editing.draftId) reset();
  }
  function mountDrafts() {
    io.drafts.register("material-entry", {
      capture,
      restore: async (record) => {
        const f = record.form;
        if (
          !validId(record.entityId) ||
          !Object.hasOwn(kinds, f.kind) ||
          !fields.every((name) => typeof f.values?.[name] === "string") ||
          (f.file !== null && !validFile(f.file))
        )
          throw new Error("此资料草稿格式不匹配，请导出保留内容核对。");
        serial++;
        install(f.kind, record.snapshot, record);
      },
      label: (record) =>
        (kinds[record.form.kind] || "资料") + " · " + (record.form.values.title || "未命名草稿"),
    });
  }
  for (const kind of Object.keys(kinds)) on("new-" + kind, "click", () => open(kind));
  on("editor-upload", "change", upload);
  on("save-local", "click", () => io.drafts.saveCurrent("material-entry"));
  on("editor-form", "submit", (event) => {
    event.preventDefault();
    return save();
  });
  $("editor-form").addEventListener("input", input);
  $("editor-form").addEventListener("change", input);
  on("editor-close", "click", async () => {
    if (io.preparing || io.busy) return;
    const own = io.session,
      item = editing;
    io.drafts.autoSave("material-entry");
    await io.drafts.flush();
    if (own === io.session && item === editing) reset();
  });
  $("editor-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("editor-close").click();
  });
  return { reset, controls, open, mountDrafts, confirmed };
}
