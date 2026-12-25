/**
 * The comment box when a saved Agent can be asked: pick or mention one, see what would
 * be supplied, then send, or keep the words as a comment. Nothing starts until Send.
 */
import {
  useCallback,
  useEffect,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
} from "@/components/ui/command";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { IconButton } from "@/components/ui/icon-button";
import { Textarea } from "@/components/ui/textarea";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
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
import { useAgents } from "./use-agents";

const NOBODY = "";
/** cmdk needs a value for every row. */
const NOBODY_VALUE = "comment-only";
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
/** An "@" just typed on its own, which opens the list of Agents. */
const OPENS_PICKER = /(^|\s)@$/;

export function AskComposer({
  keptKey,
  target,
  defaultAgentId = null,
  changeDocumentId,
  label,
  comment,
  placeholder,
  contextSlot,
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
  /** Defaults to what fits the recipient. */
  placeholder?: string;
  /** Where "Context" is drawn when not beside the recipient, such as by the quote. */
  contextSlot?: HTMLElement | null;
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

  const [picking, setPicking] = useState(false);
  const [busy, setBusy] = useState(false);
  const pick = (id: string) => {
    // The "@" that opened the list is not part of the message.
    const words = value.replace(OPENS_PICKER, "$1");
    if (words !== value) onChange(words);
    setChoice({ id, over: addressed(words) });
    setPicking(false);
  };

  const sent = (done: boolean) => {
    if (!done) return;
    setLeft(NOTHING_LEFT);
    setAsking(NO_CHANGE);
  };
  const stopped = busy || blocked || unavailable || !value.trim();
  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (stopped) return;
    setBusy(true);
    sent(agent ? await onAsk(agent.id, excluded, change) : await onComment());
    setBusy(false);
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey))
      void submit(event);
  };

  const context = agent && (
    <Context
      target={target}
      question={value}
      agent={agent}
      quotedFrom={quotedFrom}
      change={change}
      excluded={excluded}
      onExclude={(ids) => setLeft({ agentId: agent.id, ids })}
    />
  );

  return (
    <form className="discussion-composer" onSubmit={submit}>
      {children}
      {why && (
        <p role="alert" className="discussion-muted">
          {why}
        </p>
      )}
      <div className="discussion-sheet">
        <Textarea
          aria-label={label}
          rows={2}
          value={value}
          placeholder={
            placeholder ??
            (agent ? `Reply to ${agent.name}…` : "Add a comment…")
          }
          onChange={(event) => {
            const next = event.target.value;
            onChange(next);
            const typed = (event.nativeEvent as InputEvent).data;
            if (typed === "@" && agents.length && OPENS_PICKER.test(next))
              setPicking(true);
          }}
          onKeyDown={keys}
        />
        <div className="discussion-controls">
          {/* "Comment only" is chosen here, so it shows even with no Agent to list. */}
          {(agents.length > 0 || unavailable) && (
            <>
              <RecipientPicker
                open={picking}
                onOpenChange={setPicking}
                agents={agents}
                agent={agent}
                unavailable={unavailable}
                onPick={pick}
              />
              {!agent && agents.length > 0 && (
                <IconButton
                  type="button"
                  label="Ask an Agent"
                  size="icon-control"
                  onClick={() => setPicking(true)}
                >
                  <DesktopIcon name="AtSign" />
                </IconButton>
              )}
            </>
          )}
          {agent && changeDocumentId !== undefined && (
            <ChangeChoice
              documentId={changeDocumentId}
              change={change}
              onChange={(target) => setAsking({ agentId: agent.id, target })}
            />
          )}
          {contextSlot === undefined && context}
          <span className="discussion-submit">
            <Button
              type="submit"
              size="control"
              aria-label={
                agent ? `Send to ${agent.name}` : unavailable ? "Send" : comment
              }
              disabled={stopped}
            >
              {agent || unavailable ? "Send" : comment}
              <DesktopIcon name="ArrowUp" />
            </Button>
          </span>
        </div>
      </div>
      {contextSlot && createPortal(context, contextSlot)}
    </form>
  );
}

/** Who the words go to: kept as a comment, or put to a saved Agent. */
function RecipientPicker({
  open,
  onOpenChange,
  agents,
  agent,
  unavailable,
  onPick,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  agents: Agent[];
  agent: Agent | undefined;
  /** The words name an Agent that cannot be asked, so nothing is chosen yet. */
  unavailable: boolean;
  onPick: (agentId: string) => void;
}) {
  const nobody = unavailable ? "Choose" : "Comment only";
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <span className="discussion-recipient">
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="control"
            aria-label={`Recipient: ${agent ? agent.name : nobody}`}
          >
            {agent ? (
              <AgentFace agent={agent} size={20} />
            ) : (
              <DesktopIcon name="MessageSquare" />
            )}
            <span>{agent ? `@${agent.handle}` : nobody}</span>
            <DesktopIcon name="ChevronDown" size={14} />
          </Button>
        </PopoverTrigger>
      </span>
      <PopoverContent
        variant="list"
        side="top"
        align="start"
        aria-label="Choose a recipient"
      >
        <div className="discussion-recipients">
          <Command>
            <CommandInput
              aria-label="Search Agents"
              placeholder="Search Agents…"
            />
            <CommandList>
              <CommandEmpty>No matches</CommandEmpty>
              <CommandGroup>
                <CommandItem
                  value={NOBODY_VALUE}
                  keywords={["Comment only"]}
                  onSelect={() => onPick(NOBODY)}
                >
                  <DesktopIcon name="MessageSquare" />
                  Comment only
                  {!agent && !unavailable && (
                    <DesktopIcon name="Check" className="ml-auto" />
                  )}
                </CommandItem>
              </CommandGroup>
              <CommandSeparator />
              <CommandGroup heading="Ask an Agent">
                {agents.map((candidate) => (
                  <CommandItem
                    key={candidate.id}
                    value={candidate.id}
                    keywords={[candidate.name, candidate.handle]}
                    onSelect={() => onPick(candidate.id)}
                  >
                    <AgentFace agent={candidate} />
                    <span className="discussion-row-words">
                      <strong>
                        {candidate.name} · @{candidate.handle}
                      </strong>
                      {candidate.description && (
                        <small>{candidate.description}</small>
                      )}
                    </span>
                    {candidate.id === agent?.id && (
                      <DesktopIcon name="Check" className="ml-auto" />
                    )}
                  </CommandItem>
                ))}
              </CommandGroup>
            </CommandList>
          </Command>
        </div>
      </PopoverContent>
    </Popover>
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
  const name =
    change === null
      ? "Reply only"
      : change.kind === "document"
        ? "Change this Document"
        : `Change ${folderName(change.kind === "folder" ? change.path : "")}`;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {change === null ? (
          <IconButton type="button" label={name} size="icon-control">
            <DesktopIcon name="FilePenLine" />
          </IconButton>
        ) : (
          <Button type="button" variant="ghost" size="control">
            <DesktopIcon name="FilePenLine" />
            <span className="discussion-change">{name}</span>
          </Button>
        )}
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
  agent,
  quotedFrom,
  change,
  excluded,
  onExclude,
}: {
  change: ChangeTarget | null;
  target: AskTarget;
  /** The words so far: saved memories are chosen by them. */
  question: string;
  agent: Agent;
  quotedFrom: string;
  excluded: string[];
  onExclude: (ids: string[]) => void;
}) {
  const agentId = agent.id;
  const { discussionId, documentId, selection } = target;
  const kind = target.source?.kind ?? "document";
  const sourceId = target.source?.id;
  const passage = JSON.stringify(selection);
  const file = JSON.stringify(target.file ?? null);
  const artifact = JSON.stringify(target.artifact ?? null);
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
          ...(artifact !== "null" && {
            artifact: JSON.parse(artifact) as NonNullable<
              AskTarget["artifact"]
            >,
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
      artifact,
      asked,
    ],
  );
  return (
    <ContextList
      owner={agentId}
      name={agent.name}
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
  name,
  load,
  quotedFrom,
  fixedInstructions = false,
  excluded,
  onExclude,
}: {
  /** Who would be sent to: another recipient's context is never shown as theirs. */
  owner: string;
  /** Heads the list with who it is for, where that is not said beside it. */
  name?: string;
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
        <Button type="button" variant="ghost" size="control">
          <DesktopIcon name="Paperclip" />
          {excluded.length ? `Context · ${excluded.length} skipped` : "Context"}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        {...(name && { "aria-label": "Message context" })}
      >
        <div className="document-discussions-context">
          {name && (
            <header>
              <h3>Context for {name}</h3>
              <Button
                type="button"
                variant="ghost"
                size="control"
                onClick={() => setOpen(false)}
              >
                Done
              </Button>
              <p className="discussion-muted">
                Untick what to skip for this message.
              </p>
            </header>
          )}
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
