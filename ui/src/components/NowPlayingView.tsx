import { Button, Card, Chip, ProgressBar, Surface } from "@heroui/react";
import { ExternalLink, Music2 } from "lucide-react";
import type { UiSnapshot } from "../bridge";

interface NowPlayingViewProps {
  snapshot: UiSnapshot | null;
  nowSecs: number;
  onOpenExternalUrl: (url: string) => void;
}

function formatMmSs(secs: number | null | undefined): string {
  if (secs === null || secs === undefined || !Number.isFinite(secs) || secs < 0) {
    return "--:--";
  }
  const whole = Math.floor(secs);
  const mins = Math.floor(whole / 60);
  const rem = whole % 60;
  return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
}

export function NowPlayingView({ snapshot, nowSecs, onOpenExternalUrl }: NowPlayingViewProps) {
  const track = snapshot?.track ?? null;
  const enabled = snapshot?.settings.enabled ?? true;
  const displayStyle = snapshot?.settings.display_style ?? "app_name";
  const showButton = snapshot?.settings.show_button ?? true;

  let duration: number | null = track?.duration_secs ?? null;
  let position: number | null = track?.position_secs ?? null;

  if (
    track?.is_playing &&
    track.started_at_unix_secs !== null &&
    track.ends_at_unix_secs !== null
  ) {
    duration = Math.max(1, track.ends_at_unix_secs - track.started_at_unix_secs);
    position = Math.min(duration, Math.max(0, nowSecs - track.started_at_unix_secs));
  }

  const progressPct =
    duration && duration > 0 && position !== null
      ? Math.min(100, Math.max(0, (position / duration) * 100))
      : 0;

  const playbackLabel = track
    ? track.is_playing
      ? "Playing"
      : snapshot?.apple_music_status || "Paused"
    : "Idle";

  const playbackColor = track
    ? track.is_playing
      ? "success"
      : "warning"
    : "default";

  const styleHeaderLabel = track
    ? displayStyle === "artist"
      ? track.artist
      : displayStyle === "track"
        ? track.title
        : "Apple Music"
    : "Apple Music";

  const discordPreviewStatus = !track
    ? "Inactive"
    : !enabled
      ? "Disabled"
      : track.is_playing
        ? snapshot?.sync_status || "Active"
        : "Cleared on Pause";

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-foreground">Now Playing</h1>
          <p className="text-xs text-muted">Live playback synced from Windows SMTC</p>
        </div>
        <Chip color={snapshot?.discord_connected ? "success" : "default"} size="sm" variant="soft">
          <Chip.Label>{snapshot?.sync_status || "Ready"}</Chip.Label>
        </Chip>
      </div>

      {/* Hero Now Playing Card */}
      <Card className="relative overflow-hidden border border-border p-0 shadow-surface">
        {track?.artwork_url ? (
          <div
            className="pointer-events-none absolute -inset-6 bg-cover bg-center opacity-40 blur-2xl saturate-125 transition-all duration-500"
            style={{ backgroundImage: `url("${track.artwork_url}")` }}
          />
        ) : null}
        <div className="hero-backdrop-overlay pointer-events-none absolute inset-0" />

        <Card.Content className="relative z-10 flex flex-row items-center gap-5 p-5">
          <div className="flex size-36 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-border bg-surface-secondary shadow-md">
            {track?.artwork_url ? (
              <img
                alt="Album artwork"
                className="size-full object-cover"
                src={track.artwork_url}
              />
            ) : (
              <Music2 className="size-12 text-muted" />
            )}
          </div>

          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <div className="mb-0.5 flex flex-wrap items-center gap-2">
              <Chip color={playbackColor} size="sm" variant="soft">
                <Chip.Label>{playbackLabel}</Chip.Label>
              </Chip>
              <Chip size="sm" variant="secondary">
                <Chip.Label>{track?.metadata_source || "SMTC"}</Chip.Label>
              </Chip>
            </div>

            <div className="truncate text-2xl font-bold tracking-tight text-foreground">
              {track?.title || "No active playback"}
            </div>
            <div className="truncate text-sm font-semibold text-muted">
              {track?.artist || "Open Apple Music and play a track"}
            </div>
            {track?.album ? (
              <div className="truncate text-xs text-muted opacity-80">{track.album}</div>
            ) : null}

            <div className="mt-2 flex flex-col gap-1.5">
              <ProgressBar
                aria-label="Track playback progress"
                color="accent"
                size="sm"
                value={progressPct}
              >
                <ProgressBar.Track className="h-1.5 bg-default/70">
                  <ProgressBar.Fill />
                </ProgressBar.Track>
              </ProgressBar>
              <div className="flex justify-between text-[11px] font-medium text-muted tabular-nums">
                <span>{duration && position !== null ? formatMmSs(position) : "--:--"}</span>
                <span>{duration ? formatMmSs(duration) : "--:--"}</span>
              </div>
            </div>

            <div className="mt-2 flex items-center gap-2">
              <Button
                isDisabled={!track?.track_url}
                size="sm"
                variant="primary"
                onPress={() => {
                  if (track?.track_url) onOpenExternalUrl(track.track_url);
                }}
              >
                <ExternalLink className="size-3.5" />
                Open in Apple Music
              </Button>
            </div>
          </div>
        </Card.Content>
      </Card>

      {/* Discord Rich Presence Preview Card */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="flex flex-row items-center justify-between gap-2 pb-1">
          <div>
            <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
              Discord Preview
            </Card.Title>
            <Card.Description className="text-xs text-muted">
              How your activity card appears on your Discord profile
            </Card.Description>
          </div>
          <Chip className="discord-pill" size="sm" variant="soft">
            <Chip.Label>{discordPreviewStatus}</Chip.Label>
          </Chip>
        </Card.Header>
        <Card.Content>
          <Surface
            className="flex flex-col gap-3 rounded-xl border border-border p-4"
            variant="secondary"
          >
            <div className="text-xs font-bold text-foreground">
              Listening to {styleHeaderLabel}
            </div>
            <div className="flex items-center gap-3.5">
              <div className="flex size-16 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-border bg-surface">
                {track?.artwork_url ? (
                  <img
                    alt="Discord preview cover"
                    className="size-full object-cover"
                    src={track.artwork_url}
                  />
                ) : (
                  <Music2 className="size-6 text-muted" />
                )}
              </div>
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <div className="truncate text-sm font-bold text-foreground">
                  {track?.title || "Nothing playing"}
                </div>
                <div className="truncate text-xs text-muted">
                  {track?.artist || "Start a song to share your status"}
                </div>
                {track ? (
                  <div className="truncate text-xs text-muted opacity-80">
                    {track.album || "Apple Music"}
                  </div>
                ) : null}
              </div>
              {showButton && track?.track_url ? (
                <Chip className="discord-pill shrink-0" size="sm" variant="soft">
                  <Chip.Label>Listen on Apple Music</Chip.Label>
                </Chip>
              ) : null}
            </div>
          </Surface>
        </Card.Content>
      </Card>
    </div>
  );
}
