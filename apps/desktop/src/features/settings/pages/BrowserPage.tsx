import { useCallback, useState } from "react";
import { Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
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

export function BrowserPage({
  client = browserClient,
}: {
  client?: Pick<BrowserClient, "clearBrowsingData">;
}) {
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

  return (
    <SettingsPage {...sectionMeta("browser")}>
      {/* Open links radio section (T-UB769) sits above Sign-ins here. */}
      <SettingsSection
        title="Sign-ins"
        caption="Shared by every Browser tab on this computer, kept apart from ticketd’s own data."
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
