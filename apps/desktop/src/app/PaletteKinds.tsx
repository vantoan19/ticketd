/** The palette's other kinds of result: Plans, Chats and Files, three rows each. */
import { useContext, useEffect, useState } from "react";
import { Spinner } from "@/components/ui/spinner";
import {
  CommandGroup,
  CommandItem,
  CommandMatch,
  CommandShortcut,
} from "@/components/ui/command";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { fileType } from "@/features/attachments/file-words";
import { formatSize } from "@/features/attachments/format-size";
import { needsYou } from "@/features/chats/model";
import { useChatRequests, useChatList } from "@/features/chats/chat-contexts";
import { PlanNavigation } from "@/features/documents/navigation";
import { attachments, type Attachment } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { PlanCounts } from "@/lib/api/plans";
import { compactAgo } from "@/lib/format";
import { plainText } from "@/lib/plain-text";
import { matchingPassage } from "./matching-passage";

const ROWS = 3;

/** The row's second line: the words around a match the name does not show. */
function Passage({
  name,
  body,
  query,
}: {
  name: string;
  body: string | null | undefined;
  query: string;
}) {
  if (!body || name.toLowerCase().includes(query.trim().toLowerCase()))
    return null;
  const passage = matchingPassage(plainText(body), query);
  return (
    passage && (
      <small className="ui-palette-passage">
        <CommandMatch text={passage} query={query} />
      </small>
    )
  );
}

const holds = (text: string | null | undefined, needle: string) =>
  !!text && plainText(text).toLowerCase().includes(needle);

export function PlanResults({
  plans,
  counts,
  query,
  run,
}: {
  plans: { id: string; name: string; archived: boolean; purpose?: string }[];
  counts: (id: string) => PlanCounts | null | undefined;
  query: string;
  run: (action: () => void) => void;
}) {
  const openPlan = useContext(PlanNavigation);
  const needle = query.trim().toLowerCase();
  const found = plans
    .filter(
      (plan) =>
        !plan.archived &&
        (holds(plan.name, needle) || holds(plan.purpose, needle)),
    )
    .slice(0, ROWS);
  if (found.length === 0) return null;
  return (
    <CommandGroup heading="Plans">
      {found.map((plan) => {
        const count = counts(plan.id);
        return (
          <CommandItem
            key={plan.id}
            value={`found-plan-${plan.id}`}
            onSelect={() => run(() => openPlan?.(plan.id))}
          >
            <DesktopIcon name="Layers" />
            <span className="min-w-0 flex-1 truncate">
              <CommandMatch text={plan.name} query={query} />
              <Passage name={plan.name} body={plan.purpose} query={query} />
            </span>
            {count && (
              <CommandShortcut>
                {count.done}/
                {count.todo + count.in_progress + count.in_review + count.done}
              </CommandShortcut>
            )}
          </CommandItem>
        );
      })}
    </CommandGroup>
  );
}

export function ChatResults({
  query,
  run,
}: {
  query: string;
  run: (action: () => void) => void;
}) {
  const chat = useChatRequests();
  const list = useChatList("active", true);
  const needle = query.trim().toLowerCase();
  const found = (list?.chats ?? [])
    .filter(
      (item) =>
        !item.sub_agent &&
        (holds(item.title, needle) || holds(item.preview, needle)),
    )
    .slice(0, ROWS);
  if (found.length === 0) return null;
  return (
    <CommandGroup heading="Chats">
      {found.map((item) => (
        <CommandItem
          key={item.id}
          value={`found-chat-${item.id}`}
          onSelect={() =>
            run(() =>
              chat.requestChat({
                kind: "open",
                chatId: item.id,
                retention: item.retention,
              }),
            )
          }
        >
          <DesktopIcon name="MessageSquare" />
          <span className="min-w-0 flex-1 truncate">
            <CommandMatch text={item.title} query={query} />
            <Passage name={item.title} body={item.preview} query={query} />
          </span>
          <CommandShortcut>
            {needsYou(item.status) ? (
              <span className="search-wait">
                <StatusDot tone="attention" />
                Waiting for you
              </span>
            ) : (
              compactAgo(item.updated_at)
            )}
          </CommandShortcut>
        </CommandItem>
      ))}
    </CommandGroup>
  );
}

export function FileResults({
  query,
  attempt,
  onFailure,
  openFile,
}: {
  query: string;
  /** Goes up when the person asks for the search again. */
  attempt: number;
  /** The palette shows a failed search beside its other failed lookups. */
  onFailure: (
    failed: { query: string; failure: FailureDescription } | null,
  ) => void;
  openFile: (file: Attachment) => void;
}) {
  const [found, setFound] = useState<{ query: string; files: Attachment[] }>();
  const [slow, setSlow] = useState("");
  useEffect(() => {
    let active = true;
    const search = window.setTimeout(() => {
      void attachments.searchFiles(query.trim(), "all", ROWS, "all").then(
        (result) => {
          if (!active) return;
          onFailure(null);
          setFound({
            query,
            files: result.names.map((row) => row.attachment).slice(0, ROWS),
          });
        },
        (reason: unknown) => {
          if (!active) return;
          onFailure({
            query,
            failure: describeFailure(reason, "search Files"),
          });
          setFound({ query, files: [] });
        },
      );
    }, 150);
    const wait = window.setTimeout(() => setSlow(query), 650);
    return () => {
      active = false;
      window.clearTimeout(search);
      window.clearTimeout(wait);
    };
  }, [query, attempt, onFailure]);
  const answered = found?.query === query;
  if (answered ? found.files.length === 0 : slow !== query) return null;
  return (
    <CommandGroup heading="Files">
      {answered ? (
        found.files.map((file) => (
          <CommandItem
            key={file.id}
            value={`found-file-${file.id}`}
            onSelect={() => openFile(file)}
          >
            <FileIcon family={fileType(file.original_filename).family} />
            <span className="min-w-0 flex-1 truncate">
              <CommandMatch text={file.display_name} query={query} />
            </span>
            {file.size_bytes != null && (
              <CommandShortcut>{formatSize(file.size_bytes)}</CommandShortcut>
            )}
          </CommandItem>
        ))
      ) : (
        <div className="search-slow" role="status">
          <Spinner size={16} aria-hidden="true" />
          Searching files…
        </div>
      )}
    </CommandGroup>
  );
}
