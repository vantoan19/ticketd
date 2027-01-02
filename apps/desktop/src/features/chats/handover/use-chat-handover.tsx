/** Everything an open Chat shows and does while its next message changes hands. */
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ChatFolderChoices } from "@/features/chats/ChatFolderChoices";
import {
  ChatError,
  useChatClient,
  type ChatState,
  type LinkRef,
} from "@/features/chats/client";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import type { ComposerDraft } from "@/features/chats/drafts";
import type { HandoverPreviewSection } from "@/features/chats/handover/commands";
import { destinationChat } from "@/features/chats/handover/destination-chat";
import {
  useHarnessStore,
  useHarnessTarget,
} from "@/features/chats/harness-store";
import { Gets } from "@/features/chats/handover/Gets";
import { heldMessageGroups } from "@/features/chats/handover/held";
import type { HandoverParty } from "@/features/chats/handover/party";
import {
  lineWords,
  nameOf,
  nextName,
  sameAgent,
  waitingWords,
  type Waiting,
} from "@/features/chats/handover/takes-over";
import {
  OnHold,
  TakesOverLine,
  TakesOverQueue,
  type WaitingMessage,
} from "@/features/chats/handover/TakesOver";
import { SignInButton } from "@/features/chats/handover/SignInButton";
import {
  useHandoverPick,
  useHandoverPreview,
} from "@/features/chats/handover/use-handover";
import { useHarnessModels } from "@/features/chats/handover/use-harness-models";
import { turnRuns, type ComposerControls } from "@/features/chats/model";
import { quoteLinks, quoteDraft } from "@/features/chats/quotes";
import type { AgentChoice } from "@/features/chats/recipient";
import { subscribeAnyOwnerTerminals } from "@/features/tabs/terminal/use-owner-terminals";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";

export function useChatHandover({
  chat,
  draft,
  agents,
  addresses,
  turnRecipient,
  messageBox,
  editing,
  run,
  quietly,
  onEditQueued,
  onRemoveQueued,
  onShow,
  onFolderFailure,
}: {
  chat: ChatState;
  draft: ComposerDraft;
  /** The Agents this Chat can address, for their handles. */
  agents: readonly AgentChoice[] | undefined;
  /** Which messages were explicitly addressed and to whom. */
  addresses: ReadonlyMap<string, { id: string; name: string }>;
  /** The Agent addressed by the active Turn, when it names one. */
  turnRecipient: string | null | undefined;
  messageBox: RefObject<HTMLTextAreaElement | null>;
  /** A new Chat is being drafted from an earlier message: no handoff there. */
  editing: boolean;
  /** Runs a command; a refusal is said once and thrown on. */
  run: <T>(action: Promise<T>, name: string) => Promise<T>;
  quietly: (action: Promise<unknown>, name: string) => void;
  onEditQueued: (queuedId: string) => void;
  onRemoveQueued: (queuedId: string) => void;
  onShow: (source: NonNullable<HandoverPreviewSection["source"]>) => void;
  onFolderFailure: (reason: unknown) => void;
}) {
  const client = useChatClient();
  const id = chat.id;
  const held = editing ? undefined : chat.handover;
  const groupStopPending = useRef<string | null>(null);
  const startsPending = useRef(new Set<string>());
  const destination = useHandoverPick(id);
  const pick = editing || held ? null : destination.pick;
  const running = turnRuns(chat);
  const harnessStore = useHarnessStore();
  const reviewingAccount = Boolean(pick?.accountReviewRequired);
  const [accountCheck, setAccountCheck] = useState<{
    to: HandoverParty;
    state: "checking" | "checked" | "failed";
  }>();
  const check =
    reviewingAccount && accountCheck?.to === pick?.to
      ? accountCheck
      : undefined;
  const checkAccount = async (to: HandoverParty) => {
    const checking = { to, state: "checking" } as const;
    setAccountCheck(checking);
    const settle = (state: "checked" | "failed") =>
      setAccountCheck((last) => (last === checking ? { to, state } : last));
    try {
      await harnessStore.refreshTarget(to.harness.id, undefined, {
        force: true,
        withUsage: true,
      });
      settle("checked");
    } catch {
      settle("failed");
    }
  };
  // What the box holds that only an ordinary send can carry.
  const uncarried = useSyncExternalStore(draft.subscribe, () => {
    const { notes, queueEdits } = draft.snapshot();
    if (notes.length)
      return "Notes can’t go with a handoff. Send or remove them first.";
    if (queueEdits.length)
      return "Send your edited queued message first, then hand off.";
    return undefined;
  });

  // Choosing somebody puts the cursor in the box; changing their settings does not.
  const pickedTo = pick?.to;
  const lastPickedTo = useRef(pickedTo);
  useEffect(() => {
    if (pickedTo === lastPickedTo.current) return;
    lastPickedTo.current = pickedTo;
    if (!pickedTo) return;
    // After the menu that chose has given the focus back.
    const focus = window.setTimeout(() => messageBox.current?.focus());
    return () => window.clearTimeout(focus);
  }, [pickedTo, messageBox]);

  const workspace = useWorkspaceChange();
  const [terminalRevision, setTerminalRevision] = useState(0);
  const picking = Boolean(pick);
  useEffect(() => {
    if (!picking) return;
    return subscribeAnyOwnerTerminals((owner) => {
      const records = [
        ...chat.links,
        ...draft
          .snapshot()
          .tokens.flatMap((token) =>
            token.kind === "record" ? [token.record] : [],
          ),
      ];
      if (
        (owner.kind === "chat" && owner.id === id) ||
        records.some(
          (link) =>
            link.kind === owner.kind &&
            (link.id === owner.id ||
              (link.kind === "ticket" && link.reference === owner.id)),
        ) ||
        quoteLinks(quoteDraft(id)).some(
          (link) => link.kind === owner.kind && link.id === owner.id,
        )
      )
        setTerminalRevision((revision) => revision + 1);
    });
  }, [chat.links, draft, id, picking]);
  const contextRevision = `${workspace} ${terminalRevision} ${running} ${JSON.stringify(chat.links)}`;
  const previewRevision = useMemo(
    () => ({ contextRevision, check }),
    [contextRevision, check],
  );
  const {
    preview: lastPreview,
    failure,
    refreshing,
  } = useHandoverPreview(
    id,
    !reviewingAccount || check?.state === "checked" ? pick : null,
    previewRevision,
  );

  const preview =
    failure || (reviewingAccount && refreshing) ? undefined : lastPreview;
  const checkingAccount =
    check?.state === "checking" || (check?.state === "checked" && refreshing);
  const { reviewAccount } = destination;
  useEffect(() => {
    if (pick && preview && !reviewingAccount) reviewAccount(pick, preview);
  }, [pick, preview, reviewingAccount, reviewAccount]);
  const emptyExcerpt = Boolean(
    pick?.edits.some((edit) => edit.action === "text" && !edit.text.trim()),
  );
  const to: HandoverParty | undefined = held?.to ?? pick?.to;
  const options = useHarnessModels(to ? [to.harness.id] : []);
  const signInHarness =
    held?.waits?.why === "sign_in" && held.to.harness.id !== "codex"
      ? held.to.harness.id
      : undefined;
  const readiness = useHarnessTarget(signInHarness);
  useEffect(() => {
    if (signInHarness)
      void harnessStore
        .refreshTarget(signInHarness, undefined, { force: true })
        .catch(() => {});
  }, [harnessStore, signInHarness]);
  const signedIn =
    !readiness?.refreshing &&
    readiness?.status?.usable &&
    (readiness.status.status === "ready" ||
      readiness.status.status === "not_subscription");

  const edit = (handoverId: string) => {
    if (!held) return;
    void run(
      destination.takeBack(handoverId, held.to, held.from),
      "edit your message",
    ).then(
      () => messageBox.current?.focus(),
      () => {},
    );
  };

  let line: ReactNode = null;
  if (pick) {
    const { needs, blocker, over = 0 } = preview ?? {};
    const stuck = Boolean(
      uncarried ||
      emptyExcerpt ||
      needs ||
      blocker ||
      over ||
      failure ||
      reviewingAccount,
    );
    const name = nextName(pick.from, pick.to);
    const problem = failure
      ? describeFailure(failure, `hand off to ${name}`).sentence
      : undefined;
    const review =
      reviewingAccount && preview?.account_review && preview.to.account
        ? preview
        : undefined;
    const accountProblem = !reviewingAccount
      ? undefined
      : checkingAccount
        ? "The destination account changed. Checking the current account…"
        : review
          ? "The destination account changed. Review the current account before sending."
          : "The destination account changed. Check the current account before sending.";
    const sentence =
      uncarried ??
      (emptyExcerpt ? "Edit or remove the empty excerpt." : undefined) ??
      needs?.title ??
      accountProblem ??
      problem ??
      blocker?.sentence ??
      lineWords({
        from: pick.from,
        to: pick.to,
        running,
        guest:
          running &&
          Boolean(
            turnRecipient &&
            pick.from.agent &&
            turnRecipient !== pick.from.agent.id,
          ),
        restartAt: chat.continue_at,
        over,
      });
    const notes = preview?.notes.length
      ? preview.notes
      : preview?.returning
        ? [
            `${pick.to.harness.name} starts fresh, and gets what happened since.`,
          ]
        : [];
    line = (
      <TakesOverLine
        from={pick.from}
        to={pick.to}
        sentence={sentence}
        notes={notes}
        stuck={stuck}
        fix={
          <>
            {needs && !uncarried && (
              <SignInButton chatId={id} harnessId={pick.to.harness.id} />
            )}
            {reviewingAccount && !review && !checkingAccount && (
              <Button
                type="button"
                variant="secondary"
                size="compact"
                onClick={() => void checkAccount(pick.to)}
              >
                Check account
              </Button>
            )}
          </>
        }
        gets={
          <Gets
            chat={chat}
            name={name}
            preview={reviewingAccount ? preview : lastPreview}
            {...(review && {
              onReviewAccount: () => reviewAccount(pick, review),
            })}
            problem={problem}
            emptyExcerpt={emptyExcerpt}
            refreshing={refreshing}
            pick={pick}
            onKeep={destination.keep}
            onEdit={destination.edit}
            onShow={onShow}
          />
        }
        onCancel={() => {
          destination.clear();
          messageBox.current?.focus();
        }}
      />
    );
  }

  let queue: ReactNode;
  let waitingStatus: string | undefined;
  if (held) {
    const words = waitingWords(held, {
      signedIn,
      folder: chat.folder.name,
      guest: Boolean(
        turnRecipient &&
        held.from.agent &&
        turnRecipient !== held.from.agent.id,
      ),
    });
    waitingStatus = words.sentence;
    const message = (queued: ChatState["queue"][number]): WaitingMessage => ({
      id: queued.id,
      text: queued.text,
      files: queued.attachments ?? [],
      fromDesign: queued.from_design,
    });
    const start = async () => {
      const pending = startsPending.current;
      if (pending.has(held.id) || !client.startHandover) return;
      pending.add(held.id);
      try {
        await client.startHandover(held.id, held.waits?.revision);
      } finally {
        pending.delete(held.id);
      }
    };
    const act = (action: NonNullable<Waiting["act"]>) => {
      if (action === "check")
        quietly(client.checkHandover?.(id) ?? Promise.resolve(), "check again");
      else if (action === "now")
        quietly(
          client.takeOverNow?.(held.id) ?? Promise.resolve(),
          "take over now",
        );
      else if (action === "stop_all") {
        if (groupStopPending.current === held.id || !client.stopHandoverWork)
          return;
        groupStopPending.current = held.id;
        quietly(
          client.stopHandoverWork(id, "all").finally(() => {
            if (groupStopPending.current === held.id)
              groupStopPending.current = null;
          }),
          "stop the remaining work",
        );
      } else if (action === "stop_work")
        for (const work of held.outstanding) {
          if (work.kind === "turn" || !work.stoppable || work.stopping)
            continue;
          quietly(
            client.stopHandoverWork?.(id, work.id) ?? Promise.resolve(),
            `stop ${work.title}`,
          );
        }
      else quietly(start(), `start ${nextName(held.from, held.to)}`);
    };
    const fix =
      words.act === "sign_in" ? (
        <SignInButton
          chatId={id}
          harnessId={held.to.harness.id}
          onSignedIn={start}
        />
      ) : words.act === "folder" ? (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button type="button" variant="secondary" size="compact">
              {words.label}
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-72">
            <ChatFolderChoices
              unavailableFolder={chat.folder.path}
              onPick={(path) =>
                quietly(
                  client.setFolder(id, path).then(start),
                  "change the folder",
                )
              }
              onBrowseError={onFolderFailure}
            />
          </DropdownMenuContent>
        </DropdownMenu>
      ) : undefined;
    const behind = chat.queue.filter((one) => held.behind.includes(one.id));
    const earlier = chat.queue
      .filter((one) => !held.behind.includes(one.id))
      .map((one) => {
        const agent = addresses.get(one.id);
        return {
          ...message(one),
          to: agent ? { ...held.from, agent } : held.from,
        };
      });
    queue = (
      <>
        <TakesOverQueue
          state={held}
          words={words}
          fix={fix}
          behind={behind.map(message)}
          onAct={act}
          onEdit={() => edit(held.id)}
          onCancel={() => {
            quietly(
              client.cancelHandover?.(held.id) ?? Promise.resolve(),
              "remove your message",
            );
            messageBox.current?.focus();
          }}
          onSetAside={() =>
            quietly(
              client.setAsideHandover?.(held.id) ?? Promise.resolve(),
              "stop waiting",
            )
          }
          onEditBehind={onEditQueued}
          onRemoveBehind={onRemoveQueued}
        />
        {heldMessageGroups(earlier).map(({ id, to, messages }) => (
          <OnHold key={id} name={nameOf(to)} messages={messages} />
        ))}
      </>
    );
  }

  /** The controls show the next one: to change before sending, to read after. */
  const shownChat =
    to &&
    destinationChat(
      chat,
      to,
      pick?.choice ?? {},
      options.get(to.harness.id),
      held && `Sent with your message to ${nameOf(to)}`,
      reviewingAccount
        ? "Review the current account before changing permissions."
        : undefined,
    );

  /** Who the recipient control shows, and what choosing there does. */
  const addressed =
    pick || held
      ? {
          agent: recipientOf(to!, agents),
          picked: Boolean(pick),
          onPick: (agent: AgentChoice | null) => {
            destination.clear();
            draft.setRecipient(agent);
          },
        }
      : undefined;

  const controls = (
    text: string,
    hasAttachments: boolean,
  ): ComposerControls | undefined => {
    const typed = text.trim() !== "" || hasAttachments;
    if (pick) {
      const stuck = Boolean(
        uncarried ||
        emptyExcerpt ||
        preview?.needs ||
        preview?.blocker ||
        preview?.over ||
        failure ||
        reviewingAccount,
      );
      // Later previews update the brief as the person writes. Only the
      // initial check is needed to know whether this destination can take over.
      const checking = refreshing && !preview && !stuck;
      const enabled = typed && !stuck && !checking;
      const explanation = checking ? { effect: "Checking the handoff…" } : {};
      return running
        ? { send: "queue", enabled, queues: enabled, ...explanation }
        : { send: "send", enabled, ...explanation };
    }
    // Anything more waits behind the message that takes over.
    if (held)
      return running
        ? { send: "queue", enabled: typed, queues: typed }
        : { send: "send", enabled: typed };
    return undefined;
  };

  /** Sends the picked handoff; undefined when nobody is picked. */
  const send = pick
    ? async (
        text: string,
        links: LinkRef[],
        attachments: ChatAttachmentInput[] = [],
      ) => {
        try {
          return await destination.send(
            text,
            links,
            attachments,
            chat.continue_at,
            preview?.account_review,
          );
        } catch (reason: unknown) {
          if (!(
            reason instanceof ChatError &&
            reason.code === "handover_account_changed"
          ))
            throw reason;
          if (destination.accountChanged(pick)) void checkAccount(pick.to);
          return "keep_draft" as const;
        }
      }
    : undefined;

  return {
    picking: Boolean(pick),
    held: Boolean(held),
    addressed,
    line,
    queue,
    waitingStatus,
    shownChat,
    destinationName: to && nameOf(to),
    controls,
    send,
    onSetting: destination.settle,
    /** Who will receive the message while a handoff is drafted or waiting. */
    placeholder: pick
      ? sameAgent(pick.from, pick.to)
        ? `Message ${pick.to.harness.name}`
        : `What should ${nameOf(pick.to)} do?`
      : held
        ? `Reply to ${nameOf(held.to)}…`
        : undefined,
  };
}

function recipientOf(
  to: HandoverParty,
  agents: readonly AgentChoice[] | undefined,
): AgentChoice | null {
  if (!to.agent) return null;
  return (
    agents?.find((one) => one.id === to.agent!.id) ?? {
      ...to.agent,
      handle: "",
    }
  );
}
