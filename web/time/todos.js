// Compatibility entry: compose task editing with its calendar/list presentation.
import { createTodoEditor } from "./todos/editor.js";
import { createTodoDisplay } from "./todos/display.js";

export function createTodos({ io, time, getCalendar, projects, getRepeats }) {
  const calendar = {
    get zone() {
      return getCalendar().zone;
    },
    get selected() {
      return getCalendar().selected;
    },
  };
  const editor = createTodoEditor({ io, time, calendar, projects, getRepeats });
  const display = createTodoDisplay({
    io,
    time,
    calendar,
    projects,
    getRepeats,
    openTodo: editor.open,
  });
  return { ...editor, ...display };
}
