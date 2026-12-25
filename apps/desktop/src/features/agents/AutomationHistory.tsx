import { useState } from "react";
import { History } from "@/lib/icons";
import { IconButton } from "@/components/ui/icon-button";
import { ChangeHistory } from "@/features/agents/ChangeHistory";
import { useRevisions } from "@/features/agents/revisions";
import type { Names } from "@/features/agents/change-lines";
import type { ProposedChange } from "@/features/agents/proposals-client";
import { automationsClient, definitionOf } from "@/features/automations/client";

/**
 * The way back from accepted suggestions to an Automation's earlier settings,
 * offered once there are some.
 */
export function AutomationHistory({
  automationId,
  names,
}: {
  automationId: string;
  names: Names;
}) {
  const history = useRevisions(automationId);
  const [current, setCurrent] = useState<ProposedChange | null>(null);
  if (!history.revisions.length) return null;
  const open = () =>
    // Read when asked for: the editor may hold unsaved words until then.
    void automationsClient.automations().then((all) => {
      const found = all.find((item) => item.id === automationId);
      if (found)
        setCurrent({
          kind: "automation",
          automation_id: automationId,
          definition: definitionOf(found),
        });
    });
  return (
    <>
      <IconButton label="History" onClick={open}>
        <History aria-hidden />
      </IconButton>
      {current && (
        <ChangeHistory
          open
          onOpenChange={(next) => !next && setCurrent(null)}
          targetId={automationId}
          history={history}
          current={current}
          names={names}
        />
      )}
    </>
  );
}
