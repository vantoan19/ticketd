/** The one list of who answers, for the field and for a comment's box. */
import { Fragment } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgents } from "@/features/discussions/use-agents";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { Answerer } from "@/lib/api/design-requests";
import { Check, ChevronDown } from "@/lib/icons";
import type { Send } from "./use-send";

/** A Personal Agent's face, else the harness's mark. */
export function AnswererMark({
  harness,
  agentId,
  name,
}: {
  harness: string;
  agentId: string | null;
  name: string;
}) {
  const agents = useAgents(!!agentId);
  const agent = agentId && agents?.find((each) => each.id === agentId);
  return agent ? (
    <AgentFace agent={agent} size={18} />
  ) : (
    <HarnessMark harness={harness} name={name} decorative />
  );
}

export function WhoAnswers({
  send,
  note,
}: {
  send: Send;
  /** In a comment's box it can also be nobody. */
  note?: { checked: boolean; choose: (note: boolean) => void };
}) {
  const { row, found, choose } = send;
  const inBox = !!note;
  const list = found?.list ?? [];
  const groups: [string, Answerer[]][] = [
    [
      `Chats about ${send.name ?? "this Design"}`,
      list.filter((each) => each.kind === "chat"),
    ],
    ["New Chat", list.filter((each) => each.kind !== "chat")],
  ];
  const name = note?.checked ? "Only a note" : (row?.name ?? "Who answers");
  return (
    <DropdownMenu
      open={inBox ? send.boxMenu : send.menu}
      onOpenChange={inBox ? send.setBoxMenu : send.setMenu}
    >
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="control"
          data-who=""
          disabled={!found || !!send.working}
          aria-label={
            row && !note?.checked
              ? `Sending to ${row.name}. Choose who answers`
              : "Choose who answers"
          }
        >
          {note?.checked ? (
            <DesktopIcon name="Note" size={14} />
          ) : (
            row && (
              <AnswererMark
                harness={row.harness}
                agentId={row.agent_id}
                name={row.name}
              />
            )
          )}
          <span>{name}</span>
          <ChevronDown aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        // Under the box, so that its words stay readable.
        side={inBox ? "bottom" : "top"}
        align="start"
        data-who-list=""
        data-box-part=""
      >
        {groups.map(
          ([head, rows]) =>
            rows.length > 0 && (
              <Fragment key={head}>
                <DropdownMenuLabel>{head}</DropdownMenuLabel>
                {rows.map((each) => (
                  <DropdownMenuItem
                    key={each.value}
                    disabled={!!each.off}
                    onSelect={() => {
                      note?.choose(false);
                      choose(each.value);
                    }}
                  >
                    <AnswererMark
                      harness={each.harness}
                      agentId={each.agent_id}
                      name={each.name}
                    />
                    <span className="design-who-row">
                      <span>{each.name}</span>
                      {(each.off ?? each.about) && (
                        <small>{each.off ?? each.about}</small>
                      )}
                    </span>
                    {!note?.checked && row?.value === each.value && (
                      <Check aria-label="Chosen" />
                    )}
                  </DropdownMenuItem>
                ))}
              </Fragment>
            ),
        )}
        {note && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => note.choose(true)}>
              <DesktopIcon name="Note" size={14} />
              <span className="design-who-row">
                <span>Only a note</span>
                <small>Nobody answers. It stays on the design.</small>
              </span>
              {note.checked && <Check aria-label="Chosen" />}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
