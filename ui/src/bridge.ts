export type ThemeMode = "dark" | "light";
export type DisplayStyle = "app_name" | "artist" | "track" | "track_artist";

export interface UserSettings {
  enabled: boolean;
  theme: ThemeMode;
  display_style: DisplayStyle;
  show_button: boolean;
  debounce_secs: number;
  discord_app_id: string | null;
}

export interface CacheStats {
  entry_count: number;
  file_size_bytes: number;
  path: string;
}

export interface UiTrackSnapshot {
  title: string;
  artist: string;
  album: string;
  artwork_url: string | null;
  track_url: string | null;
  artist_url: string | null;
  album_url: string | null;
  metadata_source: string;
  position_secs: number | null;
  duration_secs: number | null;
  started_at_unix_secs: number | null;
  ends_at_unix_secs: number | null;
  is_playing: boolean;
}

export interface UiSnapshot {
  app_version: string;
  settings: UserSettings;
  effective_app_id: string;
  default_app_id: string;
  autostart: boolean;
  apple_music_status: string;
  track: UiTrackSnapshot | null;
  discord_connected: boolean;
  discord_status_label: string;
  sync_status: string;
  cache: CacheStats;
  log_size_bytes: number;
}

export type UiAction =
  | { action: "get_state" }
  | { action: "set_enabled"; enabled: boolean }
  | { action: "set_autostart"; enabled: boolean }
  | { action: "set_theme"; theme: ThemeMode }
  | { action: "set_display_style"; display_style: DisplayStyle }
  | { action: "set_show_button"; show_button: boolean }
  | { action: "set_debounce_secs"; debounce_secs: number }
  | { action: "set_discord_app_id"; app_id: string | null }
  | { action: "open_cache_folder" }
  | { action: "clear_cache" }
  | { action: "clear_logs" }
  | { action: "open_external_url"; url: string }
  | { action: "open_apple_music"; url: string | null }
  | { action: "window_drag" }
  | { action: "window_minimize" }
  | { action: "window_close" }
  | { action: "window_download_cover"; url: string; title: string; artist: string };

export interface BridgeResponse {
  ok: boolean;
  error: string | null;
  snapshot: UiSnapshot | null;
}

export interface GuiNotice {
  message: string;
  isError: boolean;
}

declare global {
  interface Window {
    ipc?: {
      postMessage: (message: string) => void;
    };
    __onBridgeResponse?: (response: BridgeResponse) => void;
    __onGuiNotice?: (notice: GuiNotice) => void;
  }
}

export function sendBridgeAction(action: UiAction): void {
  window.ipc?.postMessage(JSON.stringify(action));
}

export function subscribeBridge(handler: (response: BridgeResponse) => void): () => void {
  window.__onBridgeResponse = handler;
  return () => {
    if (window.__onBridgeResponse === handler) {
      delete window.__onBridgeResponse;
    }
  };
}

export function subscribeGuiNotice(handler: (notice: GuiNotice) => void): () => void {
  window.__onGuiNotice = handler;
  return () => {
    if (window.__onGuiNotice === handler) {
      delete window.__onGuiNotice;
    }
  };
}
