import { createDraftManager } from "/assets/shared/drafts.js";
import { createMaterialSession, status } from "./session.js";
import { createMaterialList } from "./list.js";
import { createMaterialEditor } from "./editor.js";
import { createMaterialConflicts } from "./conflicts.js";
import { mountDeepLink } from "/assets/shared/references.js";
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
io.lock();
