import { ReferencePicker as SharedReferencePicker } from "@/components/references/ReferencePicker";
import type { WorkspaceIO } from "@/core/types";
import type { MaterialLink } from "./types";

export function ReferencePicker({
  io,
  links,
  disabled,
  offline,
  onChange,
}: {
  io: WorkspaceIO;
  links: MaterialLink[];
  disabled: boolean;
  offline: boolean;
  onChange: (next: MaterialLink[]) => void;
}) {
  return (
    <SharedReferencePicker
      io={io}
      links={links}
      disabled={disabled}
      offline={offline}
      onChange={onChange}
      saveHint="已加入关联列表，保存资料后生效。"
    />
  );
}
