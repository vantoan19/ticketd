import { useEffect, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { StatusLabel } from "@/components/ui/status-label";
import { Switch } from "@/components/ui/switch";
import {
  defaultQuickCaptureClient,
  shortcutTokens,
  type QuickCaptureClient,
  type QuickCaptureSettings,
  type ScreenCapturePermission,
  type ShortcutStatus,
} from "@/features/quick-capture/client";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { failureText } from "@/lib/api/describe-failure";
import { modifierKeyLabel } from "@/lib/platform";
import "@/features/settings/pages/quick-capture-page.css";

const DEFAULT_SHORTCUT = "Alt+Shift+T";

const MODIFIER_KEYS = new Set(["Alt", "Control", "Meta", "Shift"]);

/** Translates a live keydown event into a Tauri global-shortcut accelerator string. */
function acceleratorFromEvent(event: KeyboardEvent): string | null {
  if (MODIFIER_KEYS.has(event.key)) return null;
  const parts: string[] = [];
  if (event.metaKey || event.ctrlKey) parts.push("CmdOrCtrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (parts.length === 0) return null;

  let key = event.key;
  if (key === " ") key = "Space";
  else if (key.length === 1) key = key.toUpperCase();
  else if (/^Key[A-Z]$/.test(event.code)) key = event.code.slice(3);
  else if (/^Digit[0-9]$/.test(event.code)) key = event.code.slice(5);
  else if (!/^F([1-9]|1[0-2])$/.test(key)) return null;

  parts.push(key);
  return parts.join("+");
}

export function QuickCapturePage({
  client = defaultQuickCaptureClient,
}: {
  client?: QuickCaptureClient;
}) {
  const macos = modifierKeyLabel() === "⌘";
  const [settings, setSettings] = useState<QuickCaptureSettings>({
    trayEnabled: true,
    keepInTrayOnClose: true,
    shortcut: DEFAULT_SHORTCUT,
  });
  const [shortcutStatus, setShortcutStatus] = useState<ShortcutStatus>({
    configured: DEFAULT_SHORTCUT,
    active: false,
    error: null,
  });
  const [permission, setPermission] = useState<ScreenCapturePermission>({
    supported: macos,
    status: "unknown",
  });
  const [recording, setRecording] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    void Promise.all([
      client.settings().catch(() => null),
      client.shortcutStatus().catch(() => null),
      client.screenCapturePermission().catch(() => null),
    ]).then(([loadedSettings, loadedStatus, loadedPerm]) => {
      if (!live) return;
      if (loadedSettings) setSettings(loadedSettings);
      if (loadedStatus) setShortcutStatus(loadedStatus);
      if (loadedPerm) setPermission(loadedPerm);
    });
    return () => {
      live = false;
    };
  }, [client]);

  const persist = async (next: QuickCaptureSettings) => {
    setError(null);
    setSaving(true);
    try {
      const saved = await client.setSettings(next);
      setSettings(saved);
      const status = await client.shortcutStatus().catch(() => null);
      if (status) setShortcutStatus(status);
    } catch (reason) {
      setError(failureText(reason, "save Quick Capture settings"));
    } finally {
      setSaving(false);
    }
  };

  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecording(false);
        return;
      }
      const accel = acceleratorFromEvent(event);
      if (!accel) return;
      setRecording(false);
      void persist({ ...settings, shortcut: accel });
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording, settings]); // eslint-disable-line react-hooks/exhaustive-deps

  const tokens = settings.shortcut
    ? shortcutTokens(settings.shortcut, macos)
    : [];

  return (
    <SettingsPage {...sectionMeta("quick-capture")}>
      {error && (
        <Alert tone="error" size="compact" role="alert">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      <SettingsSection title="Menu bar">
        <SettingsList>
          <SettingsRow
            variant="top"
            title="Show icon in menu bar"
            titleId="qc-tray-enabled-label"
            description="Left-click opens Quick Capture. Right-click opens the ticketd menu."
            trailing={
              <Switch
                aria-labelledby="qc-tray-enabled-label"
                checked={settings.trayEnabled}
                disabled={saving}
                onCheckedChange={(trayEnabled) =>
                  void persist({ ...settings, trayEnabled })
                }
              />
            }
          />
          <SettingsRow
            variant="top"
            title="Keep running in tray when closing the window"
            titleId="qc-keep-running-label"
            description="Closing the main window hides it instead of quitting. Active background work still stays in the tray even when this is off."
            trailing={
              <Switch
                aria-labelledby="qc-keep-running-label"
                checked={settings.keepInTrayOnClose}
                disabled={saving}
                onCheckedChange={(keepInTrayOnClose) =>
                  void persist({ ...settings, keepInTrayOnClose })
                }
              />
            }
          />
        </SettingsList>
      </SettingsSection>

      <SettingsSection title="Global shortcut">
        <SettingsList>
          <SettingsRow
            variant="top"
            title="Open Quick Capture"
            description="Works from any application. Also listed under Help › Keyboard shortcuts."
            trailing={
              <div className="quick-capture-shortcut-controls">
                {recording ? (
                  <span className="quick-capture-shortcut-hint">
                    Press keys…
                  </span>
                ) : tokens.length > 0 ? (
                  <span className="ui-kbd-group">
                    {tokens.map((token) => (
                      <Kbd key={token}>{token}</Kbd>
                    ))}
                  </span>
                ) : (
                  <span className="quick-capture-shortcut-hint">Off</span>
                )}
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving}
                  onClick={() => setRecording((current) => !current)}
                >
                  {recording ? "Cancel" : settings.shortcut ? "Change" : "Set"}
                </Button>
                {settings.shortcut !== DEFAULT_SHORTCUT && !recording && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={saving}
                    onClick={() =>
                      void persist({ ...settings, shortcut: DEFAULT_SHORTCUT })
                    }
                  >
                    Reset
                  </Button>
                )}
                {settings.shortcut && !recording && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={saving}
                    onClick={() =>
                      void persist({ ...settings, shortcut: null })
                    }
                  >
                    Clear
                  </Button>
                )}
              </div>
            }
          >
            {shortcutStatus.error && (
              <div className="quick-capture-row-alert">
                <Alert tone="error" size="compact">
                  <AlertDescription>{shortcutStatus.error}</AlertDescription>
                </Alert>
              </div>
            )}
          </SettingsRow>
        </SettingsList>
      </SettingsSection>

      <SettingsSection title="Screen capture">
        <SettingsList>
          <SettingsRow
            title="Screen Recording permission"
            description="Needed on macOS to capture regions or windows from other apps into Quick Capture."
            trailing={
              permission.supported ? (
                <div className="quick-capture-permission-controls">
                  {permission.status === "granted" && (
                    <StatusLabel tone="ready">Allowed</StatusLabel>
                  )}
                  {permission.status === "denied" && (
                    <StatusLabel tone="blocked">Needs permission</StatusLabel>
                  )}
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => void client.openScreenCaptureSettings()}
                  >
                    Open System Settings
                  </Button>
                </div>
              ) : (
                <span className="quick-capture-shortcut-hint">macOS only</span>
              )
            }
          />
        </SettingsList>
      </SettingsSection>
    </SettingsPage>
  );
}
