import { createTimeSession } from "./session.js";
import { createTimeDisplay } from "./dates.js";
import { createCalendar } from "./calendar.js";
import { createTodos } from "./todos.js";
import { createEvents } from "./events.js";
import { createSeries } from "./series.js";
// Composition only. Feature state stays in its owner; all writes share io.
export function startCalendarPage() {
  let calendar, todos, events, series;
  const io = createTimeSession({
    reset: () => {
      todos.reset();
      events.reset();
      series.reset();
      calendar.reset();
    },
    lockFeatures: () => {
      calendar.lock();
      todos.lock();
      events.lock();
      series.lock();
    },
    refresh: () => calendar.refresh(),
    conflict: (error, item) => {
      todos.conflict(error, item);
      events.conflict(error, item);
      series.conflict(error);
    },
  });
  const time = createTimeDisplay(() => calendar?.zone || "Asia/Hong_Kong");
  todos = createTodos({ io, time, getCalendar: () => calendar });
  events = createEvents({ io, time, getCalendar: () => calendar });
  calendar = createCalendar({
    io,
    time,
    todoFeature: todos,
    openEvent: (target) => events.open(target),
  });
  series = createSeries({ io, time, openForm: (event) => events.openForm(event) });
  for (const feature of [calendar, todos, events, series]) feature.mount();
  calendar.render();
  io.lock();
}
