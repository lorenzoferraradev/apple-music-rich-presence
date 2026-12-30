import { Card, Chip, ProgressBar } from "@heroui/react";
import { Download, Music2 } from "lucide-react";
import type { UiSnapshot } from "../bridge";

interface NowPlayingViewProps {
  snapshot: UiSnapshot | null;
  nowSecs: number;
  onOpenAppleMusic: (url: string | null) => void;
  onDownloadCover: (url: string, title: string, artist: string) => void;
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

export function NowPlayingView({
  snapshot,
  nowSecs,
  onOpenAppleMusic,
  onDownloadCover,
}: NowPlayingViewProps) {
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

  const playbackTextClass = track
    ? track.is_playing
      ? "text-success"
      : "text-warning"
    : "text-muted";

  return (
    <div className="flex min-h-full flex-col gap-[24px]">
      <div className="flex shrink-0 items-center justify-between gap-[16px]">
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

      {/* Vertically centered between the header text and bottom of the view */}
      <div className="flex flex-1 items-center justify-center">
        {/*
          2:1 Now Playing Card (2l × l, 8px grid, concentric corners)
          Outer radius x = 28px (3.5 × 8)
          Inner padding y = 16px (2 × 8) on all sides of both l × l halves
          Inner radius x - y = 12px (1.5 × 8) on Album Cover
          Title -> Status gap = 4px (0.5 × 8), Status -> Artist/Album gap = 8px (1 × 8) => 1:2 ratio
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
            {/* Left l × l half: Album Cover with hover download overlay */}
            <div className="p-[16px]">
              <div className="group relative flex aspect-square w-full items-center justify-center overflow-hidden rounded-[12px] bg-surface-secondary shadow-md">
                {track?.artwork_url ? (
                  <>
                    <img
                      alt="Album artwork"
                      className="size-full object-cover"
                      src={track.artwork_url}
                    />
                    <button
                      aria-label="Download cover"
                      className="absolute inset-0 flex cursor-pointer flex-col items-center justify-center gap-[8px] bg-black/60 text-white opacity-0 backdrop-blur-[2px] transition-opacity duration-200 group-hover:opacity-100 focus-visible:opacity-100"
                      type="button"
                      onClick={() =>
                        onDownloadCover(track.artwork_url!, track.title, track.artist)
                      }
                    >
                      <Download className="size-[24px]" />
                      <span className="text-[12px] leading-[16px] font-semibold">
                        Download cover
                      </span>
                    </button>
                  </>
                ) : (
                  <Music2 className="size-[48px] text-muted" />
                )}
              </div>
            </div>

            {/* Right l × l half: Clickable track info, plain status text, progress bar */}
            <div className="flex min-w-0 flex-col justify-between p-[16px]">
              <div className="flex min-w-0 flex-col gap-[8px]">
                <div className="flex min-w-0 flex-col gap-[4px]">
                  {track ? (
                    <button
                      className="line-clamp-2 w-fit max-w-full cursor-pointer text-left text-[24px] leading-[32px] font-bold tracking-tight text-foreground transition-colors hover:text-accent hover:underline"
                      title="Open song in Apple Music"
                      type="button"
                      onClick={() => onOpenAppleMusic(track.track_url)}
                    >
                      {track.title}
                    </button>
                  ) : (
                    <h2 className="line-clamp-2 text-[24px] leading-[32px] font-bold tracking-tight text-foreground">
                      No active playback
                    </h2>
                  )}
                  <span className={`text-[12px] leading-[16px] font-medium ${playbackTextClass}`}>
                    {playbackLabel}
                  </span>
                </div>

                {track ? (
                  <p className="line-clamp-2 text-[16px] leading-[24px] font-medium text-muted">
                    <button
                      className="cursor-pointer text-left transition-colors hover:text-foreground hover:underline"
                      title="Open artist in Apple Music"
                      type="button"
                      onClick={() => onOpenAppleMusic(track.artist_url ?? track.track_url)}
                    >
                      {track.artist}
                    </button>
                    {track.album ? (
                      <>
                        {" — "}
                        <button
                          className="cursor-pointer text-left transition-colors hover:text-foreground hover:underline"
                          title="Open album in Apple Music"
                          type="button"
                          onClick={() => onOpenAppleMusic(track.album_url ?? track.track_url)}
                        >
                          {track.album}
                        </button>
                      </>
                    ) : null}
                  </p>
                ) : (
                  <p className="line-clamp-2 text-[16px] leading-[24px] font-medium text-muted">
                    Open Apple Music and play a track
                  </p>
                )}
              </div>

              <div className="mt-auto flex flex-col gap-[8px]">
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
            </div>
          </Card.Content>
        </Card>
      </div>
    </div>
  );
}
