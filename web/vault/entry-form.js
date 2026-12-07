import { $ } from "/assets/shared/dom.js";
import { validatePlain } from "./crypto.js";

// Transient plaintext form helpers; no persistence or network access.
export const fields = ["title", "username", "password", "url", "note", "tags", "links"];
export const empty = () => ({
  format: 1,
  title: "",
  username: "",
  password: "",
  url: "",
  note: "",
  tags: [],
  links: [],
});
export function capture() {
  const value = Object.fromEntries(fields.map((field) => [field, $("entry-" + field).value]));
  value.tags = [
    ...new Set(
      value.tags
        .split(",")
        .map((v) => v.trim())
        .filter(Boolean),
    ),
  ];
  value.links = value.links
    .split("\n")
    .map((v) => v.trim())
    .filter(Boolean)
    .map((line) => {
      const [kind, id, ...extra] = line.split(":");
      if (extra.length) throw new Error("关联格式需为类型:ID，每行一项。");
      return { kind, id };
    });
  return validatePlain({ format: 1, ...value });
}
export function entryFeedback(text, error = false) {
  const status = $("entry-save-state");
  status.textContent = text;
  status.classList.toggle("error", error);
}

export function setPasswordVisible(visible) {
  $("entry-password").type = visible ? "text" : "password";
  $("reveal-password").textContent = visible ? "隐藏密码" : "显示密码";
}

export function fill(value) {
  for (const field of fields)
    $("entry-" + field).value =
      field === "tags"
        ? value.tags.join(", ")
        : field === "links"
          ? value.links.map((v) => v.kind + ":" + v.id).join("\n")
          : value[field];
}
