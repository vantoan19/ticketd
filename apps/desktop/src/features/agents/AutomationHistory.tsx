import { useCallback, useEffect, useState } from "react";
import { History } from "lucide-react";
import { IconButton } from "@/components/ui/icon-button";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { ChangeHistory } from "@/features/agents/ChangeHistory";
import type { Names } from "@/features/agents/change-lines";
import { proposalsClient } from "@/features/agents/proposals-client";
import { useOnWorkspaceChange } from "@/lib/workspace-change";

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
  const [some, setSome] = useState(false);
  const [open, setOpen] = useState(false);
  const load = useCallback(() => {
    // The button is all this decides; the sheet reports its own failures.
    proposalsClient.revisions(automationId).then(
      (found) => setSome(found.length > 0),
      () => setSome(false),
    );
  }, [automationId]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);
  if (!some) return null;
  return (
    <>
      <IconButton label="History" onClick={() => setOpen(true)}>
        <History aria-hidden />
      </IconButton>
      <Sheet open={open} onOpenChange={setOpen}>
        <SheetContent aria-describedby={undefined}>
          <SheetTitle className="sr-only">Automation history</SheetTitle>
          <div className="agent-form">
            <ChangeHistory
              targetId={automationId}
              names={names}
              onRestored={() => setOpen(false)}
            />
          </div>
        </SheetContent>
      </Sheet>
    </>
  );
}
