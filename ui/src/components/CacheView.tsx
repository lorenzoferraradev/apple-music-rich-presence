import { Button, Separator } from "@heroui/react";
import { FolderOpen, Trash2 } from "lucide-react";
import type { UiSnapshot } from "../bridge";

interface CacheViewProps {
  snapshot: UiSnapshot | null;
  onOpenCacheFolder: () => void;
  onClearCache: () => void;
  onClearLogs: () => void;
}

function formatBytes(bytes: number | undefined): string {
  if (!bytes) return "0 KB";
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KB`;
}

export function CacheView({
  snapshot,
  onOpenCacheFolder,
  onClearCache,
  onClearLogs,
}: CacheViewProps) {
  return (
    <div className="flex h-full flex-col">
      <div className="grid flex-1 grid-cols-[1fr_auto_1fr] items-stretch">
        <div className="flex flex-col items-center justify-evenly text-center">
          <div className="flex flex-col items-center gap-1">
            <div className="text-5xl leading-none font-bold tracking-tight text-foreground tabular-nums">
              {snapshot?.cache.entry_count ?? 0}
            </div>
            <div className="text-base font-medium text-muted">Cached tracks</div>
          </div>
          <div className="flex flex-col items-center gap-1">
            <div className="text-5xl leading-none font-bold tracking-tight text-foreground tabular-nums">
              {formatBytes(snapshot?.cache.file_size_bytes)}
            </div>
            <div className="text-base font-medium text-muted">Disk footprint</div>
          </div>
        </div>

        <Separator className="mb-[16px]" orientation="vertical" />

        <div className="flex flex-col items-center justify-center gap-1 text-center">
          <div className="text-5xl leading-none font-bold tracking-tight text-foreground tabular-nums">
            {formatBytes(snapshot?.log_size_bytes)}
          </div>
          <div className="text-base font-medium text-muted">Log footprint</div>
        </div>
      </div>

      <div className="flex w-full flex-col gap-[12px]">
        <div className="flex w-full items-center justify-between px-[16px]">
          <Button size="sm" variant="secondary" onPress={onOpenCacheFolder}>
            <FolderOpen className="size-3.5" />
            Open Cache Folder
          </Button>
          <div className="flex items-center gap-[8px]">
            <Button size="sm" variant="danger-soft" onPress={onClearCache}>
              <Trash2 className="size-3.5" />
              Clear Cache
            </Button>
            <Button size="sm" variant="danger-soft" onPress={onClearLogs}>
              <Trash2 className="size-3.5" />
              Clear Logs
            </Button>
          </div>
        </div>

        <p className="w-full text-justify text-xs text-muted [text-align-last:justify]">
          App logs are saved in the <span className="font-mono">logs</span> subfolder inside the
          cache folder and automatically removed after 7 days.
        </p>
      </div>
    </div>
  );
}
