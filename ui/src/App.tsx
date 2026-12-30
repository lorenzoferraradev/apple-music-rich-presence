import { Button, Chip, Surface, Switch } from "@heroui/react";
import { Disc3, Minus, Moon, Music2, ScrollText, Settings2, Sun, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type MouseEvent } from "react";
import { flushSync } from "react-dom";
import {
  sendBridgeAction,
  subscribeBridge,
  subscribeGuiNotice,
  type DisplayStyle,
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
        const nextTheme: ThemeMode =
          resp.snapshot.settings.theme === "light" ? "light" : "dark";
        if (
          !document.documentElement.classList.contains("theme-transitioning") &&
          document.documentElement.dataset.theme !== nextTheme
        ) {
          applyRootTheme(nextTheme);
        }
      }
    });
    const unsubscribeNotice = subscribeGuiNotice((notice) => {
      showToast(notice.message, notice.isError);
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
      unsubscribeNotice();
      window.clearInterval(pollId);
      window.clearInterval(tickId);
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, [applyRootTheme, showToast]);

  const handleSetTheme = (theme: ThemeMode) => {
    setSnapshot((prev) =>
      prev ? { ...prev, settings: { ...prev.settings, theme } } : prev
    );
    sendBridgeAction({ action: "set_theme", theme });

    if (document.documentElement.dataset.theme === theme) {
      return;
    }

    const prefersReducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const doc = document as Document & {
      startViewTransition?: (updateCallback: () => void) => { finished: Promise<void> };
    };

    if (!prefersReducedMotion && typeof doc.startViewTransition === "function") {
      const root = document.documentElement;
      root.classList.add("theme-transitioning");
      const transition = doc.startViewTransition(() => {
        flushSync(() => {
          applyRootTheme(theme);
        });
      });
      transition.finished.finally(() => {
        root.classList.remove("theme-transitioning");
      });
    } else {
      applyRootTheme(theme);
    }
  };

  const handleSetEnabled = (enabled: boolean) => {
    setSnapshot((prev) =>
      prev ? { ...prev, settings: { ...prev.settings, enabled } } : prev
    );
    sendBridgeAction({ action: "set_enabled", enabled });
    showToast(enabled ? "Rich Presence enabled" : "Rich Presence disabled");
  };

  const handleSetAutostart = (enabled: boolean) => {
    sendBridgeAction({ action: "set_autostart", enabled });
  };

  const handleSetDisplayStyle = (display_style: DisplayStyle) => {
    setSnapshot((prev) =>
      prev ? { ...prev, settings: { ...prev.settings, display_style } } : prev
    );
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

  const enabled = snapshot?.settings.enabled ?? true;

  const navItems: { id: ActiveView; label: string; icon: typeof Music2 }[] = [
    { id: "now-playing", label: "Now Playing", icon: Disc3 },
    { id: "settings", label: "Settings", icon: Settings2 },
    { id: "cache-logs", label: "Cache & Logs", icon: ScrollText },
  ];

  const handleTitlebarDrag = (event: MouseEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    sendBridgeAction({ action: "window_drag" });
  };

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
      {/*
        Custom Frameless Titlebar (fixed-size non-resizable window)
        Total header height = 48px (7pt + 32 + 8pb + 1border); window = 904 × 400 (48 + 16 + 320 + 16)
        Right 32px buttons: 8px top (1 inset + 7pt), 8px bottom, 8px right, 4px gap
        Left 16px icon: 16px top (1 inset + 7pt + 8), 16px bottom (8 + 8pb), 16px left
      */}
      <header className="relative flex h-[48px] shrink-0 items-center justify-between border-b border-border bg-surface-secondary pt-[7px] pr-[8px] pb-[8px] pl-[16px] select-none">
        {/* Draggable brand/title region */}
        <div
          className="flex h-[32px] min-w-0 flex-1 items-center gap-[8px] pr-[12px]"
          onMouseDown={handleTitlebarDrag}
        >
          <div className="flex size-[16px] shrink-0 items-center justify-center rounded-[4px] bg-accent text-accent-foreground shadow-sm">
            <Music2 className="size-[12px]" />
          </div>
          <span className="truncate text-[12px] leading-[16px] font-bold tracking-tight text-foreground">
            Apple Music Rich Presence
          </span>
          <span className="text-[12px] leading-[16px] font-medium text-muted">
            v{snapshot?.app_version || "0.1.0"}
          </span>
        </div>

        {/* HeroUI v3 Window Controls (Minimize + Close, no Maximize) */}
        <div
          className="relative z-10 flex items-center gap-[4px]"
          onMouseDown={(event) => event.stopPropagation()}
        >
          <Button
            isIconOnly
            aria-label="Minimize window"
            className="h-[32px] w-[32px] min-w-[32px] rounded-[4px] p-0 text-muted hover:text-foreground"
            size="sm"
            variant="ghost"
            onPress={() => sendBridgeAction({ action: "window_minimize" })}
          >
            <Minus className="m-0! size-[16px]" />
          </Button>
          <Button
            isIconOnly
            aria-label="Close dashboard"
            className="h-[32px] w-[32px] min-w-[32px] rounded-[4px] p-0"
            size="sm"
            variant="danger-soft"
            onPress={() => sendBridgeAction({ action: "window_close" })}
          >
            <X className="m-0! size-[16px]" />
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
                <Switch.Content>
                  <Switch.Control>
                    <Switch.Thumb />
                  </Switch.Control>
                </Switch.Content>
              </Switch>
            </Surface>
          </div>
        </aside>

        {/* Main Content */}
        <main
          className={
            activeView === "now-playing"
              ? "overflow-hidden p-[16px]"
              : "app-scroll overflow-y-auto p-[16px]"
          }
        >
          {activeView === "now-playing" ? (
            <NowPlayingView
              nowSecs={nowSecs}
              snapshot={snapshot}
              onDownloadCover={(url, title, artist) =>
                sendBridgeAction({ action: "window_download_cover", url, title, artist })
              }
              onOpenAppleMusic={(url) => sendBridgeAction({ action: "open_apple_music", url })}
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
