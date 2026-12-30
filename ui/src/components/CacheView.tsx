import { Button } from "@heroui/react";
import { FolderOpen, Trash2 } from "lucide-react";
import type { UiSnapshot } from "../bridge";

interface CacheViewProps {
  snapshot: UiSnapshot | null;
  onOpenCacheFolder: () => void;
  onClearCache: () => void;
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
}: CacheViewProps) {
  return (
    <div className="flex h-full flex-col">
      <div className="flex flex-1 flex-col items-center justify-evenly text-center">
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

      <div className="mx-auto flex w-fit max-w-full flex-col gap-3">
        <div className="flex w-full items-center justify-between gap-4">
          <Button size="sm" variant="secondary" onPress={onOpenCacheFolder}>
            <FolderOpen className="size-3.5" />
            Open Cache Folder
          </Button>
          <Button size="sm" variant="danger-soft" onPress={onClearCache}>
            <Trash2 className="size-3.5" />
            Clear Cache
          </Button>
        </div>

        <p className="text-center text-xs text-muted">
          App logs are saved in the <span className="font-mono">logs</span> subfolder inside the
          cache folder and automatically removed after 7 days.
        </p>
      </div>
    </div>
  );
}
