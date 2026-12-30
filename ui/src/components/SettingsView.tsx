import {
  Button,
  Card,
  Description,
  Input,
  Label,
  ListBox,
  Select,
  Separator,
  Slider,
  Switch,
  Tabs,
  TextField,
} from "@heroui/react";
import { RotateCcw, Save } from "lucide-react";
import { useEffect, useState } from "react";
import type { DisplayStyle, ThemeMode, UiSnapshot } from "../bridge";

interface SettingsViewProps {
  snapshot: UiSnapshot | null;
  onSetTheme: (theme: ThemeMode) => void;
  onSetEnabled: (enabled: boolean) => void;
  onSetAutostart: (enabled: boolean) => void;
  onSetDisplayStyle: (style: DisplayStyle) => void;
  onSetShowButton: (show: boolean) => void;
  onSetDebounceSecs: (secs: number) => void;
  onSetDiscordAppId: (appId: string | null) => void;
}

export function SettingsView({
  snapshot,
  onSetTheme,
  onSetEnabled,
  onSetAutostart,
  onSetDisplayStyle,
  onSetShowButton,
  onSetDebounceSecs,
  onSetDiscordAppId,
}: SettingsViewProps) {
  const settings = snapshot?.settings;
  const theme = settings?.theme ?? "dark";
  const enabled = settings?.enabled ?? true;
  const autostart = snapshot?.autostart ?? false;
  const displayStyle = settings?.display_style ?? "app_name";
  const showButton = settings?.show_button ?? true;
  const remoteDebounce = settings?.debounce_secs ?? 2;

  const [debounceDraft, setDebounceDraft] = useState(remoteDebounce);
  const [appIdDraft, setAppIdDraft] = useState(settings?.discord_app_id ?? "");
  const [appIdDirty, setAppIdDirty] = useState(false);

  useEffect(() => {
    setDebounceDraft(remoteDebounce);
  }, [remoteDebounce]);

  useEffect(() => {
    if (!appIdDirty) {
      setAppIdDraft(settings?.discord_app_id ?? "");
    }
  }, [appIdDirty, settings?.discord_app_id]);

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-4">
        <h1 className="text-xl font-bold tracking-tight text-foreground">Settings</h1>
        <p className="text-xs text-muted">Changes are saved automatically to config.toml</p>
      </div>

      {/* Appearance & General */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="pb-1">
          <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
            Appearance &amp; General
          </Card.Title>
        </Card.Header>
        <Card.Content className="flex flex-col gap-4">
          <div className="flex items-center justify-between gap-4">
            <div className="text-sm font-semibold text-foreground">Theme</div>
            <Tabs
              selectedKey={theme}
              onSelectionChange={(key) => {
                if (key === "dark" || key === "light") onSetTheme(key);
              }}
            >
              <Tabs.ListContainer>
                <Tabs.List aria-label="Theme mode">
                  <Tabs.Tab id="dark">
                    Dark
                    <Tabs.Indicator />
                  </Tabs.Tab>
                  <Tabs.Tab id="light">
                    Light
                    <Tabs.Indicator />
                  </Tabs.Tab>
                </Tabs.List>
              </Tabs.ListContainer>
            </Tabs>
          </div>

          <Separator />

          <Switch
            className="w-full"
            isSelected={enabled}
            onChange={onSetEnabled}
          >
            <Switch.Content className="flex w-full items-center justify-between gap-4">
              <span className="flex flex-col gap-0.5">
                <Label className="text-sm font-semibold text-foreground">Enable Rich Presence</Label>
                <Description className="text-xs font-normal text-muted">
                  Temporarily hide your status on Discord without closing the tray app
                </Description>
              </span>
              <Switch.Control>
                <Switch.Thumb />
              </Switch.Control>
            </Switch.Content>
          </Switch>

          <Separator />

          <Switch
            className="w-full"
            isSelected={autostart}
            onChange={onSetAutostart}
          >
            <Switch.Content className="flex w-full items-center justify-between gap-4">
              <span className="flex flex-col gap-0.5">
                <Label className="text-sm font-semibold text-foreground">Start with Windows</Label>
                <Description className="text-xs font-normal text-muted">
                  Launch silently in the System Tray when you sign in
                </Description>
              </span>
              <Switch.Control>
                <Switch.Thumb />
              </Switch.Control>
            </Switch.Content>
          </Switch>
        </Card.Content>
      </Card>

      {/* Discord Presence */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="pb-1">
          <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
            Discord Presence
          </Card.Title>
        </Card.Header>
        <Card.Content className="flex flex-col gap-4">
          <div className="flex items-center justify-between gap-4">
            <div>
              <div className="text-sm font-semibold text-foreground">Status display style</div>
              <div className="text-xs text-muted">
                Choose what appears next to &ldquo;Listening to...&rdquo; in server member lists
              </div>
            </div>
            <Select
              aria-label="Status display style"
              className="w-[184px] shrink-0"
              value={displayStyle}
              onChange={(val) => {
                if (
                  val === "app_name" ||
                  val === "artist" ||
                  val === "track" ||
                  val === "track_artist"
                ) {
                  onSetDisplayStyle(val);
                }
              }}
            >
              <Select.Trigger>
                <Select.Value />
                <Select.Indicator />
              </Select.Trigger>
              <Select.Popover className="border border-border">
                <ListBox>
                  <ListBox.Item id="app_name" textValue="Apple Music">
                    Apple Music
                    <ListBox.ItemIndicator />
                  </ListBox.Item>
                  <ListBox.Item id="artist" textValue="Artist">
                    Artist
                    <ListBox.ItemIndicator />
                  </ListBox.Item>
                  <ListBox.Item id="track" textValue="Track">
                    Track
                    <ListBox.ItemIndicator />
                  </ListBox.Item>
                  <ListBox.Item id="track_artist" textValue="Track - Artist">
                    Track - Artist
                    <ListBox.ItemIndicator />
                  </ListBox.Item>
                </ListBox>
              </Select.Popover>
            </Select>
          </div>

          <Separator />

          <Switch
            className="flex w-full flex-col gap-1"
            isSelected={showButton}
            onChange={onSetShowButton}
          >
            <Switch.Content className="flex w-full items-center justify-between gap-4">
              <Label className="text-sm font-semibold text-foreground">
                Show &ldquo;Listen on Apple Music&rdquo; button
              </Label>
              <Switch.Control>
                <Switch.Thumb />
              </Switch.Control>
            </Switch.Content>
            <Description className="text-xs text-muted">
              Attach a clickable link button to your Discord activity card
            </Description>
          </Switch>

          <Separator />

          <Slider
            className="w-full"
            maxValue={5}
            minValue={0}
            step={1}
            value={debounceDraft}
            onChange={(val) => {
              const next = Array.isArray(val) ? val[0] : val;
              setDebounceDraft(next);
            }}
            onChangeEnd={(val) => {
              const next = Array.isArray(val) ? val[0] : val;
              onSetDebounceSecs(next);
            }}
          >
            <div className="mb-1 flex items-center justify-between">
              <Label className="text-sm font-semibold text-foreground">Skip debounce delay</Label>
              <Slider.Output className="text-xs font-bold text-accent tabular-nums">
                {`${debounceDraft}s`}
              </Slider.Output>
            </div>
            <Slider.Track>
              <Slider.Fill />
              <Slider.Steps />
              <Slider.Thumb />
            </Slider.Track>
          </Slider>
          <p className="-mt-2 text-xs text-muted">
            Wait before publishing track changes so rapid skips are coalesced.
          </p>
        </Card.Content>
      </Card>

      {/* Advanced */}
      <Card className="border border-border shadow-surface">
        <Card.Header className="pb-1">
          <Card.Title className="text-xs font-bold tracking-wider text-muted uppercase">
            Advanced
          </Card.Title>
        </Card.Header>
        <Card.Content className="flex flex-col gap-3">
          <TextField
            fullWidth
            name="discord_app_id"
            value={appIdDraft}
            variant="secondary"
            onChange={(val) => {
              setAppIdDirty(true);
              setAppIdDraft(val);
            }}
          >
            <Label className="text-sm font-semibold text-foreground">Discord Application ID</Label>
            <Input
              className="font-mono text-xs select-text"
              placeholder={
                snapshot?.default_app_id
                  ? `Default: ${snapshot.default_app_id}`
                  : "Default built-in Application ID"
              }
            />
            <Description className="text-xs text-muted">
              Leave blank to use the built-in default application ID.
            </Description>
          </TextField>
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="primary"
              onPress={() => {
                const trimmed = appIdDraft.trim();
                setAppIdDirty(false);
                onSetDiscordAppId(trimmed.length > 0 ? trimmed : null);
              }}
            >
              <Save className="size-3.5" />
              Save
            </Button>
            <Button
              size="sm"
              variant="secondary"
              onPress={() => {
                setAppIdDirty(false);
                setAppIdDraft("");
                onSetDiscordAppId(null);
              }}
            >
              <RotateCcw className="size-3.5" />
              Reset
            </Button>
          </div>
        </Card.Content>
      </Card>
    </div>
  );
}
