import { Button, Card, Chip, ProgressBar } from "@heroui/react";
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

  const artistAlbumText = track
    ? track.album
      ? `${track.artist} — ${track.album}`
      : track.artist
    : "Open Apple Music and play a track";

  return (
    <div className="flex flex-col gap-[24px]">
      <div className="flex items-center justify-between gap-[16px]">
        <div>
          <h1 className="text-[24px] leading-[32px] font-bold tracking-tight text-foreground">
            Now Playing
          </h1>
          <p className="text-[12px] leading-[16px] text-muted">
            Live playback synced from Windows SMTC
          </p>
        </div>
        <Chip
          className="h-[24px] rounded-[8px] px-[8px]"
          color={snapshot?.discord_connected ? "success" : "default"}
          size="sm"
          variant="soft"
        >
          <Chip.Label className="text-[12px] leading-[16px]">
            {snapshot?.sync_status || "Ready"}
          </Chip.Label>
        </Chip>
      </div>

      {/*
        2:1 Now Playing Card (2l × l, 8px grid, concentric corners)
        Outer radius x = 28px (3.5 × 8)
        Inner padding y = 16px (2 × 8) on all sides of both l × l halves
        Inner radius x - y = 12px (1.5 × 8) on Album Cover and Apple Music button
      */}
      <Card className="relative w-full max-w-[640px] gap-0 overflow-hidden rounded-[28px] p-0 shadow-surface">
        {track?.artwork_url ? (
          <div
            className="pointer-events-none absolute -inset-[24px] bg-cover bg-center opacity-35 blur-2xl saturate-125 transition-all duration-500"
            style={{ backgroundImage: `url("${track.artwork_url}")` }}
          />
        ) : null}
        <div className="hero-backdrop-overlay pointer-events-none absolute inset-0" />

        <Card.Content className="relative z-10 grid grid-cols-2 gap-0 p-0">
          {/* Left l × l half: Album Cover */}
          <div className="p-[16px]">
            <div className="flex aspect-square w-full items-center justify-center overflow-hidden rounded-[12px] bg-surface-secondary shadow-md">
              {track?.artwork_url ? (
                <img
                  alt="Album artwork"
                  className="size-full object-cover"
                  src={track.artwork_url}
                />
              ) : (
                <Music2 className="size-[48px] text-muted" />
              )}
            </div>
          </div>

          {/* Right l × l half: Track info, status, progress, Apple Music button */}
          <div className="flex min-w-0 flex-col justify-between p-[16px]">
            <div className="flex min-w-0 flex-col gap-[8px]">
              <h2 className="line-clamp-2 text-[24px] leading-[32px] font-bold tracking-tight text-foreground">
                {track?.title || "No active playback"}
              </h2>

              <div className="flex flex-wrap items-center gap-[8px]">
                <Chip
                  className="h-[24px] rounded-[8px] px-[8px]"
                  color={playbackColor}
                  size="sm"
                  variant="soft"
                >
                  <Chip.Label className="text-[12px] leading-[16px] font-semibold">
                    {playbackLabel}
                  </Chip.Label>
                </Chip>
                <Chip
                  className="h-[24px] rounded-[8px] px-[8px]"
                  size="sm"
                  variant="secondary"
                >
                  <Chip.Label className="text-[12px] leading-[16px]">
                    {track?.metadata_source || "SMTC"}
                  </Chip.Label>
                </Chip>
              </div>

              <p className="line-clamp-2 text-[16px] leading-[24px] font-medium text-muted">
                {artistAlbumText}
              </p>
            </div>

            <div className="mt-auto flex flex-col gap-[16px]">
              <div className="flex flex-col gap-[8px]">
                <ProgressBar
                  aria-label="Track playback progress"
                  color="accent"
                  size="sm"
                  value={progressPct}
                >
                  <ProgressBar.Track className="h-[4px] rounded-full bg-default/70">
                    <ProgressBar.Fill />
                  </ProgressBar.Track>
                </ProgressBar>
                <div className="flex justify-between text-[12px] leading-[16px] font-medium text-muted tabular-nums">
                  <span>{duration && position !== null ? formatMmSs(position) : "--:--"}</span>
                  <span>{duration ? formatMmSs(duration) : "--:--"}</span>
                </div>
              </div>

              <div className="flex justify-end">
                <Button
                  className="h-[32px] gap-[8px] rounded-[12px] px-[16px] text-[12px] leading-[16px] font-semibold"
                  isDisabled={!track?.track_url}
                  size="sm"
                  variant="primary"
                  onPress={() => {
                    if (track?.track_url) onOpenExternalUrl(track.track_url);
                  }}
                >
                  <ExternalLink className="size-[16px]" />
                  Apple Music
                </Button>
              </div>
            </div>
          </div>
        </Card.Content>
      </Card>
    </div>
  );
}
