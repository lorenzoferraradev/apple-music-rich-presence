import { Button, Chip, Separator, Surface, Switch } from "@heroui/react";
import { Disc3, Minus, Moon, Music2, ScrollText, Settings2, Sun, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type MouseEvent } from "react";
import {
  sendBridgeAction,
  subscribeBridge,
  type DisplayStyle,
  type ResizeDirection,
  type ThemeMode,
  type UiSnapshot,
} from "./bridge";
import { CacheLogsView } from "./components/CacheLogsView";
import { NowPlayingView } from "./components/NowPlayingView";
import { SettingsView } from "./components/SettingsView";

type ActiveView = "now-playing" | "settings" | "cache-logs";

interface ToastState {
  message: string;
  isError: boolean;
}

export default function App() {
  const [activeView, setActiveView] = useState<ActiveView>("now-playing");
  const [snapshot, setSnapshot] = useState<UiSnapshot | null>(null);
  const [localTheme, setLocalTheme] = useState<ThemeMode>("dark");
  const [nowSecs, setNowSecs] = useState(() => Date.now() / 1000);
  const [toast, setToast] = useState<ToastState | null>(null);
  const toastTimerRef = useRef<number | null>(null);

  const showToast = useCallback((message: string, isError = false) => {
    setToast({ message, isError });
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, 2200);
  }, []);

  const applyRootTheme = useCallback((mode: ThemeMode) => {
    setLocalTheme(mode);
    const root = document.documentElement;
    root.classList.remove("dark", "light");
    root.classList.add(mode);
    root.dataset.theme = mode;
  }, []);

  useEffect(() => {
    const unsubscribe = subscribeBridge((resp) => {
      if (!resp.ok && resp.error) {
        showToast(resp.error, true);
        return;
      }
      if (resp.snapshot) {
        setSnapshot(resp.snapshot);
        applyRootTheme(resp.snapshot.settings.theme === "light" ? "light" : "dark");
      }
    });

    sendBridgeAction({ action: "get_state" });
    const pollId = window.setInterval(() => {
      sendBridgeAction({ action: "get_state" });
    }, 1000);
    const tickId = window.setInterval(() => {
      setNowSecs(Date.now() / 1000);
    }, 1000);

    return () => {
      unsubscribe();
      window.clearInterval(pollId);
      window.clearInterval(tickId);
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, [applyRootTheme, showToast]);

  const handleSetTheme = (theme: ThemeMode) => {
    applyRootTheme(theme);
    sendBridgeAction({ action: "set_theme", theme });
  };

  const handleSetEnabled = (enabled: boolean) => {
    sendBridgeAction({ action: "set_enabled", enabled });
    showToast(enabled ? "Rich Presence enabled" : "Rich Presence disabled");
  };

  const handleSetAutostart = (enabled: boolean) => {
    sendBridgeAction({ action: "set_autostart", enabled });
  };

  const handleSetDisplayStyle = (display_style: DisplayStyle) => {
    sendBridgeAction({ action: "set_display_style", display_style });
    showToast("Status display style updated");
  };

  const handleSetShowButton = (show_button: boolean) => {
    sendBridgeAction({ action: "set_show_button", show_button });
    showToast("Button preference saved");
  };

  const handleSetDebounceSecs = (debounce_secs: number) => {
    sendBridgeAction({ action: "set_debounce_secs", debounce_secs });
    showToast(`Debounce set to ${debounce_secs}s`);
  };

  const handleSetDiscordAppId = (app_id: string | null) => {
    sendBridgeAction({ action: "set_discord_app_id", app_id });
    showToast(app_id ? "Discord Application ID saved" : "Reset to default Application ID");
  };

  const handleCopyLogs = (text: string) => {
    const content = text || "";
    const fallbackCopy = () => {
      const ta = document.createElement("textarea");
      ta.value = content;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
      showToast("Logs copied to clipboard");
    };
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(content).then(
        () => showToast("Logs copied to clipboard"),
        fallbackCopy
      );
    } else {
      fallbackCopy();
    }
  };

  const amStatus = snapshot?.apple_music_status || "Idle";
  const amColor =
    amStatus === "Playing" ? "success" : amStatus === "Paused" ? "warning" : "default";

  const enabled = snapshot?.settings.enabled ?? true;
  const dcStatus = !enabled
    ? "Disabled"
    : snapshot?.discord_connected
      ? "Connected"
      : "Waiting";
  const dcColor = !enabled
    ? "warning"
    : snapshot?.discord_connected
      ? "success"
      : "danger";

  const navItems: { id: ActiveView; label: string; icon: typeof Music2 }[] = [
    { id: "now-playing", label: "Now Playing", icon: Disc3 },
    { id: "settings", label: "Settings", icon: Settings2 },
    { id: "cache-logs", label: "Cache & Logs", icon: ScrollText },
  ];

  const startResize = (direction: ResizeDirection) => (event: MouseEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    sendBridgeAction({ action: "window_resize", direction });
  };

  const handleTitlebarDrag = (event: MouseEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    sendBridgeAction({ action: "window_drag" });
  };

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
      {/* Custom Frameless Titlebar */}
      <header className="relative flex h-10 shrink-0 items-center justify-between border-b border-border bg-surface-secondary px-3 select-none">
        {/* Top resize handles (left/right/bottom are handled natively by Win32) */}
        <div
          aria-hidden="true"
          className="absolute top-0 left-0 z-20 h-2 w-2 cursor-nw-resize"
          onMouseDown={startResize("nw")}
        />
        <div
          aria-hidden="true"
          className="absolute top-0 right-2 left-2 z-20 h-1.5 cursor-n-resize"
          onMouseDown={startResize("n")}
        />
        <div
          aria-hidden="true"
          className="absolute top-0 right-0 z-20 h-2 w-2 cursor-ne-resize"
          onMouseDown={startResize("ne")}
        />

        {/* Draggable brand/title region */}
        <div
          className="flex h-full min-w-0 flex-1 items-center gap-2.5 pr-3"
          onMouseDown={handleTitlebarDrag}
        >
          <div className="flex size-5.5 shrink-0 items-center justify-center rounded-md bg-accent text-accent-foreground shadow-sm">
            <Music2 className="size-3.5" />
          </div>
          <span className="truncate text-xs font-bold tracking-tight text-foreground">
            Apple Music Rich Presence
          </span>
          <span className="text-[11px] font-medium text-muted">
            v{snapshot?.app_version || "0.1.0"}
          </span>
        </div>

        {/* HeroUI v3 Window Controls (Minimize + Close, no Maximize) */}
        <div
          className="relative z-10 flex items-center gap-1.5"
          onMouseDown={(event) => event.stopPropagation()}
        >
          <Button
            isIconOnly
            aria-label="Minimize window"
            className="h-7 w-7 min-w-7 rounded-lg text-muted hover:text-foreground"
            size="sm"
            variant="ghost"
            onPress={() => sendBridgeAction({ action: "window_minimize" })}
          >
            <Minus className="size-3.5" />
          </Button>
          <Button
            isIconOnly
            aria-label="Close dashboard"
            className="h-7 w-7 min-w-7 rounded-lg"
            size="sm"
            variant="danger-soft"
            onPress={() => sendBridgeAction({ action: "window_close" })}
          >
            <X className="size-3.5" />
          </Button>
        </div>
      </header>

      <div className="grid min-h-0 flex-1 grid-cols-[232px_1fr]">
        {/* Sidebar */}
        <aside className="flex flex-col gap-4 border-r border-border bg-surface-secondary px-3.5 py-4">
          <div className="flex items-center justify-between gap-2 px-1">
            <span className="text-[11px] font-bold tracking-wider text-muted uppercase">
              Navigation
            </span>
            <Button
              isIconOnly
              aria-label="Toggle dark or light theme"
              size="sm"
              variant="tertiary"
              onPress={() => handleSetTheme(localTheme === "dark" ? "light" : "dark")}
            >
              {localTheme === "dark" ? <Sun className="size-4" /> : <Moon className="size-4" />}
            </Button>
          </div>

          <nav className="flex flex-1 flex-col gap-1">
            {navItems.map((item) => {
              const Icon = item.icon;
              const isActive = activeView === item.id;
              return (
                <Button
                  key={item.id}
                  className={`justify-start gap-2.5 font-semibold ${
                    isActive ? "bg-accent-soft text-accent" : "text-muted hover:text-foreground"
                  }`}
                  fullWidth
                  size="sm"
                  variant="ghost"
                  onPress={() => setActiveView(item.id)}
                >
                  <Icon className="size-4" />
                  {item.label}
                </Button>
              );
            })}
          </nav>

          <div className="flex flex-col gap-3">
            <Separator />
            <div className="flex flex-col gap-2 px-1">
              <div className="flex items-center justify-between text-xs text-muted">
                <span>Apple Music</span>
                <Chip color={amColor} size="sm" variant="soft">
                  <Chip.Label className="text-[10px] font-semibold">{amStatus}</Chip.Label>
                </Chip>
              </div>
              <div className="flex items-center justify-between text-xs text-muted">
                <span>Discord</span>
                <Chip color={dcColor} size="sm" variant="soft">
                  <Chip.Label className="text-[10px] font-semibold">{dcStatus}</Chip.Label>
                </Chip>
              </div>
            </div>

            <Surface
              className="flex items-center justify-between rounded-xl border border-border px-3 py-2.5"
              variant="default"
            >
              <span className="text-xs font-semibold text-foreground">Rich Presence</span>
              <Switch
                aria-label="Enable Rich Presence"
                isSelected={enabled}
                size="sm"
                onChange={handleSetEnabled}
              >
                <Switch.Control>
                  <Switch.Thumb />
                </Switch.Control>
              </Switch>
            </Surface>
          </div>
        </aside>

        {/* Main Content */}
        <main className="app-scroll overflow-y-auto px-6 py-5">
          {activeView === "now-playing" ? (
            <NowPlayingView
              nowSecs={nowSecs}
              snapshot={snapshot}
              onOpenExternalUrl={(url) => sendBridgeAction({ action: "open_external_url", url })}
            />
          ) : activeView === "settings" ? (
            <SettingsView
              snapshot={snapshot}
              onSetAutostart={handleSetAutostart}
              onSetDebounceSecs={handleSetDebounceSecs}
              onSetDiscordAppId={handleSetDiscordAppId}
              onSetDisplayStyle={handleSetDisplayStyle}
              onSetEnabled={handleSetEnabled}
              onSetShowButton={handleSetShowButton}
              onSetTheme={handleSetTheme}
            />
          ) : (
            <CacheLogsView
              snapshot={snapshot}
              onClearCache={() => {
                sendBridgeAction({ action: "clear_cache" });
                showToast("Metadata cache cleared");
              }}
              onCopyLogs={handleCopyLogs}
              onOpenCacheFolder={() => sendBridgeAction({ action: "open_cache_folder" })}
            />
          )}
        </main>
      </div>

      {/* Toast Notification */}
      {toast ? (
        <div className="pointer-events-none fixed right-5 bottom-5 z-50">
          <Chip
            className="shadow-lg"
            color={toast.isError ? "danger" : "default"}
            size="md"
            variant="primary"
          >
            <Chip.Label>{toast.message}</Chip.Label>
          </Chip>
        </div>
      ) : null}
    </div>
  );
}
