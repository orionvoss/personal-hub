import { LocateFixed } from "lucide-react";
import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Select, type SelectOption } from "@/components/ui/select";
import { formatZonePreview } from "@/core/format";
import { useHub } from "@/core/hub-context";

const COMMON_ZONES = [
  "Asia/Hong_Kong",
  "Asia/Shanghai",
  "Asia/Tokyo",
  "Europe/London",
  "America/New_York",
  "America/Los_Angeles",
  "UTC",
];

function getLocalZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
}

function getAllZones(current: string, localZone: string): string[] {
  const all = new Set<string>([current, localZone, ...COMMON_ZONES]);
  if (typeof Intl.supportedValuesOf === "function") {
    for (const zone of Intl.supportedValuesOf("timeZone")) {
      all.add(zone);
    }
  }
  return [...all];
}

export function TimeZoneDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { displayZone, updateTimeZone, session, busy } = useHub();
  const titleId = useId();
  const previewId = useId();
  const localZone = useMemo(() => getLocalZone(), []);

  const [selected, setSelected] = useState(displayZone);
  const [error, setError] = useState("");
  const [now, setNow] = useState(() => new Date());

  const options = useMemo<SelectOption[]>(() => {
    const zones = getAllZones(displayZone, localZone);
    return zones.map((zone) => ({
      value: zone,
      label: zone,
      hint:
        zone === localZone
          ? "设备本地时区"
          : zone === displayZone
            ? "当前工作台时区"
            : undefined,
    }));
  }, [displayZone, localZone]);

  const handleOpenChange = (next: boolean) => {
    if (next) {
      setSelected(displayZone);
      setError("");
      setNow(new Date());
    }
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(timer);
  }, [open]);

  const disabled = !session || session.offline || busy;
  const previewText = formatZonePreview(selected, now);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (disabled) return;
    if (selected === displayZone) {
      onOpenChange(false);
      return;
    }
    setError("");
    try {
      await updateTimeZone(selected);
      onOpenChange(false);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "更新时区失败，请重试。");
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={handleOpenChange}
      title="工作台时区"
      description="影响所有模块的时间显示和记账业务日。已保存的时间点、全天日期和流水日期保持不变。"
      titleId={titleId}
      className="w-[min(460px,calc(100vw-24px))]"
      footer={
        <>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            取消
          </Button>
          <Button
            type="submit"
            form="zone-form"
            variant="primary"
            disabled={disabled}
          >
            {busy ? "应用中…" : "应用到全部模块"}
          </Button>
        </>
      }
    >
      <form
        id="zone-form"
        onSubmit={(e) => void handleSubmit(e)}
        className="space-y-4"
      >
        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="hub-zone"
              className="text-xs font-medium text-ink-secondary"
            >
              目标 IANA 时区
            </label>
            <Button
              variant="ghost"
              size="sm"
              disabled={disabled}
              onClick={() => setSelected(localZone)}
              className="h-7 px-2 text-xs text-accent hover:text-accent-hover"
            >
              <LocateFixed />
              <span>使用设备时区</span>
            </Button>
          </div>
          <Select
            id="hub-zone"
            value={selected}
            options={options}
            disabled={disabled}
            searchable
            searchPlaceholder="搜索城市或时区（如 Shanghai、Tokyo）…"
            aria-describedby={previewId}
            onValueChange={setSelected}
          />
        </div>

        <div
          id={previewId}
          aria-live="polite"
          className="rounded-xl border border-line-subtle bg-input px-4 py-3"
        >
          <p className="text-[11px] font-medium text-ink-muted">目标时区实时预览</p>
          <p className="mt-1 text-sm font-medium text-ink tabular-nums">
            {previewText}
          </p>
        </div>

        {error ? (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        ) : null}
      </form>
    </Dialog>
  );
}
