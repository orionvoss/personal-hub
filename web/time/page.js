import { createTimeSession } from "./session.js";
import { createTimeDisplay } from "./dates.js";
import { createCalendar } from "./calendar.js";
import { createTodos } from "./todos.js";
import { createEvents } from "./events.js";
import { createSeries } from "./series.js";
import { createProjects } from "./projects.js";
// Composition only. Feature state stays in its owner; all writes share io.
export function startCalendarPage() {
  let calendar, todos, events, series, projects;
  const io = createTimeSession({
    reset: () => {
      todos.reset();
      projects.reset();
      events.reset();
      series.reset();
      calendar.reset();
    },
    lockFeatures: () => {
      calendar.lock();
      todos.lock();
      projects.lock();
      events.lock();
      series.lock();
    },
    refresh: () => calendar.refresh(),
    conflict: (error, item) => {
      todos.conflict(error, item);
      projects.conflict(error,item);
      events.conflict(error, item);
      series.conflict(error);
    },
  });
  const time = createTimeDisplay(() => calendar?.zone || "Asia/Hong_Kong");
  projects = createProjects({io,getTodos:()=>todos});
  todos = createTodos({ io, time, getCalendar: () => calendar, projects });
  events = createEvents({ io, time, getCalendar: () => calendar });
  calendar = createCalendar({
    io,
    time,
    todoFeature: todos,
    projects,
    openEvent: (target) => events.open(target),
  });
  series = createSeries({ io, time, openForm: (event) => events.openForm(event) });
  for (const feature of [calendar, todos, events, series, projects]) feature.mount();
  calendar.render();
  io.lock();
}
