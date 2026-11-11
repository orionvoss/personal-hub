import { $, node } from "/assets/shared/dom.js";
import { ApiFailure, showError, on } from "../ui.js";
import { choiceState, restoreChoice } from "../drafts.js";

// First/additional execution windows and completion time retain independent DST choices.
export function createTodoSchedule({ io, time, calendar }) {
  let planOriginal = null,
    planInputZone = null;
  let extraPlans = [],
    extraSerial = 0,
    completionEditor = null,
    completionInputZone = null;
  const planChoices = new Map();
  function planKindChanged() {
    const timed = $("todo-plan-kind").value === "timed";
    $("todo-plan-fields").hidden = !timed;
    $("todo-extra-plan-fields").hidden = !timed;
    for (const id of ["todo-plan-start", "todo-plan-end", "todo-plan-zone"]) $(id).required = timed;
    for (const extra of extraPlans)
      for (const input of [extra.zone, extra.start.input, extra.end.input]) input.required = timed;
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
    editor.changeZone = () => {
      if (editor.original && input.value === editor.original.local)
        editor.setInstant(editor.original.at);
      else editor.clearChoice();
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
  function validZone(tz) {
    try {
      new Intl.DateTimeFormat("en", { timeZone: tz }).format();
    } catch (_) {
      throw new ApiFailure("unknown_time_zone");
    }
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
    const zoneLabel = node("label", "输入与编辑时区（IANA）"),
      zone = node("input");
    zone.id = id + "-zone";
    zoneLabel.htmlFor = zone.id;
    zone.setAttribute("list", "zones");
    zone.spellcheck = false;
    zone.required = true;
    zone.value = plan?.time_zone || calendar.zone;
    fieldset.append(zoneLabel, zone);
    const row = node("div", undefined, "form-row"),
      extra = { fieldset, legend, zone, inputZone: zone.value };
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
        ? time.localInput(plan[which + "_at"], zone.value)
        : calendar.selected + (which === "start" ? "T09:00:00" : "T10:00:00");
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
        () => zone.value,
        "执行时段" + (which === "start" ? "开始时间" : "结束时间"),
        plan?.[which + "_at"],
      );
    }
    extra.changeZone = () => {
      if (zone.value === extra.inputZone) return;
      validZone(zone.value);
      extra.start.changeZone();
      extra.end.changeZone();
      extra.inputZone = zone.value;
    };
    zone.onchange = () => {
      try {
        extra.changeZone();
      } catch (error) {
        showError(error);
      }
    };
    const remove = node("button", "移除此时段");
    remove.type = "button";
    remove.dataset.write = "";
    remove.onclick = () => {
      extraPlans = extraPlans.filter((item) => item !== extra);
      fieldset.remove();
      extraPlanLabels();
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
      $("todo-plan-kind").value = "none";
      planKindChanged();
      return;
    }
    const extra = extraPlans.shift();
    $("todo-plan-zone").value = extra.zone.value;
    planInputZone = extra.inputZone;
    planOriginal = {};
    for (const which of ["start", "end"]) {
      const endpoint = extra[which],
        select = $("plan-" + which + "-choice");
      $("todo-plan-" + which).value = endpoint.input.value;
      planOriginal[which] = endpoint.original
        ? { ...endpoint.original, zone: extra.zone.value }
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
    $("todo-plan-start").focus();
  }
  function completionChanged(defaultNow = false) {
    const completed = $("todo-completed").checked;
    $("todo-completion-fields").hidden = !completed;
    $("todo-completed-zone").required = completed;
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
    completionZoneChanged();
    return completionEditor.resolve();
  }
  function completionZoneChanged() {
    const tz = $("todo-completed-zone").value;
    if (tz === completionInputZone) return;
    validZone(tz);
    completionEditor.changeZone();
    completionInputZone = tz;
  }
  function clearPlanChoice(which) {
    planChoices.delete(which);
    $("plan-" + which + "-choice").replaceChildren();
    $("plan-" + which + "-choice").hidden = true;
  }
  function planZoneChanged() {
    const tz = $("todo-plan-zone").value;
    if (tz === planInputZone) return;
    try {
      new Intl.DateTimeFormat("en", { timeZone: tz }).format();
    } catch (_) {
      throw new ApiFailure("unknown_time_zone");
    }
    for (const which of ["start", "end"]) {
      const original = planOriginal?.[which];
      // Editing metadata preserves determined, untouched endpoints, including nanos.
      if (original && $("todo-plan-" + which).value === original.local) {
        $("todo-plan-" + which).value = time.localInput(original.at, tz);
        original.local = $("todo-plan-" + which).value;
        original.zone = tz;
      }
      clearPlanChoice(which);
    }
    planInputZone = tz;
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
    planZoneChanged();
    const start_at = await planEndpoint("start"),
      end_at = await planEndpoint("end");
    return { start_at, end_at, time_zone: $("todo-plan-zone").value };
  }

  function initializeCompletion(todo) {
    $("todo-completed").checked = todo?.completed || false;
    $("todo-completed-zone").value = calendar.zone;
    completionInputZone = calendar.zone;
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
    const p = todo?.plan;
    planOriginal = null;
    planChoices.clear();
    $("todo-plan-kind").value = p ? "timed" : "none";
    $("todo-plan-zone").value = p?.time_zone || calendar.zone;
    planInputZone = $("todo-plan-zone").value;
    for (const which of ["start", "end"]) {
      $("todo-plan-" + which).value = p
        ? time.localInput(p[which + "_at"], p.time_zone)
        : calendar.selected + (which === "start" ? "T09:00:00" : "T10:00:00");
      clearPlanChoice(which);
    }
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
      planInputZone,
      planChoices: [...planChoices],
      startChoice: choiceState($("plan-start-choice")),
      endChoice: choiceState($("plan-end-choice")),
      completion: captureEndpoint(completionEditor),
      completionInputZone,
      extraPlans: extraPlans.map((extra) => ({
        zone: extra.zone.value,
        inputZone: extra.inputZone,
        start: captureEndpoint(extra.start),
        end: captureEndpoint(extra.end),
      })),
    };
  }
  function restore(form) {
    planOriginal = form.planOriginal;
    planInputZone = form.planInputZone;
    planChoices.clear();
    for (const [key, value] of form.planChoices) planChoices.set(key, value);
    restoreChoice($("plan-start-choice"), form.startChoice);
    restoreChoice($("plan-end-choice"), form.endChoice);
    restoreEndpoint(completionEditor, form.completion);
    completionInputZone = form.completionInputZone;
    extraPlans = [];
    $("todo-extra-plans").replaceChildren();
    for (const saved of form.extraPlans) {
      addExtraPlan(null, false);
      const extra = extraPlans.at(-1);
      extra.zone.value = saved.zone;
      extra.inputZone = saved.inputZone;
      restoreEndpoint(extra.start, saved.start);
      restoreEndpoint(extra.end, saved.end);
    }
  }
  async function extra(plan) {
    const extra_plans = [];
    if (plan)
      for (const extra of extraPlans) {
        extra.changeZone();
        extra_plans.push({
          start_at: await extra.start.resolve(),
          end_at: await extra.end.resolve(),
          time_zone: extra.zone.value,
        });
      }
    return extra_plans;
  }
  function reset() {
    planOriginal = null;
    planInputZone = null;
    extraPlans = [];
    completionEditor = null;
    completionInputZone = null;
    $("todo-extra-plans").replaceChildren();
    planChoices.clear();
  }
  function mount() {
    on("todo-plan-kind", "change", planKindChanged);
    on("add-todo-plan", "click", () => {
      addExtraPlan();
      io.drafts.autoSave("todo");
    });
    on("remove-first-todo-plan", "click", () => {
      removeFirstPlan();
      io.drafts.autoSave("todo");
    });
    on("todo-completed", "change", () => completionChanged(true));
    on("todo-completed-zone", "change", completionZoneChanged);
    on("todo-plan-zone", "change", planZoneChanged);
    for (const which of ["start", "end"])
      on("todo-plan-" + which, "input", () => {
        if (planOriginal) planOriginal[which] = null;
        clearPlanChoice(which);
      });
  }
  return {
    initializeCompletion,
    initializePlan,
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
