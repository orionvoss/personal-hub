import { $ } from "/assets/shared/dom.js";
import { ApiFailure, safeInteger, showError, on } from "./ui.js";
import { calendarDate, addDays } from "./dates.js";
import { canSaveInterval, ruleSummary, setIntervalOptions } from "./recurrence.js";
import { fieldValues, restoreFields, choiceState, restoreChoice, bindDraftForm } from "./drafts.js";
const uid = () => crypto.randomUUID();
const encoder = new TextEncoder();
const byteFields = [
  { name: "location", label: "地点", limit: 1024 },
  { name: "description", label: "描述", limit: 8192 },
];

export function createEvents({ io, time, getCalendar }) {
  const calendar = {
    get zone() {
      return getCalendar().zone;
    },
    get selected() {
      return getCalendar().selected;
    },
  };
  let editing = null,
    originalLocal = null,
    deleteArmed = false;
  let draftId = null, createId = null;
  const draftFields = ["event-title", "event-location", "event-description", "event-kind", "event-zone",
    "event-start-date", "event-last-date", "event-start", "event-end", "event-repeat", "repeat-interval",
    "repeat-ending", "repeat-count", "repeat-until"];
  const choices = new Map();
  function eventText(name) {
    const value = $("event-" + name).value;
    const original = editing?.data[name];
    // A textarea displays CRLF and CR as LF. Keep stored text intact when its displayed value is unchanged.
    return original?.replace(/\r\n?/g, "\n") === value ? original : value;
  }
  function updateByteFeedback() {
    let firstInvalid = null;
    for (const { name, label, limit } of byteFields) {
      const id = "event-" + name;
      const input = $(id), count = $(id + "-count");
      const bytes = encoder.encode(eventText(name)).length;
      const usage = bytes + "/" + limit;
      const overLimit = bytes > limit;
      count.textContent = usage;
      count.setAttribute("aria-label", label + " " + usage + " 字节");
      input.setAttribute("aria-invalid", String(overLimit));
      $(id + "-error").textContent = overLimit ? label + "超过字节上限" : "";
      if (overLimit && !firstInvalid) firstInvalid = input;
    }
    return firstInvalid;
  }
  function currentRule() {
    const ending = $("repeat-ending").value;
    return {
      frequency: $("event-repeat").value,
      interval: Number($("repeat-interval").value),
      weekdays:
        $("event-repeat").value === "weekly"
          ? [...document.querySelectorAll('[name="repeat-weekday"]:checked')].map((n) =>
              Number(n.value),
            )
          : [],
      ending:
        ending === "count"
          ? { type: "count", count: Number($("repeat-count").value) }
          : ending === "until"
            ? { type: "until", date: $("repeat-until").value }
            : { type: "never" },
    };
  }
  function syncIntervalOptions(value) {
    const frequency = $("event-repeat").value;
    setIntervalOptions($("repeat-interval"), frequency === "none" ? "daily" : frequency,
      editing?.rule?.interval, value);
  }
  function recurrenceChanged() {
    const repeat = $("event-repeat").value !== "none",
      once = editing?.series_id && editing.scope !== "series";
    $("repeat-configuration").hidden = !repeat || once;
    $("repeat-weekdays").hidden = $("event-repeat").value !== "weekly";
    $("repeat-count-field").hidden = $("repeat-ending").value !== "count";
    $("repeat-until-field").hidden = $("repeat-ending").value !== "until";
    $("repeat-policy").hidden = !repeat;
    if (!editing)
      $("event-version").textContent = repeat
        ? "创建重复系列 · 允许与其他事件重叠"
        : "创建单次事件 · 允许与其他事件重叠";
    $("repeat-summary").textContent = repeat
      ? ruleSummary(once ? editing.rule : currentRule())
      : "单次事件";
    for (const id of ["repeat-interval", "repeat-count", "repeat-until"]) {
      $(id).required =
        repeat &&
        !once &&
        (id === "repeat-interval" ||
          (id === "repeat-count" && $("repeat-ending").value === "count") ||
          (id === "repeat-until" && $("repeat-ending").value === "until"));
    }
  }
  async function changeScope() {
    if (!editing?.series_id || io.pending || io.preparing || io.busy || !$("event-dialog").open)
      return;
    const original = editing,
      own = io.session,
      ticket = ++io.editSerial,
      priorLabel = $("event-version").textContent;
    io.preparing = true;
    io.lock();
    $("event-version").textContent = "正在载入所选操作范围…";
    try {
      if ($("edit-scope").value === "series") {
        const result = await io.api("/event-series/" + original.series_id);
        if (own !== io.session || ticket !== io.editSerial || !$("event-dialog").open) return;
        safeInteger(result.series.version);
        openForm({
          ...original,
          version: result.series.version,
          data: result.series.data.event,
          rule: result.series.data.rule,
          exceptions: result.series.data.exceptions,
          scope: "series",
        });
      } else await openEvent(original);
    } catch (error) {
      if (io.session === own && $("event-dialog").open) {
        $("edit-scope").value = original.scope || "instance";
        $("event-version").textContent = priorLabel;
      }
      throw error;
    } finally {
      if (io.session === own) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  function writePath(event) {
    if (!event?.series_id) return event ? "/events/" + event.id : "/events";
    return (
      "/event-series/" +
      event.series_id +
      (event.scope === "series" ? "" : "/instances/" + event.position)
    );
  }
  function kindChanged() {
    const kind = $("event-kind").value;
    const milestone = kind === "milestone";
    const clock = kind === "timed" || (milestone && $("milestone-clock").checked);
    $("event-title").placeholder = milestone ? "例如：报名截止" : "例如：项目讨论会";
    $("milestone-clock-field").hidden = !milestone;
    $("timed-fields").hidden = !clock;
    $("event-zone-field").hidden = !clock;
    $("all-day-fields").hidden = clock;
    $("event-end-field").hidden = kind !== "timed";
    $("event-last-date-field").hidden = kind !== "all_day";
    $("event-start-label").textContent = milestone ? "发生时间" : "开始时间";
    $("event-date-label").textContent = milestone ? "日期" : "开始日期（包含）";
    $("event-start").required = $("event-zone").required = clock;
    $("event-end").required = kind === "timed";
    $("event-start-date").required = !clock;
    $("event-last-date").required = kind === "all_day";
  }
  function legacyKind(enabled) {
    const select = $("event-kind");
    const option = select.querySelector('option[value="all_day"]');
    if (enabled && !option) select.add(new Option("原有全天安排", "all_day"));
    if (!enabled) option?.remove();
  }
  function openForm(event = null) {
    io.drafts.autoSave("event");
    io.editSerial++;
    editing = event;
    createId = "event-" + uid();
    draftId = "event:" + uid();
    deleteArmed = false;
    choices.clear();
    originalLocal = null;
    $("event-form").reset();
    $("form-error").textContent = "";
    $("reload-event").hidden = true;
    $("start-choice").hidden = true;
    $("end-choice").hidden = true;
    $("scope-field").hidden = !event?.series_id || event.position === undefined;
    $("edit-scope").value = event?.scope || "instance";
    $("event-repeat").value = event?.rule?.frequency || "none";
    $("event-repeat").options[0].disabled = !!event?.series_id;
    syncIntervalOptions(event?.rule?.interval || 1);
    $("repeat-ending").value = event?.rule?.ending.type || "never";
    $("repeat-count").value = event?.rule?.ending.count || 10;
    $("repeat-until").value = event?.rule?.ending.date || calendar.selected;
    document.querySelectorAll('[name="repeat-weekday"]').forEach((n) => {
      n.checked = event?.rule?.weekdays.includes(Number(n.value)) || false;
    });
    if (!event) {
      const weekday = ((calendarDate(calendar.selected).getUTCDay() + 6) % 7) + 1;
      document.querySelector('[name="repeat-weekday"][value="' + weekday + '"]').checked = true;
    }
    $("schedule-lock").hidden = !(event?.scope === "series" && event.exceptions?.length > 0);
    $("event-dialog-title").textContent = event?.series_id
      ? event.scope === "series"
        ? "编辑整个系列"
        : "仅编辑这一次"
      : event
        ? "事件详情与编辑"
        : "新建事件";
    $("event-version").textContent = event
      ? "服务器版本 " + event.version + " · 修改日期和时间即可移动日程"
      : "创建单次事件 · 允许与其他事件重叠";
    $("delete-event").hidden = !event;
    $("delete-event").textContent = event?.series_id
      ? event.scope === "series"
        ? "删除整个系列"
        : "取消这一次"
      : "删除事件";
    $("save-event").textContent = event?.series_id
      ? event.scope === "series"
        ? "保存整个系列"
        : "保存这一次"
      : "保存事件";
    if (event?.series_id)
      $("event-version").textContent =
        "系列 " +
        event.series_id +
        " · 版本 " +
        event.version +
        " · " +
        (event.scope === "series"
          ? "影响所有默认实例，保留单次例外"
          : "原发生位置 " +
            event.position +
            "（" +
            event.nominal_date +
            "） · 只影响这一次，改期仍保留原身份");
    $("event-title").value = event?.data.title || "";
    $("event-location").value = event?.data.location || "";
    $("event-description").value = event?.data.description || "";
    updateByteFeedback();
    const t = event?.data.time;
    legacyKind(t?.type === "all_day");
    const milestone = t?.type === "instant" || t?.type === "date";
    $("event-kind").value = milestone ? "milestone" : t?.type || "timed";
    $("milestone-clock").checked = t?.type === "instant";
    $("event-zone").value = t?.time_zone || calendar.zone;
    const day = t?.date || t?.start_date || calendar.selected;
    $("event-start-date").value = day;
    $("event-last-date").value =
      t?.type === "all_day" ? addDays(t.end_date, -1) : calendar.selected;
    $("event-start").value =
      t?.time_zone
        ? time.localInput(t.start_at ?? t.at, t.time_zone)
        : day + "T09:00:00";
    $("event-end").value =
      t?.type === "timed"
        ? time.localInput(t.end_at, t.time_zone)
        : day + "T10:00:00";
    if (t?.time_zone)
      originalLocal = {
        start: $("event-start").value,
        end: t.type === "timed" ? $("event-end").value : null,
        zone: t.time_zone,
        time: t,
      };
    kindChanged();
    recurrenceChanged();
    io.lock();
    if (!$("event-dialog").open) $("event-dialog").showModal();
    $("event-title").focus();
    io.drafts.begin("event");
  }
  async function openEvent(target) {
    if (io.pending) throw new Error("请先重试上次保存，再打开其他事件。");
    const own = io.session,
      ticket = ++io.editSerial;
    const path = target?.series_id
      ? "/event-series/" + target.series_id + "/instances/" + target.position
      : "/events/" + (typeof target === "string" ? target : target.id);
    const result = await io.api(path),
      event = result.instance || result.event;
    if (own !== io.session || ticket !== io.editSerial) return;
    safeInteger(event.version);
    openForm(event);
  }
  function originalInstant(which) {
    const t = originalLocal.time;
    return which === "start" ? t.start_at ?? t.at : t.end_at;
  }
  function eventZoneChanged() {
    const tz = $("event-zone").value;
    try {
      new Intl.DateTimeFormat("en", { timeZone: tz }).format();
    } catch (_) {
      throw new ApiFailure("unknown_time_zone");
    }
    if (!originalLocal || originalLocal.zone === tz) return;
    for (const which of ["start", "end"]) {
      if (originalLocal[which] !== null && $("event-" + which).value === originalLocal[which]) {
        $("event-" + which).value = time.localInput(originalInstant(which), tz);
        originalLocal[which] = $("event-" + which).value;
      }
      choices.delete(which);
      $(which + "-choice").hidden = true;
      $(which + "-choice").replaceChildren();
    }
    originalLocal.zone = tz;
  }
  async function resolveField(which) {
    const local = $("event-" + which).value,
      tz = $("event-zone").value;
    if (originalLocal && local === originalLocal[which] && tz === originalLocal.zone)
      return originalInstant(which);
    const key = local + "|" + tz,
      select = $(which + "-choice");
    if (choices.get(which)?.key === key && select.value) return select.value;
    const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
    if (result.candidates.length === 1) {
      select.hidden = true;
      return result.candidates[0].instant;
    }
    if (choices.get(which)?.key !== key) {
      select.replaceChildren(new Option("请选择明确偏移…", ""));
      result.candidates.forEach((c, i) =>
        select.append(
          new Option((i === 0 ? "较早一次 · " : "较晚一次 · ") + c.offset_time, c.instant),
        ),
      );
      choices.set(which, { key });
      select.hidden = false;
    }
    throw new Error(
      (which === "start" ? "开始" : "结束") +
        "时间存在夏令时歧义，请在对应选择框中选择偏移，再保存。",
    );
  }
  async function saveEvent(e) {
    e.preventDefault();
    if (io.pending || io.busy || io.preparing || !io.session || io.session.baseline) return;
    if (await io.saveOfflineDraft("event", () => $("event-dialog").close())) return;
    const repeated = $("event-repeat").value !== "none";
    const writesRule = editing ? editing.scope === "series" : repeated;
    const interval = $("repeat-interval");
    if (writesRule && !canSaveInterval(interval.value, editing?.rule?.interval)) {
      interval.focus();
      throw new ApiFailure("invalid_recurrence_interval");
    }
    const invalidText = updateByteFeedback();
    if (invalidText) {
      invalidText.focus();
      return;
    }
    const own = io.session,
      ticket = io.editSerial;
    io.preparing = true;
    io.lock();
    $("form-error").textContent = "";
    try {
      let time;
      const kind = $("event-kind").value;
      if (kind === "milestone") {
        if ($("milestone-clock").checked) {
          eventZoneChanged();
          time = { type: "instant", at: await resolveField("start"), time_zone: $("event-zone").value };
        } else {
          time = { type: "date", date: $("event-start-date").value };
        }
      } else if (kind === "all_day") {
        const start = $("event-start-date").value,
          last = $("event-last-date").value;
        if (!start || !last || last < start) throw new ApiFailure("invalid_event_interval");
        time = { type: "all_day", start_date: start, end_date: addDays(last, 1) };
      } else {
        eventZoneChanged();
        const start_at = await resolveField("start"),
          end_at = await resolveField("end");
        time = { type: "timed", start_at, end_at, time_zone: $("event-zone").value };
      }
      const data = {
        title: $("event-title").value,
        description: eventText("description") || null,
        location: eventText("location") || null,
        time,
      };
      const body = { request_id: uid(), base_version: editing?.version || 0, data };
      let path = writePath(editing),
        method = editing ? "PUT" : "POST";
      if (!editing) {
        body.id = createId;
        if (repeated) path = "/event-series";
      }
      if (writesRule) body.rule = currentRule();
      if (io.session !== own || ticket !== io.editSerial || !$("event-dialog").open)
        throw new ApiFailure("cancelled");
      const draft = await io.drafts.saveCurrent("event", { announce: false });
      if (io.session !== own || ticket !== io.editSerial || !$("event-dialog").open)
        throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(path, method, body, async (_result, refreshViews) => {
        $("event-dialog").close();
        return refreshViews();
      }, { draftId: draft.id, draftRevision: draft.revision });
    } catch (error) {
      showError(error);
    } finally {
      if (own === io.session) { io.preparing = false; io.lock(); }
    }
  }
  function lock() {
    $("save-event").textContent = io.session?.offline ? "保存离线草稿"
      : editing?.series_id ? editing.scope === "series" ? "保存整个系列" : "保存这一次" : "保存事件";
    $("event-form")
      .querySelectorAll("input,select,textarea")
      .forEach((n) => {
        n.disabled = !!io.pending || io.busy || io.preparing;
      });
    const scheduleLocked = editing?.scope === "series" && editing.exceptions?.length > 0;
    for (const id of [
      "event-kind",
      "milestone-clock",
      "event-zone",
      "event-start",
      "event-end",
      "event-start-date",
      "event-last-date",
      "repeat-interval",
      "repeat-ending",
      "repeat-count",
      "repeat-until",
    ])
      $(id).disabled = !!io.pending || io.busy || io.preparing || scheduleLocked;
    document.querySelectorAll('[name="repeat-weekday"]').forEach((n) => {
      n.disabled = !!io.pending || io.busy || io.preparing || scheduleLocked;
    });
    $("event-repeat").disabled =
      !!io.pending ||
      io.busy ||
      io.preparing ||
      (!!editing && (editing.scope !== "series" || scheduleLocked));
    $("edit-scope").disabled = !!io.pending || io.busy || io.preparing;
    $("retry-event").hidden = !io.writeResultUnknown();
    $("retry-event").disabled = io.busy || !io.session;
  }
  function reset() {
    editing = null;
    originalLocal = null;
    choices.clear();
    $("event-dialog").close();
    $("event-form").reset();
  }
  function conflict(e, item) {
    if (
      e.code === "version_conflict" &&
      editing &&
      (item.path.startsWith("/events/") || item.path.startsWith("/event-series/"))
    )
      $("reload-event").hidden = false;
  }
  function mount() {
    io.drafts.register("event", {
      label: (record) => "事件 · " + (record.form.values["event-title"] || "未命名"),
      capture: () => !$("event-dialog").open ? null : ({ id: draftId,
        entityId: editing?.series_id || editing?.id || createId, createId, snapshot: editing,
        form: { values: fieldValues(draftFields), milestoneClock: $("milestone-clock").checked, originalLocal, choices: [...choices],
          startChoice: choiceState($("start-choice")), endChoice: choiceState($("end-choice")),
          weekdays: [...document.querySelectorAll('[name="repeat-weekday"]:checked')].map((input) => input.value) } }),
      restore: (record) => {
        openForm(record.snapshot); draftId = record.id; createId = record.createId;
        if (record.form.values["event-kind"] === "all_day") legacyKind(true);
        restoreFields(draftFields, record.form.values);
        $("milestone-clock").checked = !!record.form.milestoneClock;
        syncIntervalOptions();
        originalLocal = record.form.originalLocal;
        updateByteFeedback();
        choices.clear(); for (const [key, value] of record.form.choices) choices.set(key, value);
        restoreChoice($("start-choice"), record.form.startChoice); restoreChoice($("end-choice"), record.form.endChoice);
        document.querySelectorAll('[name="repeat-weekday"]').forEach((input) => { input.checked = record.form.weekdays.includes(input.value); });
        kindChanged(); recurrenceChanged(); io.lock();
      },
    });
    bindDraftForm(io, "event-form", "event");
    for (const { name } of byteFields) on("event-" + name, "input", updateByteFeedback);
    on("retry-event", "click", io.sendPending);
    on("new-event", "click", () => openForm());
    function changeTimeFields() {
      const wasTimed = !$("timed-fields").hidden;
      kindChanged();
      const start = $("event-start"), date = $("event-start-date");
      const isTimed = !$("timed-fields").hidden;
      if (isTimed && !wasTimed && date.value)
        start.value = date.value + "T" + (start.value.split("T")[1] || "09:00");
      if (!isTimed && wasTimed && start.value) date.value = start.value.split("T")[0];
    }
    on("event-kind", "change", changeTimeFields);
    on("milestone-clock", "change", changeTimeFields);
    on("event-zone", "change", eventZoneChanged);
    for (const which of ["start", "end"])
      on("event-" + which, "input", () => {
        if (originalLocal) originalLocal[which] = null;
        choices.delete(which);
        $(which + "-choice").hidden = true;
        $(which + "-choice").replaceChildren();
      });
    on("event-form", "submit", saveEvent);
    for (const id of ["close-dialog", "cancel-event"])
      on(id, "click", () => {
        io.drafts.autoSave("event");
        io.editSerial++;
        $("event-dialog").close();
      });
    on("reload-event", "click", () =>
      editing?.scope === "series" ? changeScope() : openEvent(editing),
    );
    on("edit-scope", "change", changeScope);
    for (const id of ["event-repeat", "repeat-interval"])
      on(id, "change", () => { syncIntervalOptions(); recurrenceChanged(); });
    for (const id of ["repeat-ending", "repeat-count", "repeat-until"])
      on(id, "change", recurrenceChanged);
    document
      .querySelectorAll('[name="repeat-weekday"]')
      .forEach((n) => n.addEventListener("change", recurrenceChanged));
    on("delete-event", "click", async () => {
      if (!editing) return;
      if (!deleteArmed) {
        deleteArmed = true;
        $("delete-event").textContent = editing.series_id
          ? editing.scope === "series"
            ? "确认删除全部（包括单次例外）"
            : "确认只取消这一次"
          : "确认永久删除";
        return;
      }
      await io.commit(
        writePath(editing),
        "DELETE",
        { request_id: uid(), base_version: editing.version },
        async (_result, refreshViews) => {
          $("event-dialog").close();
          return refreshViews();
        },
      );
    });

    $("event-dialog").addEventListener("cancel", () => {
      io.drafts.autoSave("event");
      io.editSerial++;
    });
  }
  return { open: openEvent, openForm, lock, reset, conflict, mount };
}
