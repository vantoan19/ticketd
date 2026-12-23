/**
 * The comment box when a saved Agent can be asked: pick or mention one, see what would
 * be supplied, then send, or keep the words as a comment. Nothing starts until Send.
 */
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { agentsClient, type Agent } from "@/features/agents/client";
import {
  agentRequests,
  type AskTarget,
  type ContextSection,
} from "@/lib/api/agent-requests";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ChangeTarget } from "@/lib/api/discussion-changes";
import { useKept } from "./kept";
import { Composer } from "./Thread";

const NOBODY = "";
const WITHHELD_MEMORY = "memory:withheld";
/** An "@" being typed at the end of the words. */
const MENTION = /(?:^|\s)@([\p{L}\p{N}_-]*)$/u;

function useAgents() {
  const [agents, setAgents] = useState<Agent[]>([]);
  useEffect(() => {
    let stale = false;
    agentsClient.list().then(
      (list) => {
        if (!stale) setAgents(list);
      },
      // Commenting still works; only asking is unavailable.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, []);
  return agents;
}

export function AskComposer({
  keptKey,
  target,
  defaultAgentId = null,
  changeDocumentId,
  label,
  comment,
  placeholder,
  value,
  onChange,
  onComment,
  onAsk,
  quotedFrom = "Quoted from the Document",
  children,
}: {
  keptKey: string;
  target: AskTarget;
  /** The Agent last asked here, so a follow-up needs no handle. */
  defaultAgentId?: string | null;
  /**
   * Offers asking for a change, to code in a folder or to this Document. Null offers
   * only the folder, where the discussion is not on a Document.
   */
  changeDocumentId?: string | null;
  label: string;
  /** What the send button says when no Agent is chosen. */
  comment: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  onComment: () => Promise<void>;
  onAsk: (
    agentId: string,
    excluded: string[],
    change: ChangeTarget | null,
  ) => Promise<boolean>;
  children?: ReactNode;
  /** The heading over what the source itself adds to the context. */
  quotedFrom?: string;
}) {
  const agents = useAgents();
  const [choice, setChoice] = useKept<string | null>(`to:${keptKey}`, null);
  const chosen = choice === null ? defaultAgentId : choice;
  const agent = agents.find((candidate) => candidate.id === chosen);
  const [left, setLeft] = useState<{ agentId: string; ids: string[] }>({
    agentId: NOBODY,
    ids: [],
  });
  const excluded = agent && left.agentId === agent.id ? left.ids : [];
  const [change, setChange] = useState<ChangeTarget | null>(null);

  const partial = MENTION.exec(value)?.[1];
  const mentioned =
    partial === undefined
      ? []
      : agents.filter(
          (candidate) =>
            candidate.handle.startsWith(partial.toLowerCase()) &&
            !(candidate.id === agent?.id && candidate.handle === partial),
        );

  const submit = async () => {
    if (!agent) return onComment();
    if (await onAsk(agent.id, excluded, change)) {
      setLeft({ agentId: NOBODY, ids: [] });
      setChange(null);
    }
  };

  return (
    <Composer
      label={label}
      submit={agent ? `Send to ${agent.name}` : comment}
      value={value}
      placeholder={placeholder}
      onChange={onChange}
      onSubmit={submit}
      suggestions={
        mentioned.length > 0 && (
          <div
            role="group"
            aria-label="Agents"
            className="document-discussions-mentions"
          >
            <span className="document-discussion-author">Agents</span>
            {mentioned.map((candidate) => (
              <Button
                key={candidate.id}
                type="button"
                variant="ghost"
                size="compact"
                onClick={() => {
                  onChange(
                    `${value.slice(0, value.length - (partial?.length ?? 0))}${candidate.handle} `,
                  );
                  setChoice(candidate.id);
                }}
              >
                {candidate.name} @{candidate.handle}
              </Button>
            ))}
          </div>
        )
      }
      actions={
        agents.length > 0 && (
          <>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="ghost" size="compact">
                  {agent ? agent.name : "Ask an Agent"}
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuLabel>Agents</DropdownMenuLabel>
                <DropdownMenuRadioGroup
                  value={agent?.id ?? NOBODY}
                  onValueChange={setChoice}
                >
                  {agents.map((candidate) => (
                    <DropdownMenuRadioItem
                      key={candidate.id}
                      value={candidate.id}
                    >
                      {candidate.name}
                    </DropdownMenuRadioItem>
                  ))}
                  <DropdownMenuRadioItem value={NOBODY}>
                    No Agent
                  </DropdownMenuRadioItem>
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            {agent && (
              <>
                {changeDocumentId !== undefined && (
                  <ChangeChoice
                    documentId={changeDocumentId}
                    change={change}
                    onChange={setChange}
                  />
                )}
                <Context
                  target={target}
                  question={value}
                  agentId={agent.id}
                  quotedFrom={quotedFrom}
                  excluded={excluded}
                  onExclude={(ids) => setLeft({ agentId: agent.id, ids })}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  disabled={!value.trim()}
                  onClick={() => void onComment()}
                >
                  Comment only
                </Button>
              </>
            )}
          </>
        )
      }
    >
      {children}
    </Composer>
  );
}

const folderName = (path: string) =>
  path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** Whether the send asks for a reply or for a change, and to what. */
function ChangeChoice({
  documentId,
  change,
  onChange,
}: {
  documentId: string | null;
  change: ChangeTarget | null;
  onChange: (change: ChangeTarget | null) => void;
}) {
  const choose = async (value: string) => {
    if (value === "reply") onChange(null);
    else if (value === "document" && documentId)
      onChange({ kind: "document", id: documentId });
    else {
      const path = await openDialog({ directory: true });
      if (typeof path === "string") onChange({ kind: "folder", path });
    }
  };
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" variant="ghost" size="compact">
          {change === null
            ? "Reply only"
            : change.kind === "document"
              ? "Change this Document"
              : `Change ${folderName(change.path)}`}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup
          value={change?.kind ?? "reply"}
          onValueChange={(value) => void choose(value)}
        >
          <DropdownMenuRadioItem value="reply">
            Reply only
          </DropdownMenuRadioItem>
          {documentId && (
            <DropdownMenuRadioItem value="document">
              Change this Document
            </DropdownMenuRadioItem>
          )}
          <DropdownMenuRadioItem value="folder">
            Change code in a folder…
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** What the next send from the discussion would supply. */
function Context({
  target,
  question,
  agentId,
  quotedFrom,
  excluded,
  onExclude,
}: {
  target: AskTarget;
  /** The words so far: saved memories are chosen by them. */
  question: string;
  agentId: string;
  quotedFrom: string;
  excluded: string[];
  onExclude: (ids: string[]) => void;
}) {
  const { discussionId, documentId, selection } = target;
  const kind = target.source?.kind ?? "document";
  const sourceId = target.source?.id;
  const passage = JSON.stringify(selection);
  const file = JSON.stringify(target.file ?? null);
  const load = useCallback(
    () =>
      agentRequests.preview(
        {
          discussionId,
          documentId,
          ...(sourceId && { source: { kind, id: sourceId } }),
          selection: JSON.parse(passage) as AskTarget["selection"],
          ...(file !== "null" && {
            file: JSON.parse(file) as NonNullable<AskTarget["file"]>,
          }),
        },
        agentId,
        question,
        [],
      ),
    [
      agentId,
      question,
      discussionId,
      documentId,
      kind,
      sourceId,
      passage,
      file,
    ],
  );
  return (
    <ContextList
      owner={agentId}
      load={load}
      quotedFrom={quotedFrom}
      excluded={excluded}
      onExclude={onExclude}
    />
  );
}

/** What the next send would supply: the Agent's instructions apart from quoted text. */
export function ContextList({
  owner,
  load,
  quotedFrom,
  fixedInstructions = false,
  excluded,
  onExclude,
}: {
  /** Who would be sent to: another recipient's context is never shown as theirs. */
  owner: string;
  /** Read each time the list is open and this changes. */
  load: () => Promise<ContextSection[]>;
  quotedFrom: string;
  /** Instructions that cannot be left out are listed without a box. */
  fixedInstructions?: boolean;
  excluded: string[];
  onExclude: (ids: string[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const [loaded, setLoaded] = useState<{
    owner: string;
    sections: ContextSection[];
  } | null>(null);
  const shown = loaded?.owner === owner ? loaded.sections : [];
  const withheld = shown.some((section) => section.id === WITHHELD_MEMORY);
  const sections = shown.filter((section) => section.body);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  useEffect(() => {
    if (!open) return;
    let stale = false;
    load().then(
      (next) => {
        if (stale) return;
        setLoaded({ owner, sections: next });
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale)
          setFailure(
            describeFailure(reason, "show the context", { readable: true }),
          );
      },
    );
    return () => {
      stale = true;
    };
  }, [open, owner, load]);

  const group = (title: string, members: ContextSection[], fixed = false) =>
    members.length > 0 && (
      <section aria-label={title}>
        <h3>{title}</h3>
        {members.map((section) => (
          <label key={section.id}>
            {!fixed && (
              <input
                type="checkbox"
                checked={!excluded.includes(section.id)}
                onChange={(event) =>
                  onExclude(
                    event.target.checked
                      ? excluded.filter((id) => id !== section.id)
                      : [...excluded, section.id],
                  )
                }
              />
            )}
            <span>{section.body}</span>
          </label>
        ))}
      </section>
    );

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button type="button" variant="ghost" size="compact">
          Context
        </Button>
      </PopoverTrigger>
      <PopoverContent>
        <div className="document-discussions-context">
          {failure && <p role="alert">{failure.title}</p>}
          {group(
            "Instructions",
            sections.filter((section) => section.kind === "agent_defaults"),
            fixedInstructions,
          )}
          {group(
            "Saved memory",
            sections.filter((section) => section.kind === "memory"),
          )}
          {withheld && (
            <p>
              Saved memory is left out: this app can’t keep it to one Agent.
            </p>
          )}
          {group(
            quotedFrom,
            sections.filter((section) => section.kind === "task_context"),
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
