/** The one list of who answers, for the field and for a comment's box. */
import { Fragment, useContext } from "react";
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
import { HarnessMark } from "@/features/chats/HarnessMark";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import type { Answerer } from "@/lib/api/design-requests";
import { Check, ChevronDown } from "@/lib/icons";
import { useAgentNamed } from "./use-agent-named";
import type { Send } from "./use-send";

/** A Personal Agent's face, else the harness's mark. */
export function AnswererMark({
  harness,
  agentId,
  name,
  faceSize = 18,
}: {
  harness: string;
  agentId: string | null;
  name: string;
  faceSize?: 18 | 20;
}) {
  // A Chat of hers is named for her and records no ID here.
  const agent = useAgentNamed(name, agentId);
  return agent ? (
    <AgentFace agent={agent} size={faceSize} />
  ) : (
    <HarnessMark harness={harness} name={name} decorative />
  );
}

/** A Personal Agent is listed with her handle. */
function AnswererName({ name, agentId }: Named) {
  const agent = useAgentNamed(name, agentId);
  return <span>{agent ? `${agent.name} · @${agent.handle}` : name}</span>;
}
type Named = { name: string; agentId: string | null };

/** Those who cannot answer now stand last. */
const answering = (rows: Answerer[]) =>
  [...rows].sort((a, b) => Number(!!a.off) - Number(!!b.off));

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
  const requests = useContext(ChatRequestsContext);
  // Only a Chat that is chosen can be opened.
  const chatId = row?.value.startsWith("chat:") ? row.value.slice(5) : null;
  const list = found?.list ?? [];
  const groups: [string, Answerer[]][] = [
    [
      `Chats about ${send.name ?? "this Design"}`,
      answering(list.filter((each) => each.kind === "chat")),
    ],
    ["New Chat", answering(list.filter((each) => each.kind !== "chat"))],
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
          size="field-picker"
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
                faceSize={20}
              />
            )
          )}
          <span data-who-name="">{name}</span>
          <ChevronDown aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        // Under the box, so that its words stay readable.
        side={inBox ? "bottom" : "top"}
        align="start"
        rowRadius="segment"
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
                    <span className="design-who-mark">
                      <AnswererMark
                        harness={each.harness}
                        agentId={each.agent_id}
                        name={each.name}
                      />
                    </span>
                    <span className="design-who-row">
                      <AnswererName name={each.name} agentId={each.agent_id} />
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
        {!note && requests && chatId && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              onSelect={() =>
                requests.requestChat({
                  kind: "open",
                  chatId,
                  retention: "active",
                })
              }
            >
              <DesktopIcon name="MessageSquareText" size={14} />
              Open the Chat
            </DropdownMenuItem>
          </>
        )}
        {note && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => note.choose(true)}>
              <span className="design-who-mark">
                <DesktopIcon name="Note" size={14} />
              </span>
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
