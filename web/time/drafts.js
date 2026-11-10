// Domain editors explicitly enumerate their fields. Store form inputs separately
// from the authoritative snapshot, including unparseable intermediate input.
import { $ } from "/assets/shared/dom.js";

export function fieldValues(ids) {
  return Object.fromEntries(ids.map((id) => [id, $(id).value]));
}
export function restoreFields(ids, values) {
  for (const id of ids) {
    const value = values[id];
    const input = $(id);
    if (input.tagName === "SELECT" && value && ![...input.options].some((option) => option.value === value))
      input.append(new Option(value, value));
    input.value = value;
  }
}
export function choiceState(select) {
  return { value: select.value, hidden: select.hidden,
    options: [...select.options].map((option) => [option.text, option.value]) };
}
export function restoreChoice(select, state) {
  select.replaceChildren(...state.options.map(([label, value]) => new Option(label, value)));
  select.value = state.value; select.hidden = state.hidden;
}
export function checkedLinks(container) {
  return [...$(container).querySelectorAll("input:checked")].map((input) => input.value);
}
export function restoreLinks(container, values) {
  const element = $(container);
  for (const id of values) {
    if ([...element.querySelectorAll("input")].some((input) => input.value === id)) continue;
    const label = document.createElement("label"), input = document.createElement("input");
    input.type = "checkbox"; input.value = id; label.append(input, document.createTextNode(id)); element.append(label);
  }
  for (const input of element.querySelectorAll("input")) input.checked = values.includes(input.value);
}
export function bindDraftForm(io, formId, kind) {
  for (const event of ["input", "change"])
    $(formId).addEventListener(event, () => io.drafts.autoSave(kind));
}
