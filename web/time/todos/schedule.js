import { $, node } from "/assets/shared/dom.js";
import { on } from "../ui.js";
import { timeRange } from "../dates.js";
import { choiceState, restoreChoice } from "../drafts.js";

// First/additional execution windows and completion time retain independent DST choices.
export function createTodoSchedule({ io, time, calendar, onPlanChange }) {
  let planOriginal = null;
  let extraPlans = [],
    extraSerial = 0,
    completionEditor = null;
  const planChoices = new Map();
  const range = timeRange("todo-plan", clearPlanChoice);
  function planKindChanged() {
    const kind = $("todo-plan-kind").value, timed = kind === "timed", none = kind === "none";
    $("todo-plan-fields").hidden = none;
    $("todo-add-date").hidden = !none;
    $("todo-plan-start-date").required = !none;
    $("todo-plan-timed-fields").hidden = $("todo-plan-offsets").hidden = !timed;
    $("todo-plan-all-day-field").hidden = $("todo-plan-expand").hidden = !timed;
    $("todo-plan-all-day").checked = !timed;
    $("todo-plan-last-date-field").hidden = !timed || $("todo-plan-expand").getAttribute("aria-expanded") !== "true";
    $("todo-plan-last-date").required = !$("todo-plan-last-date-field").hidden;
    $("todo-plan-start-clock").required = $("todo-plan-end-clock").required = timed;
    $("remove-first-todo-plan").textContent = timed ? "移除此时段" : "移除日期";
    onPlanChange();
    for (const extra of extraPlans)
      for (const input of [extra.start.input, extra.end.input]) input.required = !none;
  }
  function setKind(value, focus) {
    $("todo-plan-kind").value = value;
    planKindChanged();
    if (focus) $(focus).focus();
    io.drafts.autoSave("todo");
  }

  // Each endpoint owns its original instant and its own explicit DST choice.
  // A metadata-only edit must not round the stored instant to the input's seconds.
  function endpointEditor(input, select, getZone, label, at = null) {
    const editor = {
      input,
      select,
      original: at ? { at, local: input.value } : null,
      choice: null,
    };
    editor.clearChoice = () => {
      editor.choice = null;
      select.replaceChildren();
      select.hidden = true;
    };
    editor.setInstant = (instant) => {
      input.value = time.localInput(instant, getZone());
      editor.original = { at: instant, local: input.value };
      editor.clearChoice();
    };
    editor.resolve = async () => {
      const local = input.value,
        tz = getZone();
      if (editor.original && local === editor.original.local) return editor.original.at;
      const key = local + "|" + tz;
      if (editor.choice === key && select.value) return select.value;
      const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
      if (result.candidates.length === 1) {
        select.hidden = true;
        return result.candidates[0].instant;
      }
      if (editor.choice !== key) {
        select.replaceChildren(new Option("请选择明确偏移…", ""));
        result.candidates.forEach((c, i) =>
          select.append(new Option((i ? "较晚一次 · " : "较早一次 · ") + c.offset_time, c.instant)),
        );
        editor.choice = key;
        select.hidden = false;
      }
      throw new Error(label + "存在夏令时歧义，请选择明确偏移，再保存。");
    };
    input.oninput = () => {
      editor.original = null;
      editor.clearChoice();
    };
    return editor;
  }
  function extraPlanLabels() {
    extraPlans.forEach((extra, index) => {
      extra.legend.textContent = "执行时段 " + (index + 2);
    });
    $("todo-plan-count").textContent =
      "共 " + (extraPlans.length + 1) + " 个执行时段，最多 32 个。";
    $("add-todo-plan").disabled =
      extraPlans.length >= 31 ||
      !io.session ||
      io.session.baseline ||
      !!io.pending ||
      io.busy ||
      io.preparing ||
      io.loading;
  }
  function addExtraPlan(plan = null, focus = true) {
    if (extraPlans.length >= 31) throw new Error("每项任务最多 32 个执行时段。");
    const id = "todo-extra-plan-" + ++extraSerial;
    const fieldset = node("fieldset", undefined, "extra-plan"),
      legend = node("legend");
    fieldset.append(legend);
    const row = node("div", undefined, "form-row"),
      extra = { fieldset, legend, zone: $("todo-plan-zone").value, savedZone: plan?.time_zone };
    for (const which of ["start", "end"]) {
      const group = node("div"),
        label = node("label", which === "start" ? "开始时间" : "结束时间");
      const input = node("input"),
        select = node("select");
      input.id = id + "-" + which;
      input.type = "datetime-local";
      input.step = "1";
      input.required = true;
      input.value = plan
        ? time.localInput(plan[which + "_at"], extra.zone)
        : ($("todo-plan-start-date").value || calendar.selected) + (which === "start" ? "T09:00:00" : "T10:00:00");
      label.htmlFor = input.id;
      select.hidden = true;
      select.setAttribute(
        "aria-label",
        "执行时段" + (which === "start" ? "开始" : "结束") + "时间歧义偏移选择",
      );
      group.append(label, input, select);
      row.append(group);
      extra[which] = endpointEditor(
        input,
        select,
        () => extra.zone,
        "执行时段" + (which === "start" ? "开始时间" : "结束时间"),
        plan?.[which + "_at"],
      );
    }
    const remove = node("button", "移除此时段");
    remove.type = "button";
    remove.dataset.write = "";
    remove.onclick = () => {
      extraPlans = extraPlans.filter((item) => item !== extra);
      fieldset.remove();
      extraPlanLabels();
      onPlanChange();
      io.drafts.autoSave("todo");
      $("add-todo-plan").focus();
    };
    fieldset.append(row, remove);
    $("todo-extra-plans").append(fieldset);
    extraPlans.push(extra);
    extraPlanLabels();
    if (focus) extra.start.input.focus();
  }
  function removeFirstPlan() {
    if (!extraPlans.length) {
      setKind("none", "todo-add-date");
      return;
    }
    const extra = extraPlans.shift();
    $("todo-plan-zone").value = extra.zone;
    $("todo-plan-kind").value = "timed";
    planOriginal = {};
    for (const which of ["start", "end"]) {
      const endpoint = extra[which],
        select = $("plan-" + which + "-choice");
      $("todo-plan-" + which).value = endpoint.input.value;
      planOriginal[which] = endpoint.original
        ? { ...endpoint.original, zone: extra.savedZone || extra.zone }
        : null;
      clearPlanChoice(which);
      if (endpoint.choice) {
        planChoices.set(which, endpoint.choice);
        select.replaceChildren(
          ...[...endpoint.select.options].map((option) => option.cloneNode(true)),
        );
        select.value = endpoint.select.value;
        select.hidden = endpoint.select.hidden;
      }
    }
    extra.fieldset.remove();
    extraPlanLabels();
    range.load();
    planKindChanged();
    $("todo-plan-start-clock").focus();
  }
  function completionChanged(defaultNow = false) {
    const completed = $("todo-completed").checked;
    $("todo-completion-fields").hidden = !completed;
    if (completed && !$("todo-completed-at").value && defaultNow)
      completionEditor.setInstant(new Date().toISOString());
    if (!completed) {
      $("todo-completed-at").value = "";
      completionEditor.original = null;
      completionEditor.clearChoice();
    }
  }
  async function completedAt() {
    if (!$("todo-completed").checked || !$("todo-completed-at").value) return null;
    return completionEditor.resolve();
  }
  function clearPlanChoice(which) {
    planChoices.delete(which);
    $("plan-" + which + "-choice").replaceChildren();
    $("plan-" + which + "-choice").hidden = true;
  }
  async function planEndpoint(which) {
    const local = $("todo-plan-" + which).value,
      tz = $("todo-plan-zone").value;
    const original = planOriginal?.[which],
      select = $("plan-" + which + "-choice");
    if (original && local === original.local) return original.at;
    const key = local + "|" + tz;
    if (planChoices.get(which) === key && select.value) return select.value;
    const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
    if (result.candidates.length === 1) {
      select.hidden = true;
      return result.candidates[0].instant;
    }
    if (planChoices.get(which) !== key) {
      select.replaceChildren(new Option("请选择明确偏移…", ""));
      result.candidates.forEach((c, i) =>
        select.append(new Option((i ? "较晚一次 · " : "较早一次 · ") + c.offset_time, c.instant)),
      );
      planChoices.set(which, key);
      select.hidden = false;
    }
    throw new Error(
      "计划" +
        (which === "start" ? "开始" : "结束") +
        "时间存在夏令时歧义，请分别明确选择偏移，再保存。",
    );
  }
  async function todoPlan() {
    if ($("todo-plan-kind").value === "none") return null;
    if ($("todo-plan-kind").value === "all_day") return { date: $("todo-plan-start-date").value };
    const start_at = await planEndpoint("start"),
      end_at = await planEndpoint("end");
    const unchanged = planOriginal?.start?.at === start_at && planOriginal?.end?.at === end_at;
    return { start_at, end_at, time_zone: unchanged ? planOriginal.start.zone : $("todo-plan-zone").value };
  }

  function initializeCompletion(todo) {
    $("todo-completed").checked = todo?.completed || false;
    $("todo-completed-zone").value = calendar.zone;
    $("todo-completed-at").value = todo?.completed_at
      ? time.localInput(todo.completed_at, calendar.zone)
      : "";
    $("todo-completed-choice").replaceChildren();
    $("todo-completed-choice").hidden = true;
    completionEditor = endpointEditor(
      $("todo-completed-at"),
      $("todo-completed-choice"),
      () => $("todo-completed-zone").value,
      "完成时间",
      todo?.completed_at,
    );
    completionChanged();
  }
  function initializePlan(todo) {
    const p = todo?.plan?.date ? null : todo?.plan;
    const day = todo?.plan?.date || calendar.selected;
    planOriginal = null;
    planChoices.clear();
    $("todo-plan-kind").value = p ? "timed" : !todo || todo.plan ? "all_day" : "none";
    $("todo-plan-zone").value = calendar.zone;
    for (const which of ["start", "end"]) {
      $("todo-plan-" + which).value = p
        ? time.localInput(p[which + "_at"], calendar.zone)
        : day + (which === "start" ? "T09:00:00" : "T09:30:00");
      clearPlanChoice(which);
    }
    range.load(undefined, undefined, p ? 0 : 30);
    if (p)
      planOriginal = Object.fromEntries(
        ["start", "end"].map((which) => [
          which,
          { local: $("todo-plan-" + which).value, zone: p.time_zone, at: p[which + "_at"] },
        ]),
      );
    extraPlans = [];
    extraSerial = 0;
    $("todo-extra-plans").replaceChildren();
    for (const plan of todo?.extra_plans || []) addExtraPlan(plan, false);
    extraPlanLabels();
  }
  const captureEndpoint = (editor) => ({
    value: editor.input.value,
    original: editor.original,
    choice: editor.choice,
    select: choiceState(editor.select),
  });
  const restoreEndpoint = (editor, value) => {
    editor.input.value = value.value;
    editor.original = value.original;
    editor.choice = value.choice;
    restoreChoice(editor.select, value.select);
  };

  function capture() {
    return {
      planOriginal,
      planDay: $("todo-plan-start-date").value,
      planLast: $("todo-plan-last-date").value,
      planChoices: [...planChoices],
      startChoice: choiceState($("plan-start-choice")),
      endChoice: choiceState($("plan-end-choice")),
      completion: captureEndpoint(completionEditor),
      extraPlans: extraPlans.map((extra) => ({
        zone: extra.zone,
        savedZone: extra.savedZone,
        start: captureEndpoint(extra.start),
        end: captureEndpoint(extra.end),
      })),
    };
  }
  function restore(form) {
    planOriginal = form.planOriginal;
    range.load(form.planDay, form.planLast);
    planChoices.clear();
    for (const [key, value] of form.planChoices) planChoices.set(key, value);
    restoreChoice($("plan-start-choice"), form.startChoice);
    restoreChoice($("plan-end-choice"), form.endChoice);
    restoreEndpoint(completionEditor, form.completion);
    extraPlans = [];
    $("todo-extra-plans").replaceChildren();
    for (const saved of form.extraPlans) {
      addExtraPlan(null, false);
      const extra = extraPlans.at(-1);
      extra.zone = saved.zone;
      extra.savedZone = saved.savedZone;
      restoreEndpoint(extra.start, saved.start);
      restoreEndpoint(extra.end, saved.end);
    }
  }
  async function extra(plan) {
    const extra_plans = [];
    if (plan)
      for (const extra of extraPlans) {
        const start_at = await extra.start.resolve(), end_at = await extra.end.resolve();
        const unchanged = start_at === extra.start.original?.at && end_at === extra.end.original?.at;
        extra_plans.push({ start_at, end_at, time_zone: unchanged && extra.savedZone ? extra.savedZone : extra.zone });
      }
    return extra_plans;
  }
  function reset() {
    planOriginal = null;
    extraPlans = [];
    completionEditor = null;
    $("todo-extra-plans").replaceChildren();
    planChoices.clear();
  }
  function mount() {
    on("todo-add-date", "click", () => setKind("all_day", "todo-plan-start-date"));
    on("todo-add-time", "click", () => setKind("timed", "todo-plan-start-clock"));
    on("todo-plan-all-day", "change", () => setKind("all_day", "todo-add-time"));
    on("add-todo-plan", "click", () => {
      addExtraPlan();
      onPlanChange();
      io.drafts.autoSave("todo");
    });
    on("remove-first-todo-plan", "click", () => {
      removeFirstPlan();
      io.drafts.autoSave("todo");
    });
    on("todo-completed", "change", () => completionChanged(true));
  }
  return {
    initializeCompletion,
    initializePlan,
    move: range.move,
    capture,
    restore,
    plan: todoPlan,
    extra,
    completedAt,
    kindChanged: planKindChanged,
    completionChanged,
    labels: extraPlanLabels,
    reset,
    mount,
  };
}
