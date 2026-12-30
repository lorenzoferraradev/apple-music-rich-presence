import { Button, Surface } from "@heroui/react";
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
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-2 gap-3">
        <Surface className="rounded-xl border border-border px-4 py-3" variant="default">
          <div className="text-xl font-bold text-foreground tabular-nums">
            {snapshot?.cache.entry_count ?? 0}
          </div>
          <div className="text-xs text-muted">Cached tracks</div>
        </Surface>
        <Surface className="rounded-xl border border-border px-4 py-3" variant="default">
          <div className="text-xl font-bold text-foreground tabular-nums">
            {formatBytes(snapshot?.cache.file_size_bytes)}
          </div>
          <div className="text-xs text-muted">Disk footprint</div>
        </Surface>
      </div>

      <div className="flex items-center gap-2">
        <Button size="sm" variant="secondary" onPress={onOpenCacheFolder}>
          <FolderOpen className="size-3.5" />
          Open Cache Folder
        </Button>
        <Button size="sm" variant="danger-soft" onPress={onClearCache}>
          <Trash2 className="size-3.5" />
          Clear Cache
        </Button>
      </div>
    </div>
  );
}
