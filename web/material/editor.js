import { $ } from "/assets/shared/dom.js";
import {
  kinds,
  current,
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
    serial = 0,
    opener = null;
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
    const dialog = $("editor-dialog"), target = opener;
    opener = null;
    editing = null;
    file = null;
    for (const name of fields) $("editor-" + name).value = "";
    references.reset();
    $("editor-upload").value = "";
    $("editor-upload-progress").hidden = true;
    $("editor-meta").textContent = "";
    $("material-save-status").textContent = "";
    fileNotice("");
    if (dialog.open) {
      dialog.close();
      if (target?.getClientRects().length && !target.disabled) target.focus();
      else if (io.session) $("query").focus();
    }
  }
  function controls() {
    const enabled = io.available?.(),
      online = io.online?.();
    for (const kind of Object.keys(kinds))
      $("new-" + kind).setAttribute("aria-disabled", String(!enabled));
    for (const name of fields) $("editor-" + name).disabled = !enabled || !editing;
    $("editor-upload").disabled = !online || !editing;
    $("save-material").disabled = !online || !editing;
    $("editor-close").disabled = !!io.preparing || !!io.busy;
    $("editor-url-row").hidden = editing?.kind !== "bookmark";
    $("editor-file-row").hidden = editing?.kind !== "file";
    references.controls();
  }
  function data() {
    const v = Object.fromEntries(fields.map((name) => [name, $("editor-" + name).value]));
    const value = {
      title: v.title.trim(),
      collection: v.collection.trim(),
      tags: parseTags(v.tags),
      links: parseLinks(v.links),
      content: v.content,
      url: editing.kind === "bookmark" ? v.url.trim() : null,
      file:
        editing.kind === "file" && file
          ? { ...file, filename: v.filename.trim(), content_type: v["content-type"].trim() }
          : null,
    };
    if (!validData(editing.kind, value))
      throw new Error(
        "请核对标题、网址、文件及字段限制：正文 64 KiB，分类 128 字节，最多 32 个标签或关联；文件须先上传。",
      );
    return value;
  }
  function install(kind, snapshot = null, trigger = document.activeElement) {
    if (!$("editor-dialog").open) {
      opener = trigger === document.body ? $("new-" + kind) : trigger;
    }
    editing = {
      id: snapshot?.id || crypto.randomUUID(),
      kind,
      snapshot: snapshot ? structuredClone(snapshot) : null,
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
      $("editor-" + name).value = values[name];
    $("material-editor-options").open = ["collection", "tags", "links"].some(
      (name) => $("editor-" + name).value.trim(),
    );
    $("editor-heading").textContent = snapshot ? "编辑" + kinds[kind]
      : { note: "新建笔记", file: "上传文件", bookmark: "添加书签" }[kind];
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
    controls();
    $("editor-title").focus();
  }
  async function open(kind, snapshot = null, trigger = document.activeElement) {
    if (!io.available()) return;
    serial++;
    install(kind, snapshot, trigger);
  }
  function fileNotice(message, error = false) {
    const notice = $("editor-file-status");
    notice.textContent = message;
    notice.classList.toggle("error", error);
  }
  function renderFile() {
    fileNotice(file
      ? "已上传 " + file.filename + "（" + fileSize(file.bytes) + "）"
      : "尚未上传文件。");
  }
  function uploadFailed(message) {
    fileNotice(message + (file ? " 当前仍引用 " + file.filename + "。" : ""), true);
  }
  async function upload() {
    if (!io.online() || !editing) return;
    const selected = $("editor-upload").files[0];
    $("editor-upload").value = "";
    if (!selected) return;
    if (selected.size > 33554432) return uploadFailed("单文件最多 32 MiB，请重新选择。");
    const metadata = {
      hash: "0".repeat(64),
      bytes: selected.size,
      filename: selected.name,
      content_type: selected.type || "application/octet-stream",
    };
    if (!validFile(metadata))
      return uploadFailed("文件名最多 255 字节，且不能包含路径或控制字符。请改名后重新选择。");
    const own = io.session,
      item = editing,
      ticket = serial,
      progress = $("editor-upload-progress"),
      uploadFocused = document.activeElement === $("editor-upload");
    io.preparing = true;
    io.lock();
    progress.value = 0;
    progress.hidden = false;
    fileNotice("正在上传文件…");
    try {
      const response = await io.binary("/materials/blobs", {
        method: "POST", body: selected,
        progress(loaded, total) {
          if (own !== io.session || item !== editing || ticket !== serial) return;
          progress.value = total ? Math.min(100, Math.floor(100 * loaded / total)) : 100;
          fileNotice(progress.value === 100 ? "已发送，正在校验保存…" : "已上传 " + progress.value + "%");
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
      if (own === io.session && item === editing)
        status("文件内容已上传。核对元数据后明确保存资料。");
    } catch (error) {
      if (own === io.session && item === editing && ticket === serial) {
        uploadFailed("上传未完成。" + error.message + " 请重新选择要上传的文件。");
      }
    } finally {
      if (own === io.session) {
        progress.hidden = true;
        io.preparing = false;
        io.lock();
        if (item === editing && uploadFocused && document.activeElement === document.body)
          $("editor-upload").focus();
      }
    }
  }
  async function save() {
    if (!io.available() || !editing) return;
    const own = io.session,
      item = editing,
      notice = $("material-save-status");
    notice.textContent = "";
    let value;
    try {
      value = data();
    } catch (error) {
      notice.textContent = error.message;
      return;
    }
    if (own.offline) return status("请联网后保存。", true);
    return io.command(
      item.id,
      item.snapshot?.version || 0,
      item.snapshot
        ? { type: "replace", data: value }
        : { type: "create", kind: item.kind, data: value },
    );
  }
  function confirmed(result) {
    if (editing && result.material?.id === editing.id) reset();
  }
  for (const kind of Object.keys(kinds))
    on("new-" + kind, "click", (event) => open(kind, null, event.currentTarget));
  on("editor-upload", "change", upload);
  on("editor-form", "submit", (event) => {
    event.preventDefault();
    return save();
  });
  on("editor-close", "click", async () => {
    if (io.preparing || io.busy) return;
    reset();
  });
  $("editor-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("editor-close").click();
  });
  return { reset, controls, open, confirmed };
}
