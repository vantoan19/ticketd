import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { AgentFace } from "@/features/agents/AgentFace";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { sideOf } from "./compare";
import "./compare.css";
import { RouteArt } from "./RouteArt";
import type { Template } from "./template-file";

const SIDES = ["First template", "Second template"] as const;

/** Two templates side by side, before opening either. Looking adds nothing. */
export function CompareDialog({
  templates,
  onClose,
  onOpen,
}: {
  templates: readonly Template[];
  onClose: () => void;
  onOpen: (id: string) => void;
}) {
  const [chosen, setChosen] = useState(() => [
    templates[0]?.id ?? "",
    templates[1]?.id ?? "",
  ]);
  const pair = chosen.flatMap(
    (id) => templates.find((template) => template.id === id) ?? [],
  );
  const sides = pair.map((template) => ({ template, ...sideOf(template) }));

  /** One line of the comparison: its name, then what each template has. */
  const row = (
    label: string,
    cell: (side: (typeof sides)[number]) => ReactNode,
  ) => (
    <>
      <dt>{label}</dt>
      {sides.map((side, at) => (
        <dd key={SIDES[at]}>{cell(side)}</dd>
      ))}
    </>
  );

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Compare templates"
      size="lg"
      primaryLabel={null}
      cancelLabel="Close"
      blockedReason={null}
      onSubmit={() => {}}
    >
      <dl className="tpl tpl-pair">
        <dt>Template</dt>
        {sides.map(({ template }, at) => (
          <dd key={SIDES[at]} className="tpl-pair-pick">
            <RouteArt template={template} />
            <Select
              value={template.id}
              onValueChange={(id) =>
                setChosen((now) =>
                  now.map((old, index) => (index === at ? id : old)),
                )
              }
            >
              <SelectTrigger size="sm" aria-label={SIDES[at]}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {templates.map(({ id, data }) => (
                  <SelectItem key={id} value={id}>
                    {data.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </dd>
        ))}
        {row("Best for", ({ template }) => template.data.for)}
        {row("Ticket types", ({ template }) => (
          <span className="tpl-pair-types">
            {template.data.types.map((type) => (
              <TicketTypeMark
                key={type.name}
                type={{
                  id: type.name,
                  name: type.name,
                  icon: type.icon ?? "shapes",
                  color: type.color ?? "neutral",
                }}
              />
            ))}
          </span>
        ))}
        {row("Also adds", (side) => side.alsoAdds)}
        {row(
          "Example",
          ({ example }) =>
            example && (
              <>
                <b>{example.title}</b>
                <small>{example.way}</small>
              </>
            ),
        )}
        {row("Goes to", ({ holders, you }) => (
          <span className="tpl-pair-who">
            {holders.map((agent) => (
              <span key={agent.id}>
                <AgentFace agent={agent} size={20} />
                {agent.id}
              </span>
            ))}
            {you && (
              <span>
                <DesktopIcon name="UserRound" size={14} />
                You
              </span>
            )}
          </span>
        ))}
        {row("You decide", ({ decide, example }) => (
          <>
            {decide}
            {example?.proof && (
              <>
                <br />
                <small>You see: {example.proof}</small>
              </>
            )}
          </>
        ))}
        {row("", ({ template }) => (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => onOpen(template.id)}
          >
            Open {template.data.name}
          </Button>
        ))}
      </dl>
    </DialogShell>
  );
}
