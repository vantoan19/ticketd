import { useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { RotateCw } from "@/lib/icons";
import type { AutomationConnectorEffect } from "./client";

export function RunAgainReview({
  effects,
  busy,
  onClose,
  onRunAgain,
  returnFocus,
  failure,
}: {
  effects: AutomationConnectorEffect[] | null;
  busy: boolean;
  onClose: () => void;
  onRunAgain: () => void;
  returnFocus: RefObject<HTMLButtonElement | null>;
  failure: FailureDescription | null;
}) {
  const [linkFailure, setLinkFailure] = useState<FailureDescription | null>(
    null,
  );
  return (
    <DialogShell
      open={effects !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
          setLinkFailure(null);
        }
      }}
      returnFocus={returnFocus}
      size="sm"
      title="Run again?"
      description="Running again can repeat changes in other services. Check any unconfirmed changes first."
      primaryLabel="Run again"
      blockedReason={null}
      primaryIcon={<RotateCw />}
      onSubmit={onRunAgain}
      busy={busy}
      preventDismiss={busy}
    >
      {failure && <FailureAlert failure={failure} size="compact" />}
      {linkFailure && <FailureAlert failure={linkFailure} size="compact" />}
      <SettingsList aria-label="Changes from the earlier run">
        {effects?.map((effect) => (
          <SettingsRow
            key={effect.id}
            title={effect.target}
            description={`${effect.connector} · ${effect.tool.replaceAll("_", " ")}`}
            detail={effect.confirmed ? "Made" : "Not confirmed"}
            trailing={
              effect.link?.startsWith("https://") && (
                <Button
                  type="button"
                  size="compact"
                  variant="outline"
                  aria-label={`Open ${effect.target}`}
                  onClick={() => {
                    if (!effect.link) return;
                    setLinkFailure(null);
                    void workspaceClient
                      .openLink(effect.link)
                      .catch((reason: unknown) => {
                        setLinkFailure(
                          describeFailure(reason, "open the item"),
                        );
                      });
                  }}
                >
                  Open
                </Button>
              )
            }
          />
        ))}
      </SettingsList>
    </DialogShell>
  );
}
