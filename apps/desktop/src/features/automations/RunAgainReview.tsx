import { useId, useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import { connectorName } from "@/lib/api/connector-call";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import { ArrowUpRight, ExternalLink, RotateCcw } from "@/lib/icons";
import "./automations.css";
import type { AutomationConnectorEffect } from "./client";

export function RunAgainReview({
  effects,
  automationName,
  busy,
  onClose,
  onRunAgain,
  returnFocus,
  failure,
}: {
  effects: AutomationConnectorEffect[] | null;
  automationName: string | undefined;
  busy: boolean;
  onClose: () => void;
  onRunAgain: () => void;
  returnFocus: RefObject<HTMLButtonElement | null>;
  failure: FailureDescription | null;
}) {
  const [linkFailure, setLinkFailure] = useState<FailureDescription | null>(
    null,
  );
  const headingId = useId();
  const made = effects?.filter((effect) => effect.confirmed).length ?? 0;
  const unconfirmed = (effects?.length ?? 0) - made;
  const summary = [
    made > 0 && `${plural(made, "change")} made`,
    unconfirmed > 0 && `${unconfirmed.toLocaleString("en-US")} not confirmed`,
  ]
    .filter(Boolean)
    .join(" · ");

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
      title={automationName ? `Run “${automationName}” again?` : "Run again?"}
      description="The new run may do these a second time. Check what isn’t confirmed first."
      primaryLabel="Run again"
      blockedReason={null}
      primaryIcon={<RotateCcw />}
      onSubmit={onRunAgain}
      busy={busy}
      preventDismiss={busy}
    >
      {failure && <FailureAlert failure={failure} size="compact" />}
      {linkFailure && <FailureAlert failure={linkFailure} size="compact" />}
      <Card
        asChild
        variant="summary"
        className="text-(length:--text-ui) leading-(--text-ui-line)"
      >
        <section aria-labelledby={headingId}>
          <header className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 px-3 py-2">
            <h3 id={headingId} className="flex items-center gap-3 font-medium">
              <ArrowUpRight className="size-4 shrink-0" aria-hidden />
              The earlier run
            </h3>
            <span className="text-muted-foreground">{summary}</span>
          </header>
          <ul role="list">
            {effects?.map(
              ({ id, connector, tool, target, link, confirmed }) => (
                <li
                  key={id}
                  className="run-again-receipt-row border-t border-(--group-hairline)"
                >
                  <div className="flex items-center gap-3">
                    <span className="shrink-0 [&_svg]:size-4">
                      <ConnectorMark id={connector} />
                    </span>
                    <div className="min-w-0 wrap-anywhere">
                      <div>{target}</div>
                      <div className="text-muted-foreground">
                        {connectorName(connector)} · {tool.replaceAll("_", " ")}
                      </div>
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center justify-end gap-x-3 gap-y-1">
                    <span
                      className={
                        confirmed ? "sr-only" : "text-muted-foreground"
                      }
                    >
                      {confirmed ? "Made" : "Not confirmed"}
                    </span>
                    {link?.startsWith("https://") && (
                      <Button
                        type="button"
                        size="inline"
                        variant="link"
                        aria-label={`Open ${target}`}
                        onClick={() => {
                          setLinkFailure(null);
                          void workspaceClient
                            .openLink(link)
                            .catch((reason: unknown) => {
                              setLinkFailure(
                                describeFailure(reason, "open the item"),
                              );
                            });
                        }}
                      >
                        Open
                        <ExternalLink data-icon="inline-end" aria-hidden />
                      </Button>
                    )}
                  </div>
                </li>
              ),
            )}
          </ul>
        </section>
      </Card>
    </DialogShell>
  );
}
