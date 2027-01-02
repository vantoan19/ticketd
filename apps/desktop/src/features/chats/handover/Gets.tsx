/** Opened only by who wants to know: what goes along, and what stays in reach. */
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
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
import { AccessDetails } from "@/features/chats/handover/AccessDetails";
import { RecordIcon } from "@/features/chats/handover/RecordIcon";
import { formatTime } from "@/lib/format";
import "./handover.css";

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
  const body = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const panel = body.current?.closest<HTMLElement>(".takes-over-gets");
    const first = body.current?.firstElementChild;
    if (!open || !panel || !(first instanceof HTMLTextAreaElement)) return;
    // Keep the disclosure in view when possible. Reveal only as much of the
    // body as it takes to read the first line instead of jumping to its end.
    const style = getComputedStyle(first);
    const line = parseFloat(style.lineHeight);
    const inset =
      parseFloat(style.paddingTop) + parseFloat(style.borderTopWidth);
    const bounds = first.getBoundingClientRect();
    const firstLineBottom =
      bounds.top +
      Math.min(
        bounds.height,
        inset + (Number.isFinite(line) ? line : bounds.height),
      );
    const panelTop = panel.getBoundingClientRect().top + panel.clientTop;
    const panelBottom = panelTop + panel.clientHeight;
    if (bounds.top < panelTop) panel.scrollTop += bounds.top - panelTop;
    else if (firstLineBottom > panelBottom)
      panel.scrollTop += firstLineBottom - panelBottom;
  }, [open]);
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
        <div className="handover-excerpt-body" id={id} ref={body}>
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
  const empty = kept && typed !== undefined && !typed.trim();
  const problemId = useId();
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
        aria-invalid={empty || undefined}
        aria-describedby={empty ? problemId : undefined}
        value={text}
        disabled={!kept || !editable}
        onChange={(event) =>
          onEdit({ action: "text", id, text: event.target.value })
        }
      />
      {empty && (
        <p id={problemId} className="handover-records-note" role="status">
          Remove the excerpt instead of emptying it.
        </p>
      )}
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

function SentWith({
  chat,
  preview,
  editingOnly,
  pick,
  onKeep,
  onEdit,
  onShow,
}: {
  chat: ChatState;
  preview: HandoverPreview;
  editingOnly: boolean;
  pick: HandoverPick;
  onKeep: (sectionId: string, kept: boolean) => void;
  onEdit: (change: BriefEdit) => void;
  onShow: ShowSource;
}) {
  const [adding, setAdding] = useState(false);
  const heading = useId();
  const removed = preview.left_out.filter((one) => one.why === "removed");
  const left = editingOnly
    ? []
    : preview.left_out.filter((one) => one.why !== "removed");
  const typed = new Map(
    pick.edits.flatMap((edit) =>
      edit.action === "text" ? [[edit.id, edit.text] as const] : [],
    ),
  );
  // An unticked excerpt stays where it was, struck through.
  const [order, setOrder] = useState<readonly string[]>([]);
  const chatSections = [
    ...preview.sections.filter((one) => one.group === "chat"),
    ...removed.map((one) => one.section),
  ];
  const fresh = chatSections.filter((one) => !order.includes(one.id));
  if (fresh.length) setOrder([...order, ...fresh.map((one) => one.id)]);
  const excerpts = chatSections
    .filter((one) => !editingOnly || typed.has(one.id))
    .sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
  const sent = editingOnly
    ? []
    : preview.sections.filter((one) => one.group === "record");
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
        icon: (
          <RecordIcon kind={record.kind} id={record.id} links={chat.links} />
        ),
      });
    else others.push(section);
  }
  const always = editingOnly
    ? []
    : preview.sections.filter((one) => one.group === "always");
  return (
    <section className="handover-part" aria-labelledby={heading}>
      <h4 id={heading}>Sent with your message</h4>
      <ul className="handover-excerpts">
        {excerpts.map((section) => (
          <Excerpt
            key={section.id}
            section={section}
            kept={!removed.some((one) => one.section.id === section.id)}
            typed={typed.get(section.id)}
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
      {!editingOnly && preview.over > 0 && (
        <p className="handover-over" role="status">
          {preview.over.toLocaleString("en-US")} characters too long. Remove or
          shorten something. Your message is never cut.
        </p>
      )}
      {!editingOnly && (left.length > 0 || preview.more_left_out) && (
        <div className="handover-left-out">
          {left.length > 0 && (
            <button
              type="button"
              aria-expanded={adding}
              onClick={() => setAdding(!adding)}
            >
              {preview.more_left_out
                ? "Earlier messages are left out"
                : left.length === 1
                  ? "1 earlier message is left out"
                  : `${left.length} earlier messages are left out`}
              <DesktopIcon name="ChevronDown" size={14} />
            </button>
          )}
          {preview.more_left_out && (adding || left.length === 0) && (
            <p className="handover-records-note">
              Some older messages aren’t listed.
            </p>
          )}
          {adding && left.length > 0 && (
            <ul>
              {left.map(({ section, why }) => {
                const words = section.body || section.title;
                return (
                  <li key={section.id}>
                    <span className="handover-excerpt-text">{words}</span>
                    <span className="handover-excerpt-source">
                      {sourceWords(section)}
                    </span>
                    {why !== "not_copied" && why !== "gone" && (
                      <Button
                        type="button"
                        variant="ghost"
                        size="quiet"
                        aria-label={`Add “${words}”`}
                        onClick={() =>
                          onEdit({ action: "include", id: section.id })
                        }
                      >
                        Add
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </section>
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
  const branch = chat.folder.branch;
  return (
    <AccessDetails
      access={preview.access}
      heading={`${name} can also open`}
      links={chat.links}
      branch={branch?.kind === "branch" ? (branch.name ?? "") : ""}
      changed={git ? git.dirty_count + git.staged_count : 0}
    />
  );
}

export function Gets({
  chat,
  name,
  preview,
  refreshing,
  problem,
  emptyExcerpt,
  onReviewAccount,
  pick,
  onKeep,
  onEdit,
  onShow,
}: {
  chat: ChatState;
  /** Who gets it. */
  name: string;
  preview: HandoverPreview | undefined;
  refreshing: boolean;
  problem: string | undefined;
  emptyExcerpt: boolean;
  onReviewAccount?: () => void;
  pick: HandoverPick;
  onKeep: (sectionId: string, kept: boolean) => void;
  onEdit: (change: BriefEdit) => void;
  onShow: ShowSource;
}) {
  const editingOnly = refreshing || Boolean(problem) || emptyExcerpt;
  const over = !editingOnly && Boolean(preview?.over);
  const account = pick.accountReview?.label ?? preview?.to.account;
  const review = !editingOnly ? onReviewAccount : undefined;
  const hasEdits = pick.edits.some((edit) => edit.action === "text");
  const out =
    pick.leftOut.length +
    pick.edits.filter((each) => each.action === "remove").length;
  return (
    <Popover
      onOpenChange={(open) => {
        if (open) review?.();
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          data-handover-preview=""
          variant={review || over ? "secondary" : "ghost"}
          size={review || over ? "compact" : "quiet"}
        >
          <span className="min-w-0 wrap-anywhere text-balance whitespace-normal text-start">
            {review
              ? "Review account"
              : over
                ? "Shorten"
                : out > 0
                  ? `${out} left out`
                  : `What ${name} gets`}
          </span>
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        side="top"
        variant="form-footer"
        className="w-170"
        aria-label={`What ${name} gets`}
      >
        <div className="takes-over-gets">
          {(refreshing || (problem && !emptyExcerpt)) && (
            <p role="status">{refreshing ? "Refreshing preview…" : problem}</p>
          )}
          {!editingOnly && account && (
            <p className="handover-records-note wrap-anywhere">
              Account: {account}
            </p>
          )}
          {preview && (!editingOnly || hasEdits) && (
            <SentWith
              chat={chat}
              preview={preview}
              editingOnly={editingOnly}
              pick={pick}
              onKeep={onKeep}
              onEdit={onEdit}
              onShow={onShow}
            />
          )}
          {preview && !editingOnly && (
            <StillOpen chat={chat} name={name} preview={preview} />
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
