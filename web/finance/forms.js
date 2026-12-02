import { node } from "/assets/shared/dom.js";
import { show } from "./ui.js";
import { codes } from "./presentation.js";
function option(select, value, text) {
  const o = node("option", text);
  o.value = value;
  select.append(o);
}
function selectCodes(select, value) {
  select.replaceChildren();
  for (const code of codes) option(select, code, code);
  select.value = value || "CNY";
}
function field(parent, id, label, value = "", type = "text") {
  const l = node("label", label),
    input = node(type === "textarea" ? "textarea" : type === "select" ? "select" : "input");
  input.id = id;
  input.name = id;
  if (!["textarea", "select"].includes(type)) input.type = type;
  input.value = value;
  l.append(input);
  parent.append(l);
  return input;
}
function moneyField(parent, id, label, value = "") {
  const input = field(parent, id, label, value);
  input.inputMode = "decimal";
  input.required = true;
  return input;
}
function button(text, action) {
  const b = node("button", text);
  b.type = "button";
  b.dataset.write = "";
  b.addEventListener("click", () => Promise.resolve(action()).catch(show));
  return b;
}
export { option, selectCodes, field, moneyField, button };
