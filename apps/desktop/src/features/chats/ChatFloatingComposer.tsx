import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from "react";
import { UserRound } from "@/lib/icons";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ContextCount } from "@/features/chats/ChatContext";
import { Composer } from "@/features/chats/Composer";
import type { ComposerContext } from "@/features/chats/recipient";
import type { ComposerMentions } from "@/features/chats/ComposerField";
import { ComposerControls } from "@/features/chats/ComposerControls";
import { ComposerQuotes } from "@/features/chats/ComposerQuote";
import { liveTasks } from "@/features/chats/background-tasks";
import {
  ChatError,
  useChatClient,
  type ChatSnapshot,
  type LinkRef,
} from "@/features/chats/client";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import type { useChatHandover } from "@/features/chats/handover/use-chat-handover";
import { shownOf, useCodexCommands } from "@/features/chats/composer-settings";
import { codexSkillSearch } from "@/features/chats/composer-skills";
import { draftOf, type SaveResult } from "@/features/chats/drafts";
import { chatFailure, type ChatFailureNotice } from "@/features/chats/failure";
import {
  effectiveChat,
  composerControls,
  composerPlaceholder,
  isLive,
  steerableQueued,
  stopWords,
  turnRuns,
} from "@/features/chats/model";
import {
  clearQuotes,
  isComment,
  quoteLinks,
  quotedMessage,
  requireCurrentCommentDraft,
  useQuotes,
} from "@/features/chats/quotes";
import { LineCommentSendError } from "./comment-anchors";
import { prepareCommentSend } from "./prepare-comment-send";
import { lastAsk, lastUserMessageText } from "@/features/chats/reports";

export type InspectorComposerBridge = {
  onSend: (
    text: string,
    links: LinkRef[],
    attachments?: ChatAttachmentInput[],
    recipient?: string,
    excluded?: string[],
  ) => Promise<SaveResult>;
  onQueue: (
    text: string,
    links: LinkRef[],
    attachments?: ChatAttachmentInput[],
    recipient?: string,
    excluded?: string[],
  ) => Promise<SaveResult>;
  onStop?: (() => Promise<void> | void) | undefined;
  onChangeSetting: (
    setting: "model" | "effort" | "permission",
    value: string,
  ) => Promise<void> | void;
  /** The saved Agents and context list of the composer this one stands in for. */
  agents?: Pick<ComposerMentions, "agents" | "elsewhere">;
  context?: ComposerContext | undefined;
  answering: boolean;
  answeringQuestion?: string | undefined;
  questionPending?: boolean | undefined;
  denied: boolean;
  stopping: boolean;
  accountNotice: ReactNode;
  /** Set while the next message hands the Chat over, or one waits to. */
  handoff?:
    | Pick<
        ReturnType<typeof useChatHandover>,
        | "addressed"
        | "controls"
        | "destinationName"
        | "line"
        | "onSetting"
        | "placeholder"
        | "shownChat"
        | "waitingStatus"
      >
    | undefined;
};

export type InspectorComposerBridgeStore = {
  inputRef: RefObject<HTMLTextAreaElement | null>;
  subscribe: (listener: () => void) => () => void;
  snapshot: () => InspectorComposerBridge | null;
};

const noopSubscribe = () => () => {};
const nullSnapshot = (): InspectorComposerBridge | null => null;

/**
 * Floating Main-Chat composer shown inside a maximized Artifact inspector.
 * Reads live `answering`/stop/setting state from the main Conversation bridge
 * and surfaces action errors locally when the center pane is inert.
 */
export function FloatingComposerPill({
  snapshot,
  bridgeStore,
  shortcutActive = true,
}: {
  snapshot: ChatSnapshot;
  bridgeStore?: InspectorComposerBridgeStore | undefined;
  shortcutActive?: boolean | undefined;
}) {
  const client = useChatClient();
  const { items } = snapshot;
  // The same effective Turn state the inline composer uses: a saved message
  // still sending means the Turn is starting, so Enter queues in both layouts.
  const chat = useMemo(
    () => effectiveChat(snapshot.chat, items),
    [snapshot.chat, items],
  );
  const bridge = useSyncExternalStore(
    bridgeStore?.subscribe ?? noopSubscribe,
    bridgeStore?.snapshot ?? nullSnapshot,
  );
  const localInput = useRef<HTMLTextAreaElement>(null);
  const inputRef = bridgeStore?.inputRef ?? localInput;
  const retryRef = useRef<(() => void) | null>(null);
  const [localFailure, setLocalFailure] = useState<ChatFailureNotice | null>(
    null,
  );

  const draft = draftOf(client, chat.id);
  const {
    quotes,
    remove: removeQuote,
    editComment,
    removePicture,
  } = useQuotes(chat.id, true);
  const hasPictureComments = quotes.some((quote) => quote.picture);
  const quoteCount = useRef(quotes.length);
  useEffect(() => {
    if (quotes.length > quoteCount.current) inputRef.current?.focus();
    quoteCount.current = quotes.length;
  }, [inputRef, quotes.length]);
  const { items: draftFiles } = useSyncExternalStore(
    draft.subscribe,
    draft.snapshot,
  );
  const hasImages =
    hasPictureComments ||
    draftFiles.some(
      (file) =>
        file.state === "ready" &&
        file.content.dataUrl.startsWith("data:image/"),
    );
  const codex = chat.harness.id === "codex";
  const permission = chat.settings?.permission;
  const { commands, openers } = useCodexCommands(
    codex,
    Boolean(permission?.changeable && shownOf(permission)),
  );
  const fallbackMentions = useMemo<ComposerMentions>(
    () => ({
      records: (query) => client.searchRecords(query),
      linked: chat.links,
      ...(!chat.folder.missing && {
        folder: {
          name: chat.folder.name,
          files: (query: string) => client.folderFiles(chat.folder.path, query),
        },
      }),
      commands: chat.commands.length ? chat.commands : commands,
      ...(codex &&
        !chat.folder.missing && {
          skills: codexSkillSearch(
            client,
            chat.folder.path,
            chat.codex_account?.id,
          ),
        }),
      harness: chat.harness.id,
    }),
    [
      chat.codex_account?.id,
      chat.commands,
      chat.folder,
      chat.harness.id,
      chat.links,
      client,
      commands,
      codex,
    ],
  );

  const runWithFailure = useCallback(
    async <T,>(
      name: string,
      action: () => Promise<T>,
      retry?: () => void,
    ): Promise<T> => {
      try {
        const result = await action();
        setLocalFailure(null);
        return result;
      } catch (reason: unknown) {
        setLocalFailure(
          chatFailure(reason, name, retry, {
            readable:
              reason instanceof LineCommentSendError ||
              (reason instanceof ChatError &&
                reason.code === "comment_changed"),
          }),
        );
        throw reason;
      }
    },
    [],
  );

  const submitDirect = useCallback(
    async (
      action: "send" | "queue",
      text: string,
      linksToSend: LinkRef[],
      attachmentsToSend?: ChatAttachmentInput[],
      recipient?: string,
    ): Promise<SaveResult> => {
      const submittedRecipient = draft.snapshot().recipient?.id;
      const { attachments, verifiedRecipient, commentGuard } = quotes.some(
        isComment,
      )
        ? await prepareCommentSend(
            client,
            chat.id,
            quotes,
            action,
            recipient,
            attachmentsToSend,
          )
        : {
            attachments: attachmentsToSend,
            verifiedRecipient: recipient,
            commentGuard: undefined,
          };
      if (!draft.belongsToWorkspace()) return "keep_draft";
      requireCurrentCommentDraft(
        chat.id,
        quotes,
        draft.snapshot().recipient?.id === submittedRecipient,
      );
      const outgoingText = quotedMessage(quotes, text);
      const outgoingLinks = [...linksToSend, ...quoteLinks(quotes)];
      if (commentGuard) {
        await client[action](
          chat.id,
          outgoingText,
          outgoingLinks,
          attachments,
          undefined,
          verifiedRecipient,
          undefined,
          undefined,
          commentGuard,
        );
      } else if (verifiedRecipient) {
        await client[action](
          chat.id,
          outgoingText,
          outgoingLinks,
          attachments,
          undefined,
          verifiedRecipient,
        );
      } else if (attachments) {
        await client[action](chat.id, outgoingText, outgoingLinks, attachments);
      } else {
        await client[action](chat.id, outgoingText, outgoingLinks);
      }
      if (draft.belongsToWorkspace()) clearQuotes(chat.id, quotes);
      return undefined;
    },
    [chat.id, client, draft, quotes],
  );

  const answering = bridge?.answering ?? false;
  const answeringQuestion = bridge?.answeringQuestion;
  const questionPending = bridge?.questionPending ?? false;
  const denied = bridge?.denied ?? false;
  const stopping = bridge?.stopping ?? chat.stopping;
  const handoff = bridge?.handoff;
  const handoffForInput = answeringQuestion ? undefined : handoff;
  const recalledMessage = lastUserMessageText(items);
  const showStop =
    Boolean(bridge?.onStop) ||
    (!bridge &&
      (isLive(chat) || chat.can_retry_stop || liveTasks(chat).length > 0));

  const handleStop = () => {
    void runWithFailure(
      "stop the turn",
      () =>
        bridge?.onStop
          ? Promise.resolve(bridge.onStop())
          : client.stop(chat.id),
      () => handleStop(),
    ).catch(() => {});
  };

  const handleChangeSetting = (
    setting: "model" | "effort" | "permission",
    value: string,
  ) => {
    void runWithFailure(
      "change the setting",
      () =>
        bridge
          ? Promise.resolve(bridge.onChangeSetting(setting, value))
          : client.changeSetting(chat.id, setting, value).then(() => undefined),
      () => handleChangeSetting(setting, value),
    ).catch(() => {});
  };

  return (
    <div className="floating-composer-pill">
      {bridge?.accountNotice}
      {localFailure && (
        <div className="floating-composer-error">
          <FailureAlert
            size="compact"
            failure={localFailure.failure}
            {...(localFailure.retry && { onRetry: localFailure.retry })}
          />
        </div>
      )}
      <Composer
        retryRef={retryRef}
        key={`${chat.id}:floating`}
        inputRef={inputRef}
        placeholder={
          handoffForInput?.placeholder ??
          composerPlaceholder(chat, answering, denied, hasImages)
        }
        draft={draft}
        hasLineComments={quotes.some(isComment)}
        hasQuotes={quotes.length > 0}
        pictureComments={hasPictureComments}
        {...((quotes.length > 0 || handoff?.line || handoff?.waitingStatus) && {
          above: (
            <>
              {quotes.length > 0 && (
                <ComposerQuotes
                  quotes={quotes}
                  chatId={chat.id}
                  onRemove={removeQuote}
                  onEditComment={editComment}
                  onRemovePicture={removePicture}
                />
              )}
              {handoff?.line}
              {handoff?.waitingStatus && (
                <p className="chat-fine py-1" role="status">
                  {handoff.waitingStatus}
                </p>
              )}
            </>
          ),
        })}
        addressed={handoffForInput?.addressed}
        {...(answeringQuestion !== undefined && { answeringQuestion })}
        mentions={{ ...fallbackMentions, ...bridge?.agents }}
        context={bridge?.context}
        controls={(text, currentAttachments) => {
          const next =
            handoffForInput?.controls(text, currentAttachments) ??
            composerControls(
              chat,
              text,
              answering,
              currentAttachments,
              hasImages,
            );
          if (bridge?.accountNotice)
            return { ...next, enabled: false, queues: false, steers: false };
          return answering && questionPending
            ? { ...next, enabled: false }
            : next;
        }}
        onSend={(text, linksToSend, attachmentsToSend, ...addressed) =>
          runWithFailure(
            answering ? "send your answer" : "send the message",
            () =>
              bridge
                ? bridge.onSend(
                    text,
                    linksToSend,
                    attachmentsToSend,
                    ...addressed,
                  )
                : submitDirect(
                    "send",
                    text,
                    linksToSend,
                    attachmentsToSend,
                    addressed[0],
                  ),
            () => retryRef.current?.(),
          )
        }
        onQueue={(text, linksToSend, attachmentsToSend, ...addressed) =>
          runWithFailure(
            "queue the message",
            () =>
              bridge
                ? bridge.onQueue(
                    text,
                    linksToSend,
                    attachmentsToSend,
                    ...addressed,
                  )
                : submitDirect(
                    "queue",
                    text,
                    linksToSend,
                    attachmentsToSend,
                    addressed[0],
                  ),
            () => retryRef.current?.(),
          )
        }
        onSteerHead={() => {
          const head = steerableQueued(chat);
          if (bridge?.accountNotice || handoff || !head || !turnRuns(chat))
            return;
          void runWithFailure("send the queued message", () =>
            client.sendQueuedNow(chat.id, head.id),
          ).catch(() => {});
        }}
        {...(!answering &&
          draftFiles.length === 0 &&
          recalledMessage !== undefined && {
            onArrowUpFromEmpty: () => draft.setText(recalledMessage, []),
          })}
        {...(showStop && { onStop: handleStop })}
        stopLabel={stopWords(chat)}
        stopKey={false}
        stopping={stopping}
        leading={
          <ComposerControls
            agentName={handoffForInput?.destinationName}
            chat={handoffForInput?.shownChat ?? chat}
            inputRef={inputRef}
            openers={openers}
            shortcutActive={shortcutActive}
            onChange={
              handoffForInput?.shownChat
                ? (setting, value) =>
                    handoffForInput.onSetting({ [setting]: value })
                : handleChangeSetting
            }
          />
        }
        {...(chat.context && {
          beforeStop: (
            <ContextCount
              chat={chat}
              context={chat.context}
              asOf={lastAsk(items)}
              returnTo={inputRef}
            />
          ),
        })}
      />
      {codex && chat.codex_account?.name && (
        <span
          className="chat-fine inline-flex min-w-0 items-center gap-2 px-1"
          data-chat-account=""
        >
          <UserRound size={14} aria-hidden className="shrink-0" />
          <span className="wrap-anywhere">
            Account: {chat.codex_account.name}
          </span>
        </span>
      )}
    </div>
  );
}
