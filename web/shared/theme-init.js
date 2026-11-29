(() => {
  try {
    const p = localStorage.getItem("personal-hub-theme");
    const dark = p ? p === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
    document.documentElement.classList.toggle("dark", dark);
    document.documentElement.classList.toggle("light", !dark);
  } catch (_) {}
})();
