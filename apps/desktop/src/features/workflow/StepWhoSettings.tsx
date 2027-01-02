import { useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import type { StepOwnerEntries, StepWho } from "@/lib/api/workflow-contract";
import { useRead } from "@/lib/workspace-reads";

export function StepWhoSettings({
  step,
  busy,
  save,
}: {
  step: StepOwnerEntries;
  busy: boolean;
  save: (entries: StepOwnerEntries, saved: () => void) => void;
}) {
  const agents = useRead(agentsRead, null).value ?? [];
  const heading = useId();
  const picker = useRef<HTMLButtonElement>(null);
  const returnToPicker = useRef(false);
  const [draft, setDraft] = useState<string>();
  const owner = step.who;
  const agentId = owner?.kind === "agent" ? owner.agent : undefined;
  const says = draft ?? step.says ?? "";
  const label = agentId ? `agent:${agentId}` : (owner?.kind ?? "you");

  function changeOwner(value: string) {
    if (value === label && owner) return;
    let who: StepWho;
    if (value.startsWith("agent:")) {
      who = {
        kind: "agent",
        agent: value.slice("agent:".length),
        starts: "by_hand",
        access: "read",
      };
    } else if (value === "holder") {
      who = { kind: "holder" };
    } else {
      who = { kind: "you" };
    }
    save({ who }, () => {});
  }

  return (
    <section className="flow-panel-section" aria-labelledby={heading}>
      <div className="flex items-center gap-3">
        <span id={heading}>Who</span>
        <Select value={label} disabled={busy} onValueChange={changeOwner}>
          <SelectTrigger
            ref={picker}
            size="compact"
            className="min-w-0 flex-1"
            aria-labelledby={heading}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent
            onEscapeKeyDown={() => {
              returnToPicker.current = true;
            }}
            onCloseAutoFocus={(event) => {
              if (!returnToPicker.current) return;
              returnToPicker.current = false;
              event.preventDefault();
              picker.current?.focus({ preventScroll: true });
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape") event.stopPropagation();
            }}
          >
            <SelectItem value="you">You</SelectItem>
            <SelectItem value="holder">Whoever has it</SelectItem>
            {owner?.kind === "nobody" && (
              <SelectItem value="nobody" disabled>
                Nobody
              </SelectItem>
            )}
            {(agents.length > 0 || agentId) && <SelectSeparator />}
            {agentId && !agents.some(({ id }) => id === agentId) && (
              <SelectItem value={label} disabled>
                Agent unavailable
              </SelectItem>
            )}
            {agents.map((agent) => (
              <SelectItem key={agent.id} value={`agent:${agent.id}`}>
                <span className="flex items-center gap-2">
                  <AgentFace agent={agent} size={18} />
                  {agent.name} · @{agent.handle}
                </span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {(owner?.kind === "agent" || owner?.kind === "holder") && (
        <>
          <label className="flow-panel-section">
            <span>Instructions for this step</span>
            <Textarea
              value={says}
              disabled={busy}
              onChange={(event) => setDraft(event.currentTarget.value)}
            />
          </label>
          {draft !== undefined && draft !== (step.says ?? "") && (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => save({ says }, () => setDraft(undefined))}
            >
              Save instructions
            </Button>
          )}
        </>
      )}
    </section>
  );
}
