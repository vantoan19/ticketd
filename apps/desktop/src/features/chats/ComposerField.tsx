import { MidName } from "@/features/chats/MidName";
import { failureText } from "@/lib/api/describe-failure";
import { useWaitingDelay } from "@/lib/waiting";
import {
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
} from "react";
import { Bot, File, FileText, Folder, FolderKanban, Layers } from "@/lib/icons";
import { Reference } from "@/components/ui/reference";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  isArchivedProjectRecord,
  type FolderFile,
  type LinkedRecord,
} from "@/features/chats/client";
import type { codexSkillSearch } from "@/features/chats/composer-skills";
import { matchingAgents, type AgentChoice } from "@/features/chats/recipient";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { archivedProjectHint } from "@/features/projects/project-assignment";
import {
  insertToken,
  mentionText,
  reconcile,
  removeToken,
  stepOver,
  triggerAt,
  type Insert,
  type Token,
  type Trigger,
} from "@/features/chats/composer-mentions";

export type ComposerCommand = {
  name: string;
  description?: string | null | undefined;
  run?: (() => void) | undefined;
};

/** Where the composer's mention and command menus find what they offer. */
export type ComposerMentions = {
  /** Tickets, Documents and Projects by name. */
  records: (query: string) => Promise<LinkedRecord[]>;
  /** Shown under `#` before anything is typed. */
  linked: LinkedRecord[];
  /** The folder `@` lists; absent when there is none to read yet. */
  folder?: { name: string; files: (query: string) => Promise<FolderFile[]> };
  /** Commands the harness or Chat supports. */
  commands?: ComposerCommand[] | undefined;
  /** Saved Agents this composer can address; absent or empty offers none. */
  agents?: AgentChoice[] | undefined;
  /** Agents on another Chat app: choosing one sends to a new Chat. */
  elsewhere?: (AgentChoice & { reason: string })[] | undefined;
  skills?: ReturnType<typeof codexSkillSearch> | undefined;
  harness: string;
};

type Option = {
  id: string;
  insert: Insert;
  group: string;
  run?: (() => void) | undefined;
  agent?: AgentChoice;
  /** Why this one cannot be chosen. */
  unavailable?: string;
  /** An Agent asked in a new Chat, because of this. */
  newChat?: string;
};
/** A search's answer, for the trigger `key` it was asked for. */
type Answer = {
  key: string;
  options: Option[];
  state: "ready" | "failed";
  error?: string;
  archivedProject?: string | undefined;
};

const RECORD_GROUPS = {
  ticket: "Tickets",
  document: "Documents",
  project: "Projects",
  plan: "Plans",
} as const;

function recordOptions(records: LinkedRecord[], group?: string): Option[] {
  return records.map((record) => ({
    id: `${record.kind}:${record.id}`,
    group: group ?? RECORD_GROUPS[record.kind],
    insert: { kind: "record", text: mentionText(record), record },
  }));
}

/**
 * Edits `textarea` through the browser's own editing, so ⌘Z undoes it; where
 * that is unavailable, `fallback` sets the text directly.
 */
function replaceRange(
  textarea: HTMLTextAreaElement,
  start: number,
  end: number,
  replacement: string,
  fallback: () => void,
) {
  textarea.focus();
  textarea.setSelectionRange(start, end);
  if (!browserEdit(replacement)) fallback();
}

function browserEdit(replacement: string) {
  try {
    return (
      typeof document.execCommand === "function" &&
      document.execCommand(
        replacement ? "insertText" : "delete",
        false,
        replacement,
      )
    );
  } catch {
    return false;
  }
}

/** Hands the box to the caller's ref as well as the field's own. */
function shareNode(
  ref: Ref<HTMLTextAreaElement> | undefined,
  node: HTMLTextAreaElement | null,
) {
  if (typeof ref === "function") ref(node);
  else if (ref) ref.current = node;
}

function OptionLabel({ option }: { option: Option }) {
  const pick = option.insert;
  if (option.agent)
    return (
      <>
        <Bot size={14} aria-hidden />
        <span className="chat-menu-title">{option.agent.name}</span>
        <span className="chat-menu-detail">
          <bdi>@{option.agent.handle}</bdi>
        </span>
      </>
    );
  if (pick.kind === "record") {
    const record = pick.record;
    if (record.kind === "ticket")
      return (
        <>
          <StatusIcon
            status={record.status}
            own={record.project_status}
            size={14}
            decorative
          />
          <Reference>{record.reference}</Reference>
          <span className="chat-menu-title">{record.title}</span>
        </>
      );
    return (
      <>
        {record.kind === "project" ? (
          <FolderKanban size={14} aria-hidden />
        ) : record.kind === "plan" ? (
          <Layers size={14} aria-hidden />
        ) : (
          <FileText size={14} aria-hidden />
        )}
        <span className="chat-menu-title">{record.title}</span>
      </>
    );
  }
  if (pick.kind === "path") {
    const parts = pick.text.split("/");
    const name = parts.pop() ?? pick.text;
    return (
      <>
        {option.group === "folder" ? (
          <Folder size={14} aria-hidden />
        ) : (
          <File size={14} aria-hidden />
        )}
        <MidName name={name} className="chat-menu-title" />
        {parts.length > 0 && (
          <span className="chat-menu-detail">
            <bdo dir="ltr">{parts.join("/")}</bdo>
          </span>
        )}
      </>
    );
  }
  return <span className="chat-menu-mono">{pick.text}</span>;
}

/**
 * The composer's message box with its `#` record, `@` path and `/` command
 * menus. Inserted mentions are tokens over the plain text: a record is drawn
 * as a link (in a layer behind the text, so the text itself stays editable as
 * typed) and is linked when the message is sent. Focus never leaves the box;
 * while a menu is open the box is its combobox.
 */
export function ComposerField({
  text,
  tokens,
  onChange,
  onKeyDown,
  mentions,
  onAgent,
  elsewhereRefused = false,
  placeholder,
  autoFocus,
  readOnly,
  inputRef,
}: {
  text: string;
  tokens: Token[];
  onChange: (text: string, tokens: Token[]) => void;
  /** Keys the menus and tokens did not take: Enter, ↑. */
  onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => void;
  mentions?: ComposerMentions | undefined;
  /** An Agent was picked from `@`; it becomes the recipient, not text. */
  onAgent?: ((agent: AgentChoice) => void) | undefined;
  /** A queued message is being edited, which cannot move to a new Chat. */
  elsewhereRefused?: boolean;
  placeholder: string;
  autoFocus: boolean;
  readOnly: boolean;
  inputRef?: Ref<HTMLTextAreaElement> | undefined;
}) {
  const box = useRef<HTMLTextAreaElement | null>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const listId = useId();
  const [trigger, setTrigger] = useState<(Trigger & { text: string }) | null>(
    null,
  );
  /** The trigger Escape closed; it stays closed until another one starts. */
  const [dismissed, setDismissed] = useState<Pick<
    Trigger,
    "start" | "char"
  > | null>(null);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [active, setActive] = useState(0);
  const [announce, setAnnounce] = useState("");
  const removed = useRef<Token[]>([]);
  /** A pick being inserted: added as a token once the edit lands. */
  const inserting = useRef<{ start: number; insert: Insert } | null>(null);
  const caretAfter = useRef<number | null>(null);

  useLayoutEffect(() => {
    const caret = caretAfter.current;
    if (caret === null || !box.current) return;
    caretAfter.current = null;
    box.current.setSelectionRange(caret, caret);
  });

  // The box opened with a prefill: the caret waits after it. Only the text the
  // box opened with counts, so this runs once.
  const caretAfterPrefill = useEffectEvent(() => {
    const field = box.current;
    if (autoFocus && field && text)
      field.setSelectionRange(text.length, text.length);
  });
  useLayoutEffect(() => caretAfterPrefill(), []);

  if (trigger && trigger.text !== text) {
    setTrigger(null);
    setDismissed(null);
  }
  const open =
    !readOnly &&
    trigger?.text === text &&
    (trigger.start !== dismissed?.start || trigger.char !== dismissed.char) &&
    mentions
      ? trigger
      : null;
  const openKey = open ? `${open.char}${open.start}:${open.query}` : "";
  const query = open?.query.trim() ?? "";
  const skillSearch = open?.char === "$" ? mentions?.skills : undefined;
  const searchingSkills = skillSearch !== undefined;
  const workspaceChange = useWorkspaceChange();
  const linkedProjects =
    open?.char === "#"
      ? mentions?.linked
          .filter(({ kind }) => kind === "project")
          .map((record) => [
            record.id,
            record.title,
            isArchivedProjectRecord(record),
          ])
      : undefined;
  // One lookup per account and folder supplies the open skill menu.
  const searchKey = skillSearch
    ? skillSearch.key
    : open?.char === "#"
      ? JSON.stringify([openKey, workspaceChange, linkedProjects])
      : openKey;
  // Linked records and the harness's commands are at hand; only searches wait.
  const atHand: Option[] | null =
    !open || !mentions
      ? null
      : open.char === "/"
        ? (mentions.commands ?? [])
            .filter((command) =>
              command.name.toLowerCase().includes(query.toLowerCase()),
            )
            .map((command) => ({
              id: command.name,
              group: command.description ?? "",
              insert: { kind: "command", text: `/${command.name}` },
              run: command.run,
            }))
        : null;
  // `#` with nothing typed: the linked records at once, then the recently
  // updated ones the host finds for an empty query.
  const linkedFirst =
    open?.char === "#" && !query && mentions
      ? recordOptions(
          mentions.linked.filter((record) => !isArchivedProjectRecord(record)),
          "Linked to this Chat",
        )
      : null;
  const searches = Boolean(
    open && atHand === null && (open.char !== "$" || searchingSkills),
  );
  // What the open trigger asks for, read when its search changes.
  const search = useEffectEvent(
    ():
      | Promise<Pick<Answer, "options" | "archivedProject">>
      | null
      | undefined => {
      if (!open || !mentions) return null;
      if (open.char === "$")
        return skillSearch?.load().then((skills) => ({
          options: skills.map((skill): Option => ({
            id: skill.name,
            group: skill.description,
            insert: { kind: "skill", text: `$${skill.name}` },
          })),
        }));
      const folder = mentions.folder;
      return open.char === "#"
        ? mentions.records(query).then((found) => {
            const eligible = found.filter(
              (record) => !isArchivedProjectRecord(record),
            );
            return {
              archivedProject:
                eligible.length === 0
                  ? found.find(isArchivedProjectRecord)?.title
                  : undefined,
              options: linkedFirst
                ? [
                    ...linkedFirst,
                    ...recordOptions(
                      eligible.filter(
                        (record) =>
                          !mentions.linked.some(
                            (linked) =>
                              linked.kind === record.kind &&
                              linked.id === record.id,
                          ),
                      ),
                      "Recent",
                    ),
                  ]
                : recordOptions(
                    eligible.sort(
                      (a, b) =>
                        Object.keys(RECORD_GROUPS).indexOf(a.kind) -
                        Object.keys(RECORD_GROUPS).indexOf(b.kind),
                    ),
                  ),
            };
          })
        : folder
          ? folder.files(query).then((files) => ({
              options: files.map((file): Option => ({
                id: file.path,
                group: file.folder ? "folder" : "file",
                insert: { kind: "path", text: file.path },
              })),
            }))
          : null;
    },
  );
  useEffect(() => {
    if (!searches) return;
    let current = true;
    search()?.then(
      (result) =>
        current && setAnswer({ key: searchKey, ...result, state: "ready" }),
      (reason: unknown) =>
        current &&
        setAnswer({
          key: searchKey,
          options: [],
          state: "failed",
          error: failureText(
            reason,
            searchingSkills ? "load skills" : "search",
          ),
        }),
    );
    return () => {
      current = false;
    };
  }, [searchKey, searches, searchingSkills]);
  // A new trigger or skill scope starts at its first option.
  const selectionKey = skillSearch
    ? JSON.stringify([openKey, skillSearch.key])
    : openKey;
  const [activeFor, setActiveFor] = useState(selectionKey);
  if (activeFor !== selectionKey) {
    setActiveFor(selectionKey);
    setActive(0);
  }

  const commandsListed = (mentions?.commands?.length ?? 0) > 0;
  const answered = answer?.key === searchKey ? answer : null;
  const matches = searchingSkills
    ? answered?.options.filter((option) =>
        option.id.toLowerCase().includes(query.toLowerCase()),
      )
    : answered?.options;
  const agentOptions: Option[] =
    open?.char === "@" && onAgent
      ? matchingAgents(mentions?.agents ?? [], query).map((agent) => ({
          id: `agent:${agent.id}`,
          group: "agent",
          agent,
          insert: { kind: "command", text: "" },
          run: () => onAgent(agent),
        }))
      : [];
  const elsewhereOptions: Option[] =
    open?.char === "@" && onAgent
      ? matchingAgents(mentions?.elsewhere ?? [], query).map((agent) => ({
          id: `agent:${agent.id}`,
          group: "agent",
          agent,
          insert: { kind: "command", text: "" },
          ...(elsewhereRefused
            ? { unavailable: agent.reason }
            : { newChat: agent.reason, run: () => onAgent(agent) }),
        }))
      : [];
  const shown =
    open &&
    !(open.char === "/" && !commandsListed) &&
    !(open.char === "$" && !searchingSkills) &&
    !(
      open.char === "@" &&
      !mentions?.folder &&
      agentOptions.length + elsewhereOptions.length === 0
    )
      ? {
          trigger: open,
          options: [
            ...agentOptions,
            ...(atHand ?? matches ?? linkedFirst ?? []),
            ...elsewhereOptions,
          ],
          state:
            atHand ||
            (!answered && linkedFirst?.length) ||
            (open.char === "@" && !mentions?.folder)
              ? "ready"
              : (answered?.state ?? "searching"),
          error: answered?.error,
        }
      : null;
  const options = shown?.options ?? [];
  const searchingMenu = shown?.state === "searching" && options.length === 0;
  const waitingSearching = useWaitingDelay(searchingMenu, searchKey);

  const updateTrigger = (value: string, caret: number) => {
    const found = triggerAt(value, caret);
    setTrigger(found && { ...found, text: value });
    if (
      dismissed &&
      (value.charAt(dismissed.start) !== dismissed.char ||
        (found &&
          (found.start !== dismissed.start || found.char !== dismissed.char)))
    )
      setDismissed(null);
  };

  const changed = (next: string, caret: number) => {
    let nextTokens = reconcile(text, next, tokens, removed.current);
    const pick = inserting.current;
    if (pick) {
      inserting.current = null;
      const token = {
        ...pick.insert,
        start: pick.start,
        end: pick.start + pick.insert.text.length,
      } as Token;
      nextTokens = [
        ...nextTokens.filter(
          (item) => item.end <= token.start || item.start >= token.end,
        ),
        token,
      ].sort((a, b) => a.start - b.start);
    }
    onChange(next, nextTokens);
    updateTrigger(next, caret);
  };

  const pick = (option: Option) => {
    const textarea = box.current;
    if (!textarea || !open || option.unavailable) return;
    const caret = textarea.selectionStart;
    if (option.run) {
      replaceRange(textarea, open.start, caret, "", () => {
        caretAfter.current = open.start;
        changed(text.slice(0, open.start) + text.slice(caret), open.start);
      });
      setTrigger(null);
      option.run();
      return;
    }
    const after = text.slice(caret);
    const spaced = /^\s/.test(after)
      ? option.insert.text
      : `${option.insert.text} `;
    inserting.current = { start: open.start, insert: option.insert };
    replaceRange(textarea, open.start, caret, spaced, () => {
      inserting.current = null;
      const inserted = insertToken(text, tokens, open, caret, option.insert);
      caretAfter.current = inserted.caret;
      onChange(inserted.text, inserted.tokens);
    });
    setTrigger(null);
    setAnnounce(
      option.insert.kind === "record"
        ? `Inserted ${option.insert.text}. Links when you send.`
        : `Inserted ${option.insert.text}.`,
    );
  };

  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    const textarea = event.currentTarget;
    if (shown) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (options.length === 0) return;
        const step = event.key === "ArrowDown" ? 1 : -1;
        setActive((index) => (index + step + options.length) % options.length);
        return;
      }
      if (event.key === "Enter" || event.key === "Tab") {
        const option = options[active];
        if (option) {
          // Inserting never sends.
          event.preventDefault();
          pick(option);
          return;
        }
        // While the menu is open, Enter never sends, even with no row to
        // insert yet (still searching, or nothing matches) (CH-46).
        if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          return;
        }
      }
      if (event.key === "Escape") {
        // Closes the menu and keeps the text; a second Escape is Stop's.
        event.preventDefault();
        event.stopPropagation();
        const { start, char } = shown.trigger;
        setDismissed({ start, char });
        return;
      }
    }
    const caret = textarea.selectionStart;
    const collapsed = caret === textarea.selectionEnd;
    const plain = !event.shiftKey && !event.metaKey && !event.altKey;
    if (collapsed && plain && !event.ctrlKey) {
      if (!readOnly && (event.key === "Backspace" || event.key === "Delete")) {
        const removal = removeToken(
          text,
          tokens,
          caret,
          event.key === "Backspace" ? "back" : "forward",
        );
        if (removal) {
          event.preventDefault();
          removed.current = [...removed.current.slice(-19), removal.removed];
          replaceRange(
            textarea,
            removal.removed.start,
            removal.removed.end,
            "",
            () => {
              caretAfter.current = removal.caret;
              onChange(removal.text, removal.tokens);
            },
          );
          setAnnounce(`Removed ${removal.removed.text}.`);
          return;
        }
      }
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        const to = stepOver(
          tokens,
          caret,
          event.key === "ArrowLeft" ? "left" : "right",
        );
        if (to !== null) {
          event.preventDefault();
          textarea.setSelectionRange(to, to);
          return;
        }
      }
    }
    onKeyDown(event);
  };

  const activeOption = options[active];
  const optionId = (index: number) => `${listId}-${index}`;
  const groups: { name: string; items: { option: Option; index: number }[] }[] =
    [];
  if (shown?.trigger.char === "#")
    options.forEach((option, index) => {
      const group = groups.find((item) => item.name === option.group);
      if (group) group.items.push({ option, index });
      else groups.push({ name: option.group, items: [{ option, index }] });
    });
  else if (shown) {
    const items = options.map((option, index) => ({ option, index }));
    const agents = items.filter(
      ({ option }) => option.agent && !option.unavailable && !option.newChat,
    );
    const elsewhere = items.filter(
      ({ option }) => option.unavailable || option.newChat,
    );
    const others = items.filter(({ option }) => !option.agent);
    if (agents.length) groups.push({ name: "Agents", items: agents });
    if (others.length || !(agents.length + elsewhere.length))
      groups.push({
        name:
          shown.trigger.char === "@"
            ? `Files in ${mentions?.folder?.name ?? "this folder"}`
            : `${mentions?.harness ?? "Harness"} ${shown.trigger.char === "$" ? "skills" : "commands"}`,
        items: others,
      });
    if (elsewhere.length)
      groups.push({
        name: elsewhereRefused ? "Unavailable Agents" : "Agents in a new Chat",
        items: elsewhere,
      });
  }
  const empty =
    shown && shown.state !== "searching" && options.length === 0
      ? shown.state === "failed"
        ? (shown.error ?? "Couldn't search.")
        : shown.trigger.char === "@"
          ? query
            ? `No file or folder matches “${query}”.`
            : "This Chat’s folder has no files yet."
          : shown.trigger.char === "#"
            ? !query
              ? "Type part of a name to find it."
              : answered?.archivedProject
                ? archivedProjectHint(answered.archivedProject)
                : "No record matches that name or reference."
            : shown.trigger.char === "$"
              ? query
                ? `No skill matches “${query}”.`
                : "No skills are available in this folder."
              : `No ${mentions?.harness ?? "harness"} command matches “${query}”.`
      : "";

  // The layer behind the text draws record tokens as links.
  const segments: { text: string; token?: Token }[] = [];
  let at = 0;
  for (const token of tokens) {
    if (token.start < at || token.end > text.length) continue;
    segments.push({ text: text.slice(at, token.start) });
    segments.push({ text: text.slice(token.start, token.end), token });
    at = token.end;
  }
  segments.push({ text: text.slice(at) });

  return (
    <div className="chat-composer-field">
      {shown && (
        <div className="chat-menu" role="presentation">
          <ul id={listId} role="listbox" aria-label={groups[0]?.name ?? "Menu"}>
            {groups.map((group) => (
              <li key={group.name} role="presentation">
                <div className="chat-menu-group" aria-hidden="true">
                  {group.name}
                  {group.items.length > 0 && (
                    <span className="chat-menu-count">
                      {group.items.length}
                    </span>
                  )}
                </div>
                <ul role="group" aria-label={group.name}>
                  {group.items.map(({ option, index }) => (
                    <li
                      key={option.id}
                      id={optionId(index)}
                      role="option"
                      aria-selected={index === active}
                      aria-disabled={option.unavailable ? true : undefined}
                      className="chat-menu-option"
                      onMouseDown={(event) => {
                        // Keeps focus, and the caret, in the message box.
                        event.preventDefault();
                        pick(option);
                      }}
                      onMouseEnter={() => setActive(index)}
                    >
                      <OptionLabel option={option} />
                      {(option.unavailable || option.newChat) && (
                        <span className="chat-menu-detail">
                          {option.unavailable ?? "New Chat"}
                        </span>
                      )}
                      {(option.insert.kind === "command" ||
                        option.insert.kind === "skill") &&
                        option.group &&
                        !option.agent && (
                          <span className="chat-menu-detail">
                            {option.group}
                          </span>
                        )}
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
          {searchingMenu && waitingSearching && (
            <p className="chat-menu-note">Searching…</p>
          )}
          {empty && (
            <p
              className="chat-menu-note"
              role={shown.state === "failed" ? "alert" : undefined}
            >
              {empty}
            </p>
          )}
          {shown.trigger.char === "#" && (
            <p className="chat-menu-foot">Links when you send</p>
          )}
        </div>
      )}
      <div className="chat-composer-input">
        <div ref={mirror} className="chat-composer-mirror" aria-hidden="true">
          {/* The placeholder sizes the grid like draft text. Keep the textarea's
              native placeholder and accessible name in sync with this mirror. */}
          {!text ? (
            placeholder
          ) : (
            <>
              {segments.map((segment, index) =>
                segment.token?.kind === "record" ? (
                  <span key={index} className="chat-token">
                    {segment.text}
                  </span>
                ) : (
                  <span key={index}>{segment.text}</span>
                ),
              )}
              {"​"}
            </>
          )}
        </div>
        <textarea
          readOnly={readOnly}
          ref={(node) => {
            box.current = node;
            shareNode(inputRef, node);
          }}
          rows={1}
          aria-label={placeholder}
          placeholder={placeholder}
          value={text}
          autoFocus={autoFocus}
          {...(shown && {
            role: "combobox",
            "aria-expanded": true,
            "aria-controls": listId,
            "aria-autocomplete": "list" as const,
            ...(activeOption && {
              "aria-activedescendant": optionId(active),
            }),
          })}
          onChange={(event) =>
            changed(event.target.value, event.target.selectionStart)
          }
          onSelect={(event) => {
            const target = event.currentTarget;
            if (target.selectionStart !== target.selectionEnd) return;
            updateTrigger(target.value, target.selectionStart);
          }}
          onScroll={(event) => {
            if (mirror.current)
              mirror.current.scrollTop = event.currentTarget.scrollTop;
          }}
          onKeyDown={onKey}
        />
      </div>
      <div className="sr-only" aria-live="polite">
        {shown && shown.state === "ready"
          ? `${options.length} ${options.length === 1 ? "result" : "results"}`
          : announce}
      </div>
    </div>
  );
}
