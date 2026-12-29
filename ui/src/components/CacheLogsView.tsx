import { Button, Card, Chip, Surface, Table } from "@heroui/react";
import { Copy, FolderOpen, Trash2 } from "lucide-react";
import { useMemo } from "react";
import type { UiSnapshot } from "../bridge";

interface CacheLogsViewProps {
  snapshot: UiSnapshot | null;
  onOpenCacheFolder: () => void;
  onClearCache: () => void;
  onCopyLogs: (text: string) => void;
}

interface LogRow {
  id: string;
  index: number;
  tag: string;
  tagColor: "default" | "accent" | "success" | "warning" | "danger";
  message: string;
}

function formatBytes(bytes: number | undefined): string {
  if (!bytes) return "0 KB";
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KB`;
}

function parseLogLine(line: string, index: number): LogRow {
  const upper = line.toUpperCase();
  let tag = "INFO";
  let tagColor: LogRow["tagColor"] = "default";

  if (upper.includes("ERROR") || upper.includes("FAIL")) {
    tag = "ERROR";
    tagColor = "danger";
  } else if (upper.includes("PAUSED") || upper.includes("CLEAR")) {
    tag = "STATE";
    tagColor = "warning";
  } else if (upper.includes("IPC") || upper.includes("DISCORD")) {
    tag = "IPC";
    tagColor = "accent";
  } else if (upper.includes("PLAYING") || upper.includes("OK")) {
    tag = "OK";
    tagColor = "success";
  }

  return {
    id: `${index}-${line.slice(0, 16)}`,
    index: index + 1,
    tag,
    tagColor,
    message: line,
  };
}

export function CacheLogsView({
  snapshot,
  onOpenCacheFolder,
  onClearCache,
  onCopyLogs,
}: CacheLogsViewProps) {
  const logs = snapshot?.logs ?? [];
  const rows = useMemo(
    () => logs.map((line, i) => parseLogLine(line, i)).reverse(),
    [logs]
  );

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="text-xl font-bold tracking-tight text-foreground">Cache &amp; Logs</h1>
        <p className="text-xs text-muted">Local iTunes metadata cache and live daemon events</p>
      </div>

      {/* Metadata Cache Card */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="pb-1">
          <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
            Metadata Cache
          </Card.Title>
        </Card.Header>
        <Card.Content className="flex flex-col gap-3">
          <div className="grid grid-cols-2 gap-3">
            <Surface className="rounded-xl border border-border px-4 py-3" variant="secondary">
              <div className="text-xl font-bold text-foreground tabular-nums">
                {snapshot?.cache.entry_count ?? 0}
              </div>
              <div className="text-xs text-muted">Cached tracks</div>
            </Surface>
            <Surface className="rounded-xl border border-border px-4 py-3" variant="secondary">
              <div className="text-xl font-bold text-foreground tabular-nums">
                {formatBytes(snapshot?.cache.file_size_bytes)}
              </div>
              <div className="text-xs text-muted">Disk footprint</div>
            </Surface>
          </div>

          <div className="rounded-lg border border-border bg-surface-secondary px-3 py-2 font-mono text-[11px] break-all text-muted select-text">
            {snapshot?.cache.path || "—"}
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
        </Card.Content>
      </Card>

      {/* Live Activity Log Table (HeroUI v3 Table) */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="flex flex-row items-center justify-between gap-2 pb-1">
          <div>
            <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
              Live Activity Log
            </Card.Title>
            <Card.Description className="text-xs text-muted">
              Latest {rows.length} daemon events (newest first)
            </Card.Description>
          </div>
          <Button
            size="sm"
            variant="secondary"
            onPress={() => onCopyLogs(logs.join("\n"))}
          >
            <Copy className="size-3.5" />
            Copy Logs
          </Button>
        </Card.Header>
        <Card.Content>
          <Table variant="secondary">
            <Table.ScrollContainer className="app-scroll max-h-[250px] overflow-y-auto rounded-lg border border-border bg-surface-secondary">
              <Table.Content aria-label="Live activity logs" className="w-full">
                <Table.Header className="sticky top-0 z-10 bg-surface-secondary">
                  <Table.Column className="w-12">#</Table.Column>
                  <Table.Column className="w-20">Type</Table.Column>
                  <Table.Column isRowHeader>Event</Table.Column>
                </Table.Header>
                <Table.Body
                  renderEmptyState={() => (
                    <div className="py-6 text-center text-xs text-muted">
                      Waiting for daemon logs...
                    </div>
                  )}
                >
                  {rows.map((row) => (
                    <Table.Row key={row.id} id={row.id}>
                      <Table.Cell className="font-mono text-[11px] text-muted tabular-nums">
                        {row.index}
                      </Table.Cell>
                      <Table.Cell>
                        <Chip color={row.tagColor} size="sm" variant="soft">
                          <Chip.Label className="text-[10px] font-bold">{row.tag}</Chip.Label>
                        </Chip>
                      </Table.Cell>
                      <Table.Cell className="font-mono text-[11px] break-words whitespace-pre-wrap text-foreground select-text">
                        {row.message}
                      </Table.Cell>
                    </Table.Row>
                  ))}
                </Table.Body>
              </Table.Content>
            </Table.ScrollContainer>
          </Table>
        </Card.Content>
      </Card>
    </div>
  );
}
