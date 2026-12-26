/**
 * Send to Chat: the person picks a destination and which discussions go along, and an
 * unsent draft opens in that Chat's composer. Nothing is sent, and the discussion stays
 * where it is.
 */
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Disclosure } from "@/components/ui/disclosure";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { useChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { NEW_CHAT } from "@/features/chats/quotes";
import { useChatRequests } from "@/features/chats/use-chats";
import { agentRequests } from "@/lib/api/agent-requests";
import {
  artifactFeedback,
  type ArtifactFeedback,
  type FeedbackSubject,
} from "@/lib/api/artifact-feedback";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  appendToDraft,
  draftText,
  referenceLabel,
  referenceSummary,
  UNAVAILABLE,
  versionName,
} from "./feedback-draft";
import "./send-to-chat.css";
import "../artifact-dialog.css";

type ChatChoice = { id: string; label: string };

export function SendToChatDialog({
  subject,
  originChatId,
  cover,
  onClose,
}: {
  subject: FeedbackSubject;
  /** The Chat the version on screen came from. */
  originChatId: string | null;
  /** The picture of an Artifact whose File can be shown; null for the others. */
  cover: (item: ArtifactFeedback) => ReactNode;
  onClose: () => void;
}) {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  const [items, setItems] = useState<ArtifactFeedback[]>([]);
  const [chats, setChats] = useState<ChatChoice[] | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [included, setIncluded] = useState<ReadonlySet<string>>(new Set());
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  // The subject is made anew by each render of its owner.
  const key = JSON.stringify(subject);
  const discussionId = "discussionId" in subject ? subject.discussionId : null;
  const destinationId = useId();
  const destinationField = useRef<HTMLButtonElement>(null);
  const messageId = useId();

  useEffect(() => {
    let current = true;
    Promise.all([
      client.listChats("active"),
      discussionId ? agentRequests.list(discussionId) : [],
    ]).then(
      ([all, asked]) => {
        if (!current) return;
        // The Chat this discussion is answered in, else the one the version came from.
        const own = asked.at(-1)?.chat_id ?? originChatId;
        const named = all.map((chat) => ({
          id: chat.id,
          label: chat.title || "Untitled Chat",
        }));
        const here = named.find((chat) => chat.id === own);
        setChats([
          ...(here ? [here] : []),
          { id: NEW_CHAT, label: "New Chat" },
          ...named
            .filter((chat) => chat.id !== own)
            .map((chat) => ({
              ...chat,
              label: `Other Chat · ${chat.label}`,
            })),
        ]);
      },
      (reason: unknown) => {
        if (current) setFailure(describeFailure(reason, "load your Chats"));
      },
    );
    return () => {
      current = false;
    };
  }, [client, discussionId, originChatId]);

  const destination = picked ?? chats?.[0]?.id ?? "";
  // Read again for each recipient: a File may have become unavailable since.
  useEffect(() => {
    let current = true;
    artifactFeedback(JSON.parse(key) as FeedbackSubject).then(
      (found) => {
        if (current) setItems(found);
      },
      (reason: unknown) => {
        if (current) setFailure(describeFailure(reason, "load the feedback"));
      },
    );
    return () => {
      current = false;
    };
  }, [key, destination]);

  const [chosen, ...related] = items;

  const open = async () => {
    setBusy(true);
    setFailure(null);
    try {
      const now = await artifactFeedback(subject);
      const selected = now.filter(
        (item) =>
          item.discussion_id === discussionId ||
          (item.discussion_id !== null && included.has(item.discussion_id)),
      );
      const chatId = destination;
      if (
        !appendToDraft(draftOf(client, chatId), draftText(message, selected))
      ) {
        throw new Error("That Chat's draft is being sent. Try again.");
      }
      onClose();
      requestChat(
        chatId === NEW_CHAT
          ? { kind: "new" }
          : { kind: "open", chatId, retention: "active" },
      );
    } catch (reason) {
      setFailure(describeFailure(reason, "open the draft", { readable: true }));
      setBusy(false);
    }
  };

  return (
    <DialogShell
      open
      onOpenChange={(next) => !next && onClose()}
      variant="centered"
      size="sm"
      initialFocus={destinationField}
      title="Send to Chat"
      primaryLabel="Open draft"
      // Loading or unreadable blocks the draft, never the way out.
      blockedReason={chosen && chats ? null : ""}
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => void open()}
    >
      <div className="send-to-chat artifact-modal">
        {chosen && (
          <div className="send-to-chat-subject">
            {chosen.available && cover(chosen)}
            <span>
              <b>{versionName(chosen)}</b>
              <span>
                {chosen.discussion_id === null
                  ? "Whole version"
                  : referenceSummary(chosen)}
              </span>
              {!chosen.available && chosen.locator && (
                <span>{UNAVAILABLE}</span>
              )}
            </span>
          </div>
        )}
        <div className="send-to-chat-field">
          <label htmlFor={destinationId}>Destination</label>
          <Select value={destination} onValueChange={setPicked}>
            <SelectTrigger ref={destinationField} id={destinationId}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {chats?.map((chat) => (
                <SelectItem key={chat.id} value={chat.id}>
                  {chat.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <Disclosure
          label={
            included.size
              ? `Include related feedback · ${included.size}`
              : "Include related feedback"
          }
        >
          <ul className="send-to-chat-related">
            {related.map((item) => {
              const id = item.discussion_id ?? "";
              return (
                <li key={id}>
                  <label>
                    <input
                      type="checkbox"
                      checked={included.has(id)}
                      onChange={() => {
                        const next = new Set(included);
                        if (!next.delete(id)) next.add(id);
                        setIncluded(next);
                      }}
                    />
                    <span>
                      {referenceLabel(item)}
                      {!item.available && ` · ${UNAVAILABLE}`}
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
        </Disclosure>
        <div className="send-to-chat-field">
          <label htmlFor={messageId}>Message</label>
          <Textarea
            id={messageId}
            value={message}
            onChange={(event) => setMessage(event.target.value)}
          />
        </div>
        <p>
          Only the selected references go into this draft.
          {(discussionId || included.size > 0) &&
            " The original discussion stays here."}
        </p>
      </div>
    </DialogShell>
  );
}
