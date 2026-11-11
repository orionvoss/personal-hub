import { $, node } from "/assets/shared/dom.js";
import { decryptItem, encryptItem } from "./crypto.js";
import { notice, show, on } from "./session.js";
const fields = [
  ["title", "标题"],
  ["username", "用户名"],
  ["password", "密码"],
  ["url", "网址"],
  ["note", "备注"],
  ["tags", "标签"],
  ["links", "关联"],
];
export function createVaultConflicts({ io, secrets, beginRewrap }) {
  let current = null,
    plain = null,
    serial = 0,
    working = false;
  function reset() {
    serial++;
    current = null;
    plain = null;
    working = false;
    $("conflict-list").replaceChildren();
    $("conflict-detail").replaceChildren();
  }
  function clearSecrets() {
    serial++;
    plain = null;
    current = null;
    working = false;
    $("conflict-detail").replaceChildren();
  }
  function canRead() {
    return (
      io.session &&
      !io.session.offline &&
      !io.pending &&
      !io.busy &&
      !io.accessing &&
      !io.preparing &&
      !working
    );
  }
  function controls() {
    $("load-conflicts").disabled = !canRead();
    $("conflict-list")
      .querySelectorAll("button")
      .forEach((n) => (n.disabled = !canRead()));
    $("conflict-detail")
      .querySelectorAll("button,select")
      .forEach(
        (n) => (n.disabled = !canRead() || (n.dataset.secret === "true" && !secrets.unlocked)),
      );
  }
  async function run(action) {
    if (!canRead()) return;
    working = true;
    controls();
    try {
      await action();
    } finally {
      working = false;
      controls();
    }
  }
  async function list(after = "") {
    const own = io.session,
      response = await io.api(
        "/sync/conflicts" + (after ? "?after=" + encodeURIComponent(after) : ""),
      );
    if (own !== io.session) return;
    for (const conflict of response.conflicts.filter((c) => c.entity_type === "vault")) {
      const button = node("button", "密码库对象 " + conflict.entity_id + " · 查看候选");
      button.onclick = () => run(() => open(conflict.id)).catch(show);
      $("conflict-list").append(button);
    }
    if (response.has_more) {
      const next = node("button", "继续查找下一页密码库冲突");
      next.onclick = () =>
        run(async () => {
          await list(response.next_after);
          next.remove();
        }).catch(show);
      $("conflict-list").append(next);
    } else if (!$("conflict-list").children.length)
      $("conflict-list").append(node("p", "没有待处理的密码库冲突。"));
  }
  async function open(id) {
    const own = io.session,
      ticket = ++serial,
      { conflict } = await io.api("/vault/conflicts/" + id);
    if (own !== io.session || ticket !== serial) return;
    if (conflict.entity_type !== "vault") throw new Error("不是密码库冲突。");
    current = conflict;
    plain = null;
    const detail = $("conflict-detail");
    detail.replaceChildren(
      node("h3", "对象 " + conflict.entity_id),
      node(
        "p",
        "共同版本 " +
          (conflict.base?.version ?? "不可用") +
          " · 当前版本 " +
          (conflict.current?.version || 0) +
          "。所有比较只在本机解密。",
      ),
    );
    if (conflict.resolved) {
      detail.append(node("p", "此冲突已经处理。"));
      return;
    }
    if (conflict.generation !== own.generation) {
      detail.append(node("p", "此候选属于其他数据世代，不能在当前上下文提交。"));
      return;
    }
    if (!conflict.base_available)
      detail.append(
        node("p", "共同基准不可用。请保留候选、恢复完整基线后重新编辑；此处不能提交本地候选。"),
      );
    const keep = node("button", "保留现在的服务器值");
    keep.onclick = () => run(() => decide("keep_remote")).catch(show);
    detail.append(keep);
    if (conflict.entity_id === "vault-header") {
      detail.append(
        node(
          "p",
          "主密码变更冲突不允许直接采用旧包装密钥。你可以保留当前头，或用当前可解锁的头重新设置主密码。",
        ),
      );
      const rewrap = node("button", "用当前头重新设置主密码");
      rewrap.onclick = () => beginRewrap(conflict);
      detail.append(rewrap);
      pendingDecisions(conflict);
      return;
    }
    if (!secrets.unlocked) {
      detail.append(node("p", "请先解锁密码库，再重新打开此冲突比较条目。"));
      pendingDecisions(conflict);
      return;
    }
    const token = secrets.ticket(),
      decoded = {};
    for (const name of ["base", "local", "remote", "current"]) {
      const snapshot = conflict[name];
      if (!snapshot || snapshot.deleted) {
        decoded[name] = null;
        continue;
      }
      decoded[name] = await decryptItem(
        secrets.key,
        secrets.header.data,
        snapshot.id,
        snapshot.data,
      );
      secrets.assert(token);
      if (ticket !== serial || own !== io.session) return;
    }
    plain = decoded;
    renderComparison(conflict, decoded, detail);
    if (conflict.base_available) {
      const local = node(
        "button",
        conflict.current?.deleted
          ? "将本地候选重新加密为新条目"
          : conflict.local?.deleted
            ? "按本地候选删除条目"
            : "采用本地候选并重新加密",
      );
      local.dataset.secret = "true";
      local.onclick = () => run(() => chooseLocal()).catch(show);
      if (conflict.current?.deleted && conflict.local?.deleted) local.disabled = true;
      else detail.append(local);
      if (decoded.local && decoded.current) manual(conflict, decoded, detail);
    }
    pendingDecisions(conflict);
  }
  function renderComparison(conflict, decoded, detail) {
    const table = node("table"),
      head = node("tr"),
      row = node("tr");
    for (const [name, label] of [
      ["base", "共同旧值"],
      ["local", "本地候选"],
      ["remote", "冲突时服务器值"],
      ["current", "现在服务器值"],
    ]) {
      head.append(node("th", label));
      const cell = node("td");
      cell.dataset.label = label;
      const value = decoded[name];
      if (!value) cell.append(node("p", conflict[name]?.deleted ? "已删除" : "不存在或无共同基准"));
      else
        for (const [field, title] of fields) {
          const content = node(
            "p",
            title +
              "：" +
              (field === "password"
                ? "••••••••"
                : typeof value[field] === "string"
                  ? value[field]
                  : JSON.stringify(value[field])),
          );
          cell.append(content);
          if (field === "password") {
            const reveal = node("button", "显示此候选密码");
            reveal.dataset.secret = "true";
            let shown = false;
            reveal.onclick = () => {
              if (!secrets.unlocked) return;
              shown = !shown;
              content.textContent = title + "：" + (shown ? value.password : "••••••••");
              reveal.textContent = shown ? "遮蔽此候选密码" : "显示此候选密码";
            };
            cell.append(reveal);
          }
        }
      row.append(cell);
    }
    const thead = node("thead"),
      body = node("tbody");
    thead.append(head);
    body.append(row);
    table.append(thead, body);
    detail.append(table);
  }
  function manual(conflict, decoded, detail) {
    const section = node("section"),
      choices = [];
    section.append(node("h4", "逐项选择"));
    for (const [field, title] of fields) {
      if (JSON.stringify(decoded.local[field]) === JSON.stringify(decoded.current[field])) continue;
      const label = node("label", title),
        select = node("select");
      select.dataset.secret = "true";
      select.setAttribute("aria-label", title + "采用哪一端");
      select.append(
        new Option("请选择", ""),
        new Option("本地候选", "local"),
        new Option("现在服务器值", "current"),
      );
      label.append(select);
      section.append(label);
      choices.push({ field, select });
    }
    if (!choices.length) return;
    const submit = node("button", "加密并提交逐项选择结果");
    submit.dataset.secret = "true";
    submit.onclick = () =>
      run(async () => {
        if (current !== conflict || plain !== decoded || !secrets.unlocked)
          throw new Error("请重新打开当前冲突。");
        if (choices.some((c) => !c.select.value)) throw new Error("请明确选择每个不同字段。");
        const value = structuredClone(decoded.current);
        for (const c of choices) value[c.field] = structuredClone(decoded[c.select.value][c.field]);
        await putChoice(value, false);
      }).catch(show);
    section.append(submit);
    detail.append(section);
  }
  async function chooseLocal() {
    if (!current || !plain || !secrets.unlocked) return;
    if (current.local?.deleted) {
      if (current.current?.deleted) throw new Error("当前已删除，请保留当前值。");
      return decide("submit", {
        vault_object_id: current.entity_id,
        operation: { type: "delete" },
      });
    }
    if (!plain.local) throw new Error("本地候选无法解密。");
    await putChoice(plain.local, !!current.current?.deleted);
  }
  async function putChoice(value, recreate) {
    const token = secrets.ticket(),
      conflict = current,
      id = recreate ? crypto.randomUUID() : conflict.entity_id;
    const data = await encryptItem(secrets.key, secrets.header.data, id, value);
    secrets.assert(token);
    if (current !== conflict) return;
    return decide(recreate ? "recreate" : "submit", {
      vault_object_id: id,
      operation: { type: "put", data },
    });
  }
  async function apply(id, decisionId) {
    const own = io.session;
    const result = await io.commit("/vault/conflicts/" + id + "/apply", "POST", {
      decision_id: decisionId,
    });
    if (own !== io.session) return;
    if (result) notice("冲突处理已确认。");
    if (!io.pending) await open(id);
  }
  async function decide(action, command, chosen = current) {
    if (
      !chosen ||
      chosen !== current ||
      chosen.resolved ||
      chosen.generation !== io.session?.generation
    )
      return;
    const own = io.session,
      id = chosen.id,
      decisionId = crypto.randomUUID(),
      version = chosen.current?.version || 0;
    const body = { decision_id: decisionId, expected_version: version, action, confirm: true };
    if (command)
      body.command = {
        ...command,
        request_id: decisionId,
        base_version: action === "recreate" ? 0 : version,
      };
    const result = await io.commit("/vault/conflicts/" + id + "/decision", "POST", body);
    if (own !== io.session || !result?.saved) return;
    await apply(id, decisionId);
  }
  function pendingDecisions(conflict) {
    for (const decision of conflict.decisions || []) {
      if (decision.status !== null || decision.client_id !== io.session.clientId) continue;
      const button = node("button", "继续提交已保存的密文决定");
      button.onclick = () => run(() => apply(conflict.id, decision.id)).catch(show);
      $("conflict-detail").append(button);
    }
  }
  async function submitRewrap(conflict, data) {
    // The caller derived this new wrap from a just-fetched, current decryptable header.
    if (current !== conflict) throw new Error("冲突页面已变化，请重新读取。");
    return decide(
      "submit",
      { vault_object_id: "vault-header", operation: { type: "rewrap", data } },
      conflict,
    );
  }
  on("load-conflicts", "click", () =>
    run(async () => {
      $("conflict-list").replaceChildren();
      $("conflict-detail").replaceChildren();
      await list();
    }),
  );
  return { reset, clearSecrets, controls, submitRewrap, open };
}
