import { useCallback, useEffect, useMemo, useState } from "react";
import { Trash2, X } from "@/features/settings/icons";
import { Button } from "@/components/ui/button";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { IconButton } from "@/components/ui/icon-button";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusLabel } from "@/components/ui/status-label";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { LinkPicture } from "@/features/settings/pictures";
import { AgentBrowserSection } from "@/features/settings/pages/AgentBrowserSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { agentBrowserSettingsClient } from "@/lib/api/agent-browser-settings";
import {
  browserClient,
  type BrowserClient,
  type BrowserSiteDecision,
} from "@/lib/api/browser";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { isWindowsPlatform } from "@/lib/platform";
import {
  setPreference,
  usePreferences,
  type BrowserOpenLinksPreference,
} from "@/lib/preferences";

const PERMISSION_LABEL = {
  camera: "Camera",
  microphone: "Microphone",
  location: "Location",
  "clipboard-read": "Clipboard",
} as const;

function decisionText(decision: BrowserSiteDecision): string {
  if (decision.kind === "external-app") {
    const scheme = decision.scheme ?? "";
    return `Opens ${scheme}: links · ${decision.allowed ? "Always" : "Never"}`;
  }
  return `${PERMISSION_LABEL[decision.kind]} · ${decision.allowed ? "Allowed" : "Blocked"}`;
}

function decisionHost(origin: string): string {
  try {
    return new URL(origin).host || origin;
  } catch {
    return origin;
  }
}

export function BrowserPage({
  client = browserClient,
  isWindows = isWindowsPlatform(),
  agents = agentBrowserSettingsClient,
}: {
  agents?: typeof agentBrowserSettingsClient;
  client?: Pick<
    BrowserClient,
    "clearBrowsingData" | "listSiteDecisions" | "removeSiteDecision"
  >;
  isWindows?: boolean;
}) {
  const { browserOpenLinks } = usePreferences();
  const [saveFailed, setSaveFailed] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [cleared, setCleared] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  const [decisions, setDecisions] = useState<BrowserSiteDecision[]>([]);

  const loadDecisions = useCallback(() => {
    return client.listSiteDecisions().then(
      (list) => setDecisions(list),
      () => setDecisions([]),
    );
  }, [client]);

  useEffect(() => {
    let live = true;
    void client.listSiteDecisions().then(
      (list) => {
        if (live) setDecisions(list);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [client]);

  const removeDecision = useCallback(
    (decision: BrowserSiteDecision) => {
      void client
        .removeSiteDecision(decision.origin, decision.kind, decision.scheme)
        .then(loadDecisions, loadDecisions);
    },
    [client, loadDecisions],
  );

  const sites = useMemo(() => {
    const groups = new Map<string, BrowserSiteDecision[]>();
    for (const decision of decisions) {
      const host = decisionHost(decision.origin);
      groups.set(host, [...(groups.get(host) ?? []), decision]);
    }
    return [...groups.entries()];
  }, [decisions]);

  const handleClear = useCallback(() => {
    if (clearing) return;
    setClearing(true);
    setFailure(null);
    setCleared(false);
    void client
      .clearBrowsingData()
      .then(() => {
        setCleared(true);
        setDecisions([]);
        setConfirmOpen(false);
      })
      .catch((reason: unknown) => {
        setFailure(describeFailure(reason, "clear browsing data"));
      })
      .finally(() => {
        setClearing(false);
      });
  }, [clearing, client]);

  const openLinksCaption = `Links in Chats, tickets and Documents. ${isWindows ? "Ctrl-click" : "⌘-click"} always opens your browser.`;

  return (
    <SettingsPage {...sectionMeta("browser")}>
      <SettingsSection title="Open links" caption={openLinksCaption}>
        <div className="pic-choices">
          <ChoiceTiles
            aria-label="Open links"
            variant="preview"
            columns={3}
            value={browserOpenLinks}
            onValueChange={(value) => {
              const saved = setPreference(
                "browserOpenLinks",
                value as BrowserOpenLinksPreference,
              );
              setSaveFailed(!saved);
            }}
          >
            <ChoiceTile
              value="ask"
              title="Ask each time"
              preview={<LinkPicture opens="ask" />}
              description="Choose when you click a link."
            />
            <ChoiceTile
              value="in-app"
              title="In ticketd"
              preview={<LinkPicture opens="in-app" />}
              description="Opens in the Tabs panel."
            />
            <ChoiceTile
              value="external"
              title="In your browser"
              preview={<LinkPicture opens="external" />}
              description="Opens your default browser."
            />
          </ChoiceTiles>
        </div>
        {saveFailed && (
          <FailureAlert
            size="compact"
            className="mt-3"
            failure={{
              code: "failed",
              title: "Couldn’t save the Open links choice",
              sentence: "The previous choice stays.",
              action: null,
              details: "",
            }}
          />
        )}
      </SettingsSection>
      <SettingsSection
        title="Sign-ins"
        caption="Shared by every Browser tab on this computer."
      >
        <SettingsList>
          <SettingsRow
            title="Clear browsing data"
            description="Signs you out of every site and clears cookies and cache."
            detail={
              cleared ? (
                <span role="status">
                  <StatusLabel tone="ready" size="caption">
                    Cleared
                  </StatusLabel>
                </span>
              ) : undefined
            }
            trailing={
              <ConfirmPopover
                open={confirmOpen}
                onOpenChange={(next) => {
                  setConfirmOpen(next);
                  if (!next) setFailure(null);
                }}
                title="Clear browsing data?"
                description="You’ll be signed out of every site in the Browser."
                icon={<Trash2 aria-hidden="true" />}
                confirmLabel="Clear"
                confirmVariant="destructive"
                cancelLabel="Cancel"
                busy={clearing}
                error={failure}
                onConfirm={handleClear}
                trigger={
                  <Button type="button" variant="outline" size="sm">
                    Clear…
                  </Button>
                }
              />
            }
          />
        </SettingsList>
      </SettingsSection>
      <SettingsSection
        title="Site permissions"
        caption="Clearing browsing data also clears these."
      >
        {sites.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            Sites you allow or block appear here.
          </p>
        ) : (
          sites.map(([host, list]) => (
            <SettingsSection
              key={host}
              className="browser-site"
              title={host}
              level={3}
            >
              <SettingsList>
                {list.map((decision) => (
                  <SettingsRow
                    key={`${decision.origin}:${decision.kind}:${decision.scheme ?? ""}`}
                    tight
                    title={decisionText(decision)}
                    trailing={
                      <IconButton
                        type="button"
                        label={`Remove ${decisionText(decision)} for ${host}`}
                        size="icon-compact"
                        tooltipSide="top"
                        onClick={() => removeDecision(decision)}
                      >
                        <X aria-hidden="true" />
                      </IconButton>
                    }
                  />
                ))}
              </SettingsList>
            </SettingsSection>
          ))
        )}
      </SettingsSection>
      <AgentBrowserSection client={agents} />
    </SettingsPage>
  );
}
