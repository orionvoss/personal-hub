import { $, node } from "/assets/shared/dom.js";
import { kinds, validData } from "./snapshot.js";
import { on, show, status } from "./session.js";
const parts = [
  { title: "标题", keys: ["title"] },
  { title: "分类", keys: ["collection"] },
  { title: "标签", keys: ["tags"] },
  { title: "关联", keys: ["links"] },
  { title: "正文／备注", keys: ["content"] },
  { title: "书签网址", keys: ["url"] },
  { title: "文件内容（哈希与大小）", keys: ["file.hash", "file.bytes"] },
  { title: "下载文件名", keys: ["file.filename"] },
  { title: "文件类型说明", keys: ["file.content_type"] },
];
const get = (data, path) => path.split(".").reduce((value, key) => value?.[key], data);
function set(data, path, value) {
  const keys = path.split(".");
  if (keys.length === 1) data[keys[0]] = structuredClone(value);
  else data[keys[0]][keys[1]] = structuredClone(value);
}
export function createMaterialConflicts({ io }) {
  let active = null,
    serial = 0,
    busy = false;
  function reset() {
    serial++;
    active = null;
    busy = false;
    $("conflict-list").replaceChildren();
    $("conflict-detail").replaceChildren();
  }
  function controls() {
    const blocked = !io.online?.() || busy;
    $("load-conflicts").disabled = blocked;
    for (const id of ["conflict-list", "conflict-detail"])
      for (const n of $(id).querySelectorAll("button,select")) n.disabled = blocked;
  }
  async function run(action) {
    if (!io.online() || busy) return;
    busy = true;
    controls();
    try {
      await action();
    } finally {
      busy = false;
      controls();
    }
  }
  async function list(after = "") {
    const own = io.session,
      r = await io.api("/sync/conflicts" + (after ? "?after=" + encodeURIComponent(after) : ""));
    if (own !== io.session) return;
    for (const c of r.conflicts.filter((v) => v.entity_type === "material")) {
      const button = node("button", "资料 " + c.entity_id + " · 查看候选");
      button.onclick = () => run(() => open(c.id)).catch(show);
      $("conflict-list").append(button);
    }
    if (r.has_more) {
      const button = node("button", "继续查找下一页资料冲突");
      button.onclick = () =>
        run(async () => {
          await list(r.next_after);
          button.remove();
        }).catch(show);
      $("conflict-list").append(button);
    } else if (!$("conflict-list").children.length)
      $("conflict-list").append(node("p", "没有待处理的资料冲突。"));
  }
  async function open(id) {
    const own = io.session,
      ticket = ++serial,
      { conflict: c } = await io.api("/sync/conflicts/" + id);
    if (own !== io.session || ticket !== serial) return;
    if (c.entity_type !== "material") throw new Error("不是资料冲突。");
    active = c;
    const detail = $("conflict-detail");
    detail.replaceChildren(
      node("h3", (kinds[c.local?.kind] || "资料") + " · " + c.entity_id),
      node(
        "p",
        "完整候选保留原版本与文件引用。选择文件内容时，哈希与大小必须成对选择；不会重新上传或覆盖文件字节。",
      ),
    );
    const table = node("table"),
      head = node("tr"),
      row = node("tr");
    for (const [key, title] of [
      ["base", "共同旧值"],
      ["local", "本地候选"],
      ["remote", "冲突时服务器值"],
      ["current", "现在服务器值"],
    ]) {
      head.append(node("th", title));
      const cell = node("td");
      cell.dataset.label = title;
      cell.append(node("pre", c[key] ? JSON.stringify(c[key], null, 2) : "不存在／无基准"));
      row.append(cell);
    }
    const thead = node("thead"),
      tbody = node("tbody");
    thead.append(head);
    tbody.append(row);
    table.append(thead, tbody);
    detail.append(table);
    if (c.resolved) {
      detail.append(node("p", "此冲突已处理。"));
      return;
    }
    if (c.generation !== own.generation) {
      detail.append(node("p", "此候选属于其他同步世代，当前不能提交。"));
      return;
    }
    const keep = node("button", "保留现在服务器值");
    keep.onclick = () => run(() => decide("keep_remote")).catch(show);
    detail.append(keep);
    for (const d of c.decisions || [])
      if (d.status === null && d.client_id === own.clientId) {
        const button = node("button", "继续提交此前保存的决定");
        button.onclick = () => run(() => apply(c.id, d.id)).catch(show);
        detail.append(button);
      }
    if (!c.base_available) {
      detail.append(node("p", "共同基准不可用。请保留候选并重建同步基线后核对。"));
      return;
    }
    if (!c.local || !Object.hasOwn(kinds, c.local.kind)) return;
    const deleted = !!c.current?.deleted;
    if (!(deleted && c.local.deleted)) {
      const local = node(
        "button",
        deleted
          ? "把完整本地候选另建为新资料"
          : c.local.deleted
            ? "明确删除现在服务器资料"
            : "提交完整本地候选",
      );
      local.onclick = () =>
        run(() =>
          decide(
            deleted ? "recreate" : "submit",
            command(c, c.local.deleted ? null : c.local.data, deleted),
          ),
        ).catch(show);
      detail.append(local);
    }
    const left = c.local.data,
      right = c.current?.data;
    if (
      left &&
      right &&
      !c.local.deleted &&
      !c.current.deleted &&
      c.local.kind === c.current.kind
    ) {
      const section = node("section"),
        choices = [];
      section.append(node("h4", "逐字段明确选择"));
      for (const part of parts) {
        if (part.keys[0].startsWith("file.") && c.local.kind !== "file") continue;
        if (part.keys[0] === "url" && c.local.kind !== "bookmark") continue;
        if (
          JSON.stringify(part.keys.map((key) => get(left, key))) ===
          JSON.stringify(part.keys.map((key) => get(right, key)))
        )
          continue;
        const label = node("label", part.title),
          select = node("select");
        select.append(
          new Option("请选择", ""),
          new Option("本地候选", "local"),
          new Option("现在服务器值", "current"),
        );
        label.append(select);
        section.append(label);
        choices.push({ ...part, select });
      }
      if (choices.length) {
        const button = node("button", "提交逐字段选择结果");
        button.onclick = () =>
          run(() => {
            if (choices.some((part) => !part.select.value))
              throw new Error("请明确选择每个不同字段。");
            const data = structuredClone(right);
            for (const { keys, select } of choices)
              for (const key of keys)
                set(data, key, get(select.value === "local" ? left : right, key));
            return decide("submit", command(c, data, false));
          }).catch(show);
        section.append(button);
        detail.append(section);
      }
    }
  }
  function command(c, data, recreate) {
    if (data && !validData(c.local.kind, data))
      throw new Error("合并后的资料不符合字段限制，请重新核对。");
    return {
      material_id: recreate ? crypto.randomUUID() : c.entity_id,
      operation: data
        ? recreate || !c.current
          ? { type: "create", kind: c.local.kind, data }
          : { type: "replace", data }
        : { type: "delete" },
    };
  }
  async function apply(id, decisionId) {
    const own = io.session,
      result = await io.commit("/sync/conflicts/" + id + "/apply", "POST", {
        decision_id: decisionId,
      });
    if (own === io.session && !io.pending) {
      await open(id);
      if (result) status("资料冲突决定已确认。");
    }
  }
  async function decide(action, command) {
    const c = active,
      own = io.session;
    if (!c) return;
    const id = crypto.randomUUID(),
      body = { decision_id: id, expected_version: c.current?.version || 0, action, confirm: true };
    if (command)
      body.command = {
        ...command,
        request_id: id,
        base_version: action === "recreate" ? 0 : body.expected_version,
      };
    const result = await io.commit("/sync/conflicts/" + c.id + "/decision", "POST", body);
    if (own === io.session && result?.saved) await apply(c.id, id);
  }
  on("load-conflicts", "click", () =>
    run(async () => {
      $("conflict-list").replaceChildren();
      $("conflict-detail").replaceChildren();
      await list();
    }),
  );
  return { reset, controls };
}
