import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Switch } from "@/components/ui/switch";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import {
  announcement,
  switchDescription,
} from "@/features/settings/pages/agent-browser-program";
import { AgentBrowserProgramRow } from "@/features/settings/pages/AgentBrowserProgramRow";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import type {
  AgentBrowserSettings,
  AgentBrowserSettingsClient,
} from "@/lib/api/agent-browser-settings";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

const MAY_LABEL = { look: "Look only" } as const;
const SWITCH_LABEL = "Let agents use a browser";

function siteName(origin: string) {
  // As the question in the Chat names it.
  return origin.replace(/^http:\/\//, "");
}

/** Absent where ticketd has no browser for agents. */
export function AgentBrowserSection({
  client,
}: {
  client: AgentBrowserSettingsClient;
}) {
  const [settings, setSettings] = useState<AgentBrowserSettings | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const list = useRef<HTMLDivElement>(null);
  /** The site whose Remove was pressed, and the one whose button takes the focus. */
  const removing = useRef<{ origin: string; next: string | undefined }>(null);
  /** "Try again" was pressed, and its button goes when the download starts. */
  const retrying = useRef(false);
  /** The events so far. One that comes after a request is newer than its reply. */
  const events = useRef(0);

  useEffect(() => {
    let live = true;
    let heard = false;
    let unlisten: (() => void) | undefined;
    void client
      .listen((next) => {
        heard = true;
        events.current += 1;
        if (live) setSettings(next);
      })
      .then((stop) => {
        if (!live) return stop();
        unlisten = stop;
        // Read after listening, so that no change falls between the two.
        return client.read().then(
          (read) => {
            if (live && !heard) setSettings(read);
          },
          () => {},
        );
      });
    return () => {
      live = false;
      unlisten?.();
    };
  }, [client]);

  useLayoutEffect(() => {
    const removed = removing.current;
    if (!removed || settings?.sites.some((s) => s.origin === removed.origin))
      return;
    removing.current = null;
    // The button is gone with its row. Focus that moved elsewhere stays there.
    if (document.activeElement !== document.body) return;
    const rows = list.current;
    const next = [...(rows?.querySelectorAll("button") ?? [])].find(
      (button) => button.dataset.site === removed.next,
    );
    (next ?? rows?.querySelector<HTMLElement>("[role='switch']"))?.focus();
  }, [settings]);

  useLayoutEffect(() => {
    const state = settings?.program.state.state;
    if (!retrying.current || state === "failed" || state === "missing") return;
    retrying.current = false;
    if (document.activeElement === document.body)
      list.current?.querySelector<HTMLElement>("[role='switch']")?.focus();
  }, [settings]);

  if (!settings?.available) return null;

  const change = (request: Promise<AgentBrowserSettings>, action: string) => {
    setFailure(null);
    const before = events.current;
    const show = (reply: AgentBrowserSettings) => {
      if (events.current === before) setSettings(reply);
    };
    void request.then(show, (reason: unknown) => {
      setFailure(describeFailure(reason, action));
      // A change that could not be saved may count all the same.
      void client.read().then(show, () => {});
    });
  };

  return (
    <SettingsSection
      title="Agents"
      caption="An agent gets its own temporary browser for a test site. It never uses your tabs or sign-ins."
    >
      <SettingsList ref={list}>
        <SettingsRow
          title={SWITCH_LABEL}
          description={switchDescription(settings)}
          trailing={
            <Switch
              aria-label={SWITCH_LABEL}
              checked={settings.on}
              onCheckedChange={(on) =>
                change(
                  client.turn(on),
                  `turn ${on ? "on" : "off"} the browser for agents`,
                )
              }
            />
          }
        />
        {settings.on &&
          settings.sites.map(({ origin, may, pictures }, index) => (
            <SettingsRow
              key={origin}
              title={siteName(origin)}
              description={
                pictures ? `${MAY_LABEL[may]}, with pictures` : MAY_LABEL[may]
              }
              trailing={
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  data-site={origin}
                  aria-label={`Remove ${siteName(origin)}`}
                  onClick={(event) => {
                    // The next site's button moves under a double click.
                    if (event.detail > 1) return;
                    removing.current = {
                      origin,
                      next: settings.sites[index + 1]?.origin,
                    };
                    change(client.forget(origin), `remove ${siteName(origin)}`);
                  }}
                >
                  Remove
                </Button>
              }
            />
          ))}
        {settings.on && (
          <AgentBrowserProgramRow
            program={settings.program}
            onRetry={() => {
              retrying.current = true;
              change(client.turn(true), "download the browser for agents");
            }}
          />
        )}
      </SettingsList>
      {/* There before it has anything to say, so that the first change is heard. */}
      <div role="status" className="sr-only">
        {settings.on && announcement(settings.program)}
      </div>
      {failure && (
        <FailureAlert size="compact" className="mt-3" failure={failure} />
      )}
    </SettingsSection>
  );
}
