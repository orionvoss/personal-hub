import { mountDatePicker } from "/assets/shared/date-picker.js";
import { createTimeSession } from "./session.js";
import { createTimeDisplay } from "./dates.js";
import { createCalendar } from "./calendar.js";
import { createTodos } from "./todos.js";
import { createEvents } from "./events.js";
import { createSeries } from "./series.js";
import { createProjects } from "./projects.js";
import { createReminders } from "./reminders.js";
import { createTodoSeries } from "./todo-series.js";
import { showError } from "./ui.js";
import { mountDeepLink } from "/assets/shared/references.js";
import { mountTimeWorkspace } from "./workspace.js";
import { revealPanel } from "/assets/shared/shell.js";
// Composition only. Feature state stays in its owner; all writes share io.
export function startCalendarPage() {
  let calendar, todos, events, series, projects, reminders, todoSeries;
  const io = createTimeSession({
    reset: () => {
      todos.reset();
      projects.reset();
      events.reset();
      series.reset();
      calendar.reset();
      reminders.reset();
      todoSeries.reset();
    },
    lockFeatures: () => {
      calendar.lock();
      todos.lock();
      projects.lock();
      events.lock();
      series.lock();
      todoSeries.lock();
    },
    refresh: (options) => calendar.refresh(options),
    openTodo: (id) => todos.open(id),
    conflict: (error, item) => {
      todos.conflict(error, item);
      projects.conflict(error,item);
      events.conflict(error, item);
      series.conflict(error);
      todoSeries.conflict(error, item);
    },
  });
  const time = createTimeDisplay(() => calendar?.zone || "Asia/Hong_Kong");
  projects = createProjects({io,getTodos:()=>todos});
  todos = createTodos({ io, time, getCalendar: () => calendar, projects, getRepeats: () => todoSeries });
  todoSeries = createTodoSeries({ io, projects, getCalendar: () => calendar, getTodos: () => todos });
  events = createEvents({ io, time, getCalendar: () => calendar });
  reminders = createReminders({ io, time, openTodo: (id) => todos.open(id),
    openEvent: (target) => events.open(target), openOccurrence: (item) => todoSeries.openOccurrence(item), showError });
  calendar = createCalendar({
    io,
    time,
    todoFeature: todos,
    projects,
    reminders,
    todoSeries,
    openEvent: (target) => events.open(target),
  });
  series = createSeries({ io, time, openForm: (event) => events.openForm(event) });
  for (const feature of [calendar, todos, events, series, projects, reminders, todoSeries]) feature.mount();
  mountDatePicker((field) => {
    let zone = calendar.zone;
    if (field.type === "datetime-local" || (field.id === "repeat-until" && !document.getElementById("event-zone-field").hidden)) {
      const id = field.id === "repeat-until" ? "event-zone" : field.id.replace(/-(start|end|at|local)$/, "-zone");
      zone = document.getElementById(id).value.trim() || zone;
    }
    if (zone === calendar.zone && calendar.reference) return calendar.reference.today;
    try {
      return time.parts(new Date().toISOString(), zone).date;
    } catch (error) {
      if (!(error instanceof RangeError)) throw error;
      return time.parts(new Date().toISOString(), calendar.zone).date;
    }
  });
  mountTimeWorkspace(io);
  mountDeepLink(io,{allowed:["todo","project","event"],open:(kind,id)=>{
    if(io.session.state.get(kind+":"+id)?.deleted)throw new Error("这个日程对象已删除，原引用仍保留。");
    revealPanel(kind === "event" ? "calendar-panel" : kind === "project" ? "projects-panel" : "todos-panel");
    if(kind==="event")return events.open({type:"event",id});
    return(kind==="project"?projects:todos).open(id);
  },show:showError});
  calendar.render();
  io.lock();
}
