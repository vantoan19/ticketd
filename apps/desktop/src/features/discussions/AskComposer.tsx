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
const NOTHING_LEFT: { agentId: string; ids: string[] } = {
  agentId: NOBODY,
  ids: [],
};
const NO_CHANGE: { agentId: string; target: ChangeTarget | null } = {
  agentId: NOBODY,
  target: null,
};
/** A complete "@handle" that the words begin with. */
const ADDRESSED = /^\s*@([\p{L}\p{N}_-]+)(?=\s|$)/u;
const addressed = (words: string) =>
  ADDRESSED.exec(words)?.[1]?.toLowerCase() ?? null;
/** An "@" being typed at the end of the words. */
const MENTION = /(?:^|\s)@([\p{L}\p{N}_-]*)$/u;

function useAgents() {
  /** Undefined while loading, null when the list cannot be read. */
  const [agents, setAgents] = useState<Agent[] | null>();
  useEffect(() => {
    let stale = false;
    agentsClient.list().then(
      (list) => {
        if (!stale) setAgents(list);
      },
      // Commenting still works; only asking is unavailable.
      () => {
        if (!stale) setAgents(null);
      },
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
  blocked = false,
  children,
}: {
  /** The draft's place cannot be used; `children` says why. */
  blocked?: boolean;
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
  /** Resolves to whether the words were saved. */
  onComment: () => Promise<boolean>;
  onAsk: (
    agentId: string,
    excluded: string[],
    change: ChangeTarget | null,
  ) => Promise<boolean>;
  children?: ReactNode;
  /** The heading over what the source itself adds to the context. */
  quotedFrom?: string;
}) {
  const loaded = useAgents();
  const agents = loaded ?? [];
  const [choice, setChoice] = useKept<{
    id: string;
    /** The handle the words began with when it was picked. */
    over: string | null;
  } | null>(`to:${keptKey}`, null);
  // A handle typed at the start chooses its Agent, unless another is picked after.
  const handle = addressed(value);
  const picked = choice && choice.over === handle;
  const named = agents.filter((candidate) => candidate.handle === handle);
  const chosen = picked
    ? choice.id
    : named.length === 1
      ? named[0]!.id
      : (choice?.id ?? defaultAgentId);
  const agent = agents.find((candidate) => candidate.id === chosen);
  // Words meant for an Agent are never turned into a comment unasked.
  const unclear = !picked && handle !== null && named.length > 1;
  const unavailable =
    unclear ||
    (!agent && (Boolean(chosen) || (!picked && handle !== null && !loaded)));
  const why = !unavailable
    ? null
    : loaded === undefined
      ? null
      : loaded === null
        ? "The Agents couldn’t be loaded, so this can’t be sent to an Agent."
        : unclear
          ? `More than one Agent uses @${handle}. Choose one.`
          : "That Agent is no longer available, so this can’t be sent to an Agent.";
  // What goes with the draft, kept with its words and only for the Agent it was
  // chosen for.
  const [left, setLeft] = useKept(`skip:${keptKey}`, NOTHING_LEFT);
  const excluded = agent && left.agentId === agent.id ? left.ids : [];
  const [asking, setAsking] = useKept(`change:${keptKey}`, NO_CHANGE);
  const change = agent && asking.agentId === agent.id ? asking.target : null;

  const partial = MENTION.exec(value)?.[1];
  const mentioned =
    partial === undefined
      ? []
      : agents.filter(
          (candidate) =>
            candidate.handle.startsWith(partial.toLowerCase()) &&
            !(candidate.id === agent?.id && candidate.handle === partial),
        );

  const sent = (done: boolean) => {
    if (!done) return;
    setLeft(NOTHING_LEFT);
    setAsking(NO_CHANGE);
  };
  const keep = async () => sent(await onComment());
  const submit = async () => {
    if (unavailable) return;
    if (!agent) return keep();
    sent(await onAsk(agent.id, excluded, change));
  };

  return (
    <Composer
      blocked={blocked || unavailable}
      label={label}
      submit={agent ? `Send to ${agent.name}` : unavailable ? "Send" : comment}
      value={value}
      placeholder={placeholder}
      onChange={onChange}
      onSubmit={submit}
      suggestions={
        why ? (
          <p role="alert" className="document-discussion-author">
            {why}
          </p>
        ) : (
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
                    const next = `${value.slice(0, value.length - (partial?.length ?? 0))}${candidate.handle} `;
                    onChange(next);
                    setChoice({ id: candidate.id, over: addressed(next) });
                  }}
                >
                  {candidate.name} @{candidate.handle}
                </Button>
              ))}
            </div>
          )
        )
      }
      actions={
        <>
          {agents.length > 0 && (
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
                  onValueChange={(id) => setChoice({ id, over: handle })}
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
          )}
          {agent && (
            <>
              {changeDocumentId !== undefined && (
                <ChangeChoice
                  documentId={changeDocumentId}
                  change={change}
                  onChange={(target) =>
                    setAsking({ agentId: agent.id, target })
                  }
                />
              )}
              <Context
                target={target}
                question={value}
                agentId={agent.id}
                quotedFrom={quotedFrom}
                change={change}
                excluded={excluded}
                onExclude={(ids) => setLeft({ agentId: agent.id, ids })}
              />
            </>
          )}
          {(agent || unavailable) && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={blocked || !value.trim()}
              onClick={() => void keep()}
            >
              Comment only
            </Button>
          )}
        </>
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
  change,
  excluded,
  onExclude,
}: {
  change: ChangeTarget | null;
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
  const asked = JSON.stringify(change);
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
        JSON.parse(asked) as ChangeTarget | null,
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
      asked,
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

/** What is sent whatever is unticked: a requested change, advice and advisers. */
const alwaysSent = (section: ContextSection) =>
  section.id.endsWith(":change") ||
  section.id.endsWith(":advisers") ||
  section.id.endsWith(":source-changed") ||
  section.id.startsWith("advice:");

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
  const all = loaded?.owner === owner ? loaded.sections : [];
  const withheld = all.some((section) => section.id === WITHHELD_MEMORY);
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

  // What was asked for, and who the Agent may ask, cannot be left out. Advisers go
  // with the instructions, and only with them.
  const unadvised = excluded.some((id) => id.endsWith(":defaults"));
  const shown = all.filter(
    (section) =>
      section.body && !(unadvised && section.id.endsWith(":advisers")),
  );
  const fixed = (section: ContextSection) =>
    alwaysSent(section) ||
    (fixedInstructions && section.kind === "agent_defaults");

  const group = (title: string, members: ContextSection[]) =>
    members.length > 0 && (
      <section aria-label={title}>
        <h3>{title}</h3>
        {members.map((section) =>
          fixed(section) ? (
            <p key={section.id}>{section.body}</p>
          ) : (
            <label key={section.id}>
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
              <span>{section.body}</span>
            </label>
          ),
        )}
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
            shown.filter((section) => section.kind === "agent_defaults"),
          )}
          {group(
            "Saved memory",
            shown.filter((section) => section.kind === "memory"),
          )}
          {withheld && (
            <p>
              Saved memory is left out: this app can’t keep it to one Agent.
            </p>
          )}
          {group(
            "Change request",
            shown.filter((section) => section.id.endsWith(":change")),
          )}
          {group(
            quotedFrom,
            shown.filter(
              (section) =>
                section.kind === "task_context" &&
                !section.id.endsWith(":change"),
            ),
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
