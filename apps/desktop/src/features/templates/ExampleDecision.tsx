import { Button } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";
import { AgentFace } from "@/features/agents/AgentFace";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import "@/features/tickets/ticket-decision-card.css";
import type { TemplateData } from "./template-file";

// An example names no other record to open.
const ignore = () => {};

/** The review card a ticket shows, for the example: its buttons only walk it. */
export function ExampleDecision({
  result,
  agent,
  onDone,
  onChange,
}: {
  result: NonNullable<TemplateData["examples"][number]["result"]>;
  agent: { name: string; picture: string } | null;
  onDone: () => void;
  onChange: () => void;
}) {
  return (
    <Card asChild>
      <section className="ticket-decision-card" aria-label="Ready for review">
        <div className="ticket-decision-sheet">
          <div className="ticket-decision-byline">
            {agent && (
              <>
                <AgentFace
                  agent={{ id: agent.name, avatar: agent.picture }}
                  size={18}
                />
                <span className="text-foreground font-medium">
                  {agent.name}
                </span>
              </>
            )}
            <h3 className="ticket-report-state ms-auto">
              <StatusIcon status="In review" size={14} decorative />
              Ready for review
            </h3>
          </div>
          <div className="ticket-decision-report">
            <div className="ticket-report-lead">
              <MarkdownDocument source={result.lead} select={ignore} />
            </div>
            <MarkdownDocument source={result.text} select={ignore} />
          </div>
          <div className="ticket-decision-row">
            {result.open && (
              <div className="ticket-open-checks">
                <ul className="grid gap-1.5" aria-label="Open checks">
                  <li>
                    <StatusDot tone="attention" size={6} />
                    <span className="text-muted-foreground">{result.open}</span>
                  </li>
                </ul>
              </div>
            )}
            <span className="tpl-evidence">
              <DesktopIcon name="FileText" size={14} />
              Evidence 1
            </span>
            <span className="ticket-evidence-summary">{result.proof}</span>
          </div>
        </div>
        <div className="ticket-decision-lip">
          <CardFooter size="tray">
            <div className="ui-footer-trailing">
              <Button
                type="button"
                variant="ghost"
                size="compact"
                onClick={onChange}
              >
                <DesktopIcon name="Undo2" size={14} />
                Ask for a change
              </Button>
              <Button type="button" size="compact" onClick={onDone}>
                <DesktopIcon name="Check" size={14} />
                Move to Done
              </Button>
            </div>
          </CardFooter>
        </div>
      </section>
    </Card>
  );
}
