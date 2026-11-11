import { createDraftManager } from "/assets/shared/drafts.js";
import { createMaterialSession, status } from "./session.js";
import { createMaterialList } from "./list.js";
import { createMaterialEditor } from "./editor.js";
import { createMaterialConflicts } from "./conflicts.js";
import { mountDeepLink } from "/assets/shared/references.js";
const launchUrl = new URL(window.location.href);
let list,
  editor,
  conflicts,
  features = [];
const io = createMaterialSession({
  controls: () => features.forEach((f) => f.controls()),
  reset: () => features.forEach((f) => f.reset()),
  async refreshed() {
    await list.load();
  },
  confirmed: (result, item) => editor.confirmed(result, item),
  rejected: (error) => status(error.message, true),
});
editor = createMaterialEditor({ io });
list = createMaterialList({ io, edit: editor.open });
conflicts = createMaterialConflicts({ io });
features = [list, editor, conflicts];
createDraftManager({ io, area: "material", show: status });
editor.mountDrafts();
mountDeepLink(io, {
  allowed: ["entry"],
  open: (_kind, id) => list.open(id),
  show: (error) => status(error.message, true),
});
// A workspace shortcut only opens an editor after this domain is ready.
// It never creates a server object or submits an existing local draft.
const createKind = launchUrl.searchParams.get("create");
if (createKind && !launchUrl.searchParams.has("open")) {
  const valid = ["note", "file", "bookmark"].includes(createKind) &&
    launchUrl.searchParams.getAll("create").length === 1;
  launchUrl.searchParams.delete("create");
  history.replaceState(history.state, "", launchUrl.pathname + launchUrl.search + launchUrl.hash);
  let pending = true;
  const lock = io.lock;
  io.lock = (...args) => {
    const result = lock(...args);
    if (pending && io.available()) {
      pending = false;
      const own = io.session;
      queueMicrotask(() => {
        if (own !== io.session) return;
        if (valid) editor.open(createKind).catch((error) => status(error.message, true));
        else status("新建入口类型无效，请从资料页选择新建操作。", true);
      });
    }
    return result;
  };
}
io.lock();
