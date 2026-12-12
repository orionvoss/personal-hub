import { $, node } from "/assets/shared/dom.js";
import { safeInteger, message, showError, on } from "./ui.js";
import { addDays } from "./dates.js";
import { ruleSummary } from "./recurrence.js";
const uid = () => crypto.randomUUID();
export function createSeries({ io, time, openForm }) {
  let seriesSelection = null,
    seriesQuery = "",
    seriesNext = "",
    seriesMore = false,
    seriesIndex = 0,
    seriesCursors = [""],
    seriesSerial = 0;
  const queryText = (value) => value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
  async function seriesPage(cursor = "") {
    if (!io.session || io.pending || io.busy || io.preparing || io.loading)
      throw new Error("请先完成或重试当前操作。");
    const own = io.session,
      ticket = ++seriesSerial;
    io.preparing = true;
    io.lock();
    $("series-error").textContent = "";
    try {
      const query = new URLSearchParams({ limit: "25", q: seriesQuery });
      if (cursor) query.set("after", cursor);
      const result = await io.api("/event-series?" + query);
      if (own !== io.session || ticket !== seriesSerial || !$("series-dialog").open) return;
      const list = $("series-list");
      list.replaceChildren();
      for (const summary of result.series) {
        safeInteger(summary.version);
        const card = node("div", undefined, "series-card"),
          button = node("button", summary.title);
        card.dataset.seriesId = summary.id;
        button.type = "button";
        button.dataset.seriesEntry = "";
        button.addEventListener("click", () => loadSeries(summary.id).catch(showError));
        card.append(
          button,
          node(
            "p",
            "系列 " +
              summary.id +
              " · " +
              ruleSummary(summary.rule) +
              " · " +
              summary.exception_count +
              " 条例外",
            "field-help",
          ),
        );
        list.append(card);
      }
      if (!result.series.length) list.append(node("p", "没有符合查找条件的活系列。", "empty"));
      seriesNext = result.next_after;
      seriesMore = result.has_more;
      $("series-page-label").textContent =
        "第 " +
        (seriesIndex + 1) +
        " 页 · " +
        result.series.length +
        " 个活系列" +
        (seriesMore ? " · 还有下一页" : " · 已到末页") +
        " · " +
        (queryText(seriesQuery) ? "查找「" + queryText(seriesQuery) + "」" : "全部活系列") +
        "；各页为读取时快照，其他终端改动后可重新查找。";
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function manageSeries() {
    if (!io.session || io.pending || io.busy || io.preparing || io.loading)
      throw new Error("请先完成或重试当前操作。");
    seriesSelection = null;
    seriesIndex = 0;
    seriesCursors = [""];
    $("series-detail").hidden = true;
    $("series-dialog").showModal();
    $("series-heading").focus();
    await seriesPage();
  }
  function managedTimeLabel(eventTime) {
    if (eventTime.type === "date") return eventTime.date + " · 关键节点";
    if (eventTime.type === "instant") {
      const local = time.parts(eventTime.at, eventTime.time_zone);
      return local.date + " " + local.time + " " + local.offset + " · " + eventTime.time_zone;
    }
    if (eventTime.type === "all_day")
      return eventTime.start_date + " 至 " + addDays(eventTime.end_date, -1) + "（全天，日期包含）";
    const a = time.parts(eventTime.start_at, eventTime.time_zone),
      b = time.parts(eventTime.end_at, eventTime.time_zone);
    return (
      a.date +
      " " +
      a.time +
      " " +
      a.offset +
      " → " +
      b.date +
      " " +
      b.time +
      " " +
      b.offset +
      " · " +
      eventTime.time_zone
    );
  }
  async function loadSeries(id) {
    if (!io.session || io.pending || io.busy || io.preparing || io.loading)
      throw new Error("请先完成或重试当前操作。");
    const own = io.session,
      ticket = ++seriesSerial;
    io.preparing = true;
    io.lock();
    $("series-error").textContent = "";
    try {
      const result = await io.api("/event-series/" + id + "/exceptions");
      if (own !== io.session || ticket !== seriesSerial || !$("series-dialog").open) return;
      safeInteger(result.series.version);
      seriesSelection = result.series;
      const data = seriesSelection.data;
      const summaryCard = [...document.querySelectorAll(".series-card")].find(
        (card) => card.dataset.seriesId === id,
      );
      if (summaryCard) {
        summaryCard.querySelector("button").textContent = data.event.title;
        summaryCard.querySelector(".field-help").textContent =
          "系列 " +
          id +
          " · " +
          ruleSummary(data.rule) +
          " · " +
          data.exceptions.length +
          " 条例外";
      }
      $("series-detail").hidden = false;
      $("series-detail-title").textContent =
        data.event.title + " · 系列 " + id + " · 版本 " + seriesSelection.version;
      $("series-rule").textContent =
        ruleSummary(data.rule) +
        " · " +
        data.exceptions.length +
        " 条例外" +
        (data.exceptions.length ? " · 整组时间与规则锁定" : " · 无例外，可编辑整组时间与规则");
      $("series-default").textContent =
        "默认安排：" +
        managedTimeLabel(data.event.time) +
        (data.event.location ? " · 地点：" + data.event.location : "") +
        (data.event.description ? " · 描述：" + data.event.description : "");
      const list = $("series-exceptions");
      list.replaceChildren();
      for (const exception of data.exceptions) {
        const position = result.positions.find((p) => p.position === exception.position);
        const card = node("div", undefined, "exception-card");
        card.append(
          node("strong", "原发生位置 " + exception.position + " · " + position.nominal_date),
        );
        card.append(
          node(
            "p",
            position.default_time
              ? "原安排：" + managedTimeLabel(position.default_time)
              : "默认规则在该位置没有实例（DST 缺口）。",
            "field-help",
          ),
        );
        card.append(
          node(
            "p",
            exception.cancelled
              ? "当前：已取消"
              : "当前：" + exception.data.title + " · " + managedTimeLabel(exception.data.time),
            "field-help",
          ),
        );
        if (!exception.cancelled) {
          if (exception.data.location)
            card.append(node("p", "地点：" + exception.data.location, "field-help"));
          if (exception.data.description)
            card.append(node("p", "描述：" + exception.data.description, "field-help"));
        }
        const button = node("button", "恢复该次原安排");
        button.type = "button";
        button.dataset.write = "";
        let armed = false;
        button.addEventListener("click", async () => {
          if (
            !io.session ||
            io.session.baseline ||
            io.pending ||
            io.busy ||
            io.preparing ||
            io.loading
          )
            return;
          if (!armed) {
            armed = true;
            button.textContent = "确认恢复位置 " + exception.position + "（撤销这条例外）";
            return;
          }
          try {
            await io.commit(
              "/event-series/" + id + "/instances/" + exception.position + "/restore",
              "POST",
              { request_id: uid(), base_version: seriesSelection.version },
              async (_result, refreshViews) => {
                const ok = await refreshViews();
                if (io.session && $("series-dialog").open) await loadSeries(id);
                return ok === false
                  ? false
                  : position.default_time
                    ? "已恢复该次原安排，稳定身份保持。"
                    : "已撤销该次例外；默认规则在该位置没有实例（DST 缺口），未制造新实例。";
              },
            );
          } catch (error) {
            showError(error);
          }
        });
        card.append(button);
        list.append(card);
      }
      if (!data.exceptions.length) list.append(node("p", "当前没有单次例外。", "empty"));
      $("series-detail-title").focus();
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  function editManagedSeries() {
    if (
      !seriesSelection ||
      !io.session ||
      io.session.baseline ||
      io.pending ||
      io.busy ||
      io.preparing ||
      io.loading
    )
      return;
    const s = seriesSelection;
    $("series-dialog").close();
    openForm({
      id: s.id,
      series_id: s.id,
      version: s.version,
      scope: "series",
      data: s.data.event,
      rule: s.data.rule,
      exceptions: s.data.exceptions,
    });
  }
  function lock() {
    const blocked = !io.session || io.loading || io.busy || io.preparing || !!io.pending;
    for (const id of [
      "manage-series",
      "find-series",
      "clear-series",
      "series-keyword",
      "reload-series",
    ])
      $(id).disabled = blocked;
    document.querySelectorAll("[data-series-entry]").forEach((n) => {
      n.disabled = blocked;
    });
    $("series-previous").disabled = blocked || seriesIndex === 0;
    $("series-next").disabled = blocked || !seriesMore;
    $("retry-series").hidden = !io.writeResultUnknown();
    $("retry-series").disabled = io.busy || !io.session;
  }
  function reset() {
    seriesSerial++;
    seriesSelection = null;
    seriesQuery = seriesNext = $("series-keyword").value = "";
    seriesCursors = [""];
    seriesIndex = 0;
    seriesMore = false;
    for (const id of ["series-detail-title", "series-rule", "series-default", "series-page-label", "series-error"])
      $(id).textContent = "";
    $("series-list").replaceChildren();
    $("series-exceptions").replaceChildren();
    $("series-detail").hidden = true;
    $("series-dialog").close();
  }
  function conflict(e) {
    if ($("series-dialog").open && ["version_conflict", "exception_not_found"].includes(e.code))
      $("series-error").textContent = message(e) + " 请点击载入最新系列与例外。";
  }
  function mount() {
    on("manage-series", "click", manageSeries);
    on("series-search", "submit", async (e) => {
      e.preventDefault();
      seriesQuery = $("series-keyword").value;
      seriesIndex = 0;
      seriesCursors = [""];
      seriesSelection = null;
      $("series-detail").hidden = true;
      await seriesPage();
    });
    on("clear-series", "click", async () => {
      $("series-keyword").value = "";
      seriesQuery = "";
      seriesIndex = 0;
      seriesCursors = [""];
      await seriesPage();
    });
    on("series-next", "click", async () => {
      if (seriesMore) {
        seriesCursors[++seriesIndex] = seriesNext;
        await seriesPage(seriesNext);
      }
    });
    on("series-previous", "click", async () => {
      if (seriesIndex > 0) await seriesPage(seriesCursors[--seriesIndex]);
    });
    on("reload-series", "click", () => seriesSelection && loadSeries(seriesSelection.id));
    on("edit-series", "click", editManagedSeries);
    on("retry-series", "click", io.sendPending);
    for (const id of ["close-series", "return-calendar"])
      on(id, "click", () => {
        seriesSerial++;
        $("series-dialog").close();
      });
    $("series-dialog").addEventListener("cancel", () => {
      seriesSerial++;
    });
  }
  return { lock, reset, conflict, mount };
}
