import { useCallback, useState } from "react";
import { Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusLabel } from "@/components/ui/status-label";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { browserClient, type BrowserClient } from "@/lib/api/browser";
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

export function BrowserPage({
  client = browserClient,
  isWindows = isWindowsPlatform(),
}: {
  client?: Pick<BrowserClient, "clearBrowsingData">;
  isWindows?: boolean;
}) {
  const { browserOpenLinks } = usePreferences();
  const [saveFailed, setSaveFailed] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [cleared, setCleared] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  const handleClear = useCallback(() => {
    if (clearing) return;
    setClearing(true);
    setFailure(null);
    setCleared(false);
    void client
      .clearBrowsingData()
      .then(() => {
        setCleared(true);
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
        <ChoiceTiles
          aria-label="Open links"
          variant="rows"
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
            description="Choose when you click a link."
          />
          <ChoiceTile
            value="in-app"
            title="In ticketd"
            description="Opens a Browser tab in the Tabs panel."
          />
          <ChoiceTile
            value="external"
            title="In your browser"
            description="Opens your default browser."
          />
        </ChoiceTiles>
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
    </SettingsPage>
  );
}
