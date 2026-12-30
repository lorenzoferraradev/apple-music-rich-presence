import {
  Card,
  Description,
  Label,
  ListBox,
  Select,
  Separator,
  Slider,
  Switch,
  Tabs,
} from "@heroui/react";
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
}

export function SettingsView({
  snapshot,
  onSetTheme,
  onSetEnabled,
  onSetAutostart,
  onSetDisplayStyle,
  onSetShowButton,
  onSetDebounceSecs,
}: SettingsViewProps) {
  const settings = snapshot?.settings;
  const theme = settings?.theme ?? "dark";
  const enabled = settings?.enabled ?? true;
  const autostart = snapshot?.autostart ?? false;
  const displayStyle = settings?.display_style ?? "app_name";
  const showButton = settings?.show_button ?? true;
  const remoteDebounce = settings?.debounce_secs ?? 2;

  const [debounceDraft, setDebounceDraft] = useState(remoteDebounce);

  useEffect(() => {
    setDebounceDraft(remoteDebounce);
  }, [remoteDebounce]);

  return (
    <Tabs
      className="flex h-full w-full flex-col gap-[16px]"
      defaultSelectedKey="general"
      variant="secondary"
    >
      <Tabs.ListContainer className="shrink-0">
        <Tabs.List aria-label="Settings sections">
          <Tabs.Tab id="general">
            General
            <Tabs.Indicator />
          </Tabs.Tab>
          <Tabs.Tab id="appearance">
            Appearance
            <Tabs.Indicator />
          </Tabs.Tab>
        </Tabs.List>
      </Tabs.ListContainer>

      <Tabs.Panel className="mt-0! flex min-h-0 flex-1 flex-col p-0!" id="general">
        <Card className="flex h-full flex-1 flex-col border border-border py-0! shadow-surface">
          <Card.Content className="grid! flex-1 grid-rows-[1fr_auto_1fr_auto_1fr] gap-0!">
            <div className="flex w-full items-center">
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
            </div>

            <Separator />

            <div className="flex w-full items-center">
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
            </div>

            <Separator />

            <div className="flex w-full items-center">
              <div className="flex w-full flex-col gap-1.5">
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
                <p className="text-xs text-muted">
                  Wait before publishing track changes so rapid skips are coalesced.
                </p>
              </div>
            </div>
          </Card.Content>
        </Card>
      </Tabs.Panel>

      <Tabs.Panel className="mt-0! flex min-h-0 flex-1 flex-col p-0!" id="appearance">
        <Card className="flex h-full flex-1 flex-col border border-border py-0! shadow-surface">
          <Card.Content className="grid! flex-1 grid-rows-[1fr_auto_1fr_auto_1fr] gap-0!">
            <div className="flex w-full items-center justify-between gap-4">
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

            <div className="flex w-full items-center justify-between gap-4">
              <div className="flex flex-col gap-0.5">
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

            <div className="flex w-full items-center">
              <Switch
                className="w-full"
                isSelected={showButton}
                onChange={onSetShowButton}
              >
                <Switch.Content className="flex w-full items-center justify-between gap-4">
                  <span className="flex flex-col gap-0.5">
                    <Label className="text-sm font-semibold text-foreground">
                      Show &ldquo;Listen on Apple Music&rdquo; button
                    </Label>
                    <Description className="text-xs font-normal text-muted">
                      Attach a clickable link button to your Discord activity card
                    </Description>
                  </span>
                  <Switch.Control>
                    <Switch.Thumb />
                  </Switch.Control>
                </Switch.Content>
              </Switch>
            </div>
          </Card.Content>
        </Card>
      </Tabs.Panel>
    </Tabs>
  );
}
