// Small DOM primitives genuinely shared by both native pages.
export const $ = (id) => document.getElementById(id);
export function node(tag, text, className) {
  const n = document.createElement(tag);
  if (text !== undefined) n.textContent = text;
  if (className) n.className = className;
  return n;
}
export function bindErrors(showError) {
  return (id, type, action) => {
    $(id).addEventListener(type, (e) => {
      try {
        Promise.resolve(action(e)).catch(showError);
      } catch (error) {
        showError(error);
      }
    });
  };
}
