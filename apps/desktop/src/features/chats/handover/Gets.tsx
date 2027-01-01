/** Opened only by who wants to know: what goes along, and what stays in reach. */
import { useEffect, useId, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Textarea } from "@/components/ui/textarea";
import {
  useChatClient,
  type ChatState,
  type ChatGitStatus,
} from "@/features/chats/client";
import type {
  BriefEdit,
  HandoverPreview,
  HandoverPreviewSection,
} from "@/features/chats/handover/commands";
import type { HandoverPick } from "@/features/chats/handover/use-handover";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { formatTime } from "@/lib/format";
import "./handover.css";

const ACCESS = {
  allow: "Allow",
  ask: "Ask",
  block: "Block",
  mixed: "Mixed",
  unknown: "Unknown",
} as const;

const RECORD_ICON = {
  project: "Folder",
  ticket: "Ticket",
  plan: "Layers",
  document: "FileText",
} as const;

export type ShowSource = (
  source: NonNullable<HandoverPreviewSection["source"]>,
) => void;

/** Who said it and when; what a run left behind says when it was recorded. */
function sourceWords({ kind, author, at }: HandoverPreviewSection) {
  const time = at ? formatTime(new Date(at)) : "";
  if (!time) return author ?? "";
  if (kind === "result" || kind === "effect") return `Recorded ${time}`;
  return `${author ?? "You"}, ${time}`;
}

/** A row that opens to what it names. */
function FoldRow({
  check,
  label,
  text,
  source,
  off,
  children,
}: {
  check?: ReactNode;
  label: ReactNode;
  text: string;
  source?: string | undefined;
  off?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <li
      className="handover-excerpt"
      data-off={off ? "" : undefined}
      data-open={open ? "" : undefined}
    >
      {check ?? <span />}
      <button
        type="button"
        className="handover-excerpt-line"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
      >
        <span className="handover-excerpt-label">{label}</span>
        <span className="handover-excerpt-text">{!open && text}</span>
        <span className="handover-excerpt-source">{source}</span>
        <DesktopIcon name="ChevronDown" size={14} />
      </button>
      {open && (
        <div className="handover-excerpt-body" id={id}>
          {children}
        </div>
      )}
    </li>
  );
}

function Excerpt({
  section,
  kept,
  typed,
  onEdit,
  onShow,
}: {
  section: HandoverPreviewSection;
  kept: boolean;
  /** What the person wrote over it, ahead of the next preview. */
  typed: string | undefined;
  onEdit: (change: BriefEdit) => void;
  onShow: ShowSource;
}) {
  const { id, title, removable, editable, source } = section;
  const text = typed ?? section.body;
  const edited = typed !== undefined || section.changed;
  return (
    <FoldRow
      off={!kept}
      check={
        <input
          type="checkbox"
          checked={kept}
          disabled={!removable}
          aria-label={`Send: ${title}`}
          onChange={(event) =>
            onEdit({ action: event.target.checked ? "include" : "remove", id })
          }
        />
      }
      label={
        <>
          {section.caution && <DesktopIcon name="TriangleAlert" size={14} />}
          {title}
        </>
      }
      text={text}
      source={edited ? "Edited by you" : sourceWords(section)}
    >
      <Textarea
        aria-label={title}
        value={text}
        disabled={!kept || !editable}
        onChange={(event) =>
          onEdit({ action: "text", id, text: event.target.value })
        }
      />
      {(source || edited) && (
        <div className="handover-excerpt-links">
          {source && (
            <Button
              type="button"
              variant="ghost"
              size="quiet"
              onClick={() => onShow(source)}
            >
              Show in Chat
            </Button>
          )}
          {edited && (
            <Button
              type="button"
              variant="ghost"
              size="quiet"
              onClick={() => onEdit({ action: "undo", id })}
            >
              Undo my edit
            </Button>
          )}
        </div>
      )}
    </FoldRow>
  );
}

interface Named {
  /** The section's ID. */
  id: string;
  name: string;
  title?: string | undefined;
  icon: ReactNode;
}

function Records({
  records,
  leftOut,
  onKeep,
}: {
  records: Named[];
  leftOut: readonly string[];
  onKeep: (id: string, kept: boolean) => void;
}) {
  const kept = records.filter((record) => !leftOut.includes(record.id));
  const all = kept.length === records.length;
  return (
    <FoldRow
      check={
        <input
          type="checkbox"
          ref={(box) => {
            if (box) box.indeterminate = kept.length > 0 && !all;
          }}
          checked={all}
          aria-label="Send: Linked records"
          onChange={() => {
            for (const record of records) onKeep(record.id, !all);
          }}
        />
      }
      label="Linked records"
      text={kept.map((record) => record.name).join(", ") || "None"}
      source={all ? undefined : `${kept.length} of ${records.length}`}
    >
      <ul className="handover-records">
        {records.map((record) => (
          <li key={record.id}>
            <label>
              <input
                type="checkbox"
                checked={!leftOut.includes(record.id)}
                aria-label={`Send: ${record.name}`}
                onChange={(event) => onKeep(record.id, event.target.checked)}
              />
              {record.icon}
              <span>{record.name}</span>
              {record.title && <small>{record.title}</small>}
            </label>
          </li>
        ))}
      </ul>
      {!all && (
        <p className="handover-records-note">
          Leaving one out doesn’t unlink it.
        </p>
      )}
    </FoldRow>
  );
}

/** A record as the Chat knows it: a ticket keeps its status mark. */
function recordIcon(
  kind: keyof typeof RECORD_ICON,
  id: string,
  links: ChatState["links"],
) {
  const link = links.find((each) => each.id === id);
  return link?.kind === "ticket" ? (
    <StatusIcon
      status={link.status}
      own={link.project_status}
      size={14}
      decorative
    />
  ) : (
    <DesktopIcon name={RECORD_ICON[kind]} size={14} />
  );
}

function SentWith({
  chat,
  preview,
  pick,
  onKeep,
  onEdit,
  onShow,
}: {
  chat: ChatState;
  preview: HandoverPreview;
  pick: HandoverPick;
  onKeep: (sectionId: string, kept: boolean) => void;
  onEdit: (change: BriefEdit) => void;
  onShow: ShowSource;
}) {
  const [adding, setAdding] = useState(false);
  const heading = useId();
  const removed = preview.left_out.filter((one) => one.why === "removed");
  const left = preview.left_out.filter((one) => one.why !== "removed");
  // An unticked excerpt stays where it was, struck through.
  const [order, setOrder] = useState<readonly string[]>([]);
  const chatSections = [
    ...preview.sections.filter((one) => one.group === "chat"),
    ...removed.map((one) => one.section),
  ];
  const fresh = chatSections.filter((one) => !order.includes(one.id));
  if (fresh.length) setOrder([...order, ...fresh.map((one) => one.id)]);
  const excerpts = [...chatSections].sort(
    (a, b) => order.indexOf(a.id) - order.indexOf(b.id),
  );
  const sent = preview.sections.filter((one) => one.group === "record");
  const known = preview.access.records ?? [];
  const records: Named[] = [];
  const others: HandoverPreviewSection[] = [];
  for (const section of sent) {
    const record = known.find((each) => section.id.includes(each.id));
    if (record)
      records.push({
        id: section.id,
        name: record.reference ?? record.title,
        title: record.reference ? record.title : undefined,
        icon: recordIcon(record.kind, record.id, chat.links),
      });
    else others.push(section);
  }
  const always = preview.sections.filter((one) => one.group === "always");
  return (
    <section className="handover-part" aria-labelledby={heading}>
      <h4 id={heading}>Sent with your message</h4>
      <ul className="handover-excerpts">
        {excerpts.map((section) => (
          <Excerpt
            key={section.id}
            section={section}
            kept={!removed.some((one) => one.section.id === section.id)}
            typed={
              pick.edits.flatMap((each) =>
                each.action === "text" && each.id === section.id
                  ? [each.text]
                  : [],
              )[0]
            }
            onEdit={onEdit}
            onShow={onShow}
          />
        ))}
        {records.length > 0 && (
          <Records records={records} leftOut={pick.leftOut} onKeep={onKeep} />
        )}
        {others.map((section) => (
          <FoldRow
            key={section.id}
            off={pick.leftOut.includes(section.id)}
            check={
              <input
                type="checkbox"
                checked={!pick.leftOut.includes(section.id)}
                disabled={!section.removable}
                aria-label={`Send: ${section.title}`}
                onChange={(event) => onKeep(section.id, event.target.checked)}
              />
            }
            label={section.title}
            text={section.body}
          >
            <p className="handover-records-note">{section.body}</p>
          </FoldRow>
        ))}
        {always.length > 0 && (
          <FoldRow
            label="Always sent"
            text={always.map((part) => part.title).join(", ")}
          >
            <dl className="handover-always">
              {always.map((part) => (
                <div key={part.id}>
                  <dt>{part.title}</dt>
                  <dd>{part.body}</dd>
                </div>
              ))}
            </dl>
          </FoldRow>
        )}
      </ul>
      {preview.over > 0 && (
        <p className="handover-over" role="status">
          {preview.over.toLocaleString("en-US")} characters too long. Remove or
          shorten something. Your message is never cut.
        </p>
      )}
      {left.length > 0 && (
        <div className="handover-left-out">
          <button
            type="button"
            aria-expanded={adding}
            onClick={() => setAdding(!adding)}
          >
            {left.length === 1
              ? "1 earlier message is left out"
              : `${left.length} earlier messages are left out`}
            <DesktopIcon name="ChevronDown" size={14} />
          </button>
          {adding && (
            <ul>
              {left.map(({ section }) => (
                <li key={section.id}>
                  <span className="handover-excerpt-text">{section.body}</span>
                  <span className="handover-excerpt-source">
                    {sourceWords(section)}
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="quiet"
                    aria-label={`Add “${section.body}”`}
                    onClick={() =>
                      onEdit({ action: "include", id: section.id })
                    }
                  >
                    Add
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}

/** What the next one decides for itself: one choice for a service, or several. */
function choiceWords(
  choices: Record<string, "allow" | "ask" | "block" | "mixed" | null>,
) {
  const said = [...new Set(Object.values(choices).filter(Boolean))];
  return ACCESS[
    said.length === 1 ? said[0]! : said.length ? "mixed" : "unknown"
  ];
}

function Item({
  icon,
  name,
  detail,
  access,
}: {
  icon: ReactNode;
  name: string;
  detail?: string | undefined;
  access?: string | undefined;
}) {
  return (
    <li>
      {icon}
      <span className="handover-reach-name">{name}</span>
      {detail && <small>{detail}</small>}
      {access && <small>{access}</small>}
    </li>
  );
}

function StillOpen({
  chat,
  name,
  preview,
}: {
  chat: ChatState;
  name: string;
  preview: HandoverPreview;
}) {
  const client = useChatClient();
  const heading = useId();
  const { folder, records, terminals, services } = preview.access;
  const [git, setGit] = useState<ChatGitStatus>();
  useEffect(() => {
    let current = true;
    void client.gitStatus(chat.id).then(
      (status) => {
        if (current) setGit(status);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [client, chat.id]);
  const branch =
    folder?.worktree?.branch ??
    (chat.folder?.branch?.kind === "branch" ? chat.folder.branch.name : "");
  const changed = git ? git.dirty_count + git.staged_count : 0;
  return (
    <section className="handover-part" aria-labelledby={heading}>
      <h4 id={heading}>{name} can also open</h4>
      <ul className="handover-reach">
        {folder && (
          <Item
            icon={<DesktopIcon name="Folder" size={14} />}
            name={folder.path.split(/[\\/]/).filter(Boolean).at(-1) ?? ""}
            detail={[
              branch,
              changed &&
                `${changed} ${changed === 1 ? "file" : "files"} changed`,
            ]
              .filter(Boolean)
              .join(", ")}
          />
        )}
        {records?.map((record) => (
          <Item
            key={record.id}
            icon={recordIcon(record.kind, record.id, chat.links)}
            name={record.reference ?? record.title}
          />
        ))}
        {terminals?.map((terminal) => (
          <Item
            key={terminal.id}
            icon={<DesktopIcon name="SquareTerminal" size={14} />}
            name={terminal.title || terminal.shell_name}
          />
        ))}
        {services?.map((service) => (
          <Item
            key={service.connector}
            icon={<DesktopIcon name="Plug" size={14} />}
            name={service.name}
            access={choiceWords(service.choices)}
          />
        ))}
      </ul>
    </section>
  );
}

export function Gets({
  chat,
  name,
  preview,
  pick,
  onKeep,
  onEdit,
  onShow,
}: {
  chat: ChatState;
  /** Who gets it. */
  name: string;
  preview: HandoverPreview | undefined;
  pick: HandoverPick;
  onKeep: (sectionId: string, kept: boolean) => void;
  onEdit: (change: BriefEdit) => void;
  onShow: ShowSource;
}) {
  const over = Boolean(preview?.over);
  const out =
    pick.leftOut.length +
    pick.edits.filter((each) => each.action === "remove").length;
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant={over ? "secondary" : "ghost"}
          size={over ? "compact" : "quiet"}
        >
          {over ? "Shorten" : out > 0 ? `${out} left out` : `What ${name} gets`}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        side="top"
        variant="form-footer"
        className="w-auto"
        aria-label={`What ${name} gets`}
      >
        <div className="takes-over-gets">
          {preview && (
            <>
              <SentWith
                chat={chat}
                preview={preview}
                pick={pick}
                onKeep={onKeep}
                onEdit={onEdit}
                onShow={onShow}
              />
              <StillOpen chat={chat} name={name} preview={preview} />
            </>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
