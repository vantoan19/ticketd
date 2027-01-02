/**
 * Who the next message is for. Picking changes nothing on the host: the pick lives with
 * the Chat's message draft until the message is sent, when the host takes over.
 */
import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import {
  useChatClient,
  type ChatClient,
  type LinkRef,
} from "@/features/chats/client";
import { linksOf, type Token } from "@/features/chats/composer-mentions";
import { draftOf, type ComposerDraft } from "@/features/chats/drafts";
import type {
  BriefEdit,
  HandoverAccountReview,
  HandoverChoices,
  HandoverPreview,
  HandoverTo,
} from "@/features/chats/handover/commands";
import {
  handoverPartyKey,
  type HandoverParty,
} from "@/features/chats/handover/party";
import { quoteLinks, quotedMessage, useQuotes } from "@/features/chats/quotes";

export interface HandoverPick {
  /** Who goes on, as offered: its name, face and Harness. */
  to: HandoverParty;
  /** Who has the Chat, as the choices said. */
  from: HandoverParty;
  /** What preview and send ask for, with the model and permission chosen for it. */
  choice: HandoverTo;
  /** Records and memory left out, by section ID. */
  leftOut: readonly string[];
  /** Changes to the excerpts, replayed in order. */
  edits: readonly BriefEdit[];
  /** Pin the displayed account across changes to the draft and the brief. */
  accountReview?: { label: string; marker: HandoverAccountReview };
  accountReviewRequired?: true;
}

export type HandoverSettings = Pick<
  HandoverTo,
  "model" | "effort" | "permission"
>;

class PickStore {
  private pick: HandoverPick | null = null;
  private listeners = new Set<() => void>();
  snapshot = () => this.pick;
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  set(pick: HandoverPick | null) {
    this.pick = pick;
    for (const listener of this.listeners) listener();
  }
  update(change: (pick: HandoverPick) => HandoverPick) {
    if (this.pick) this.set(change(this.pick));
  }
}

// Goes where the draft goes, and is forgotten with it.
const stores = new WeakMap<ComposerDraft, PickStore>();
function storeOf(draft: ComposerDraft) {
  let store = stores.get(draft);
  if (!store) stores.set(draft, (store = new PickStore()));
  return store;
}

/**
 * Who a pick asks for: another Agent by itself, otherwise another Harness. An Agent's
 * Chat names its Agent too: the host would read a Harness alone as dropping them.
 */
const choiceFor = (to: HandoverParty, from: HandoverParty): HandoverTo => {
  if (to.agent && to.agent.id !== from.agent?.id)
    return { agent_id: to.agent.id };
  return {
    ...(from.agent && { agent_id: from.agent.id }),
    harness: to.harness.id,
  };
};

/** Choosing somebody else keeps what still applies to them. */
export function picked(
  previous: HandoverPick | null,
  to: HandoverParty,
  from: HandoverParty,
  settings: HandoverSettings = {},
): HandoverPick {
  const kept =
    previous && previous.to.harness.id === to.harness.id ? previous.choice : {};
  const { model, effort } = kept;
  const sameDestination =
    previous && handoverPartyKey(previous.to) === handoverPartyKey(to);
  const permission =
    (sameDestination ? previous.choice.permission : undefined) ??
    to.permission?.id;
  return {
    to,
    from,
    choice: {
      ...choiceFor(to, from),
      ...(model && { model }),
      ...(effort && { effort }),
      ...(permission && { permission }),
      ...settings,
    },
    leftOut: previous?.leftOut ?? [],
    edits: previous?.edits ?? [],
    ...(sameDestination &&
      previous.accountReview && {
        accountReview: previous.accountReview,
      }),
    ...(sameDestination &&
      previous.accountReviewRequired && {
        accountReviewRequired: true,
      }),
  };
}

/**
 * Makes the next message of a Chat a handoff to `to`, from whoever has it now (`from`,
 * as the choices say). Nothing reaches the host until the message is sent.
 */
export function pickHandover(
  client: ChatClient,
  chatId: string,
  to: HandoverParty,
  from: HandoverParty,
  settings?: HandoverSettings,
) {
  const draft = draftOf(client, chatId);
  const store = storeOf(draft);
  // The pick says who the message is for; an earlier address no longer does.
  draft.setRecipient(null);
  store.set(picked(store.snapshot(), to, from, settings));
}

/** The pick of one Chat's message box, and what a person does with it. */
export function useHandoverPick(chatId: string) {
  const client = useChatClient();
  const draft = draftOf(client, chatId);
  const store = storeOf(draft);
  const pick = useSyncExternalStore(store.subscribe, store.snapshot);
  const choose = useCallback(
    (to: HandoverParty, from: HandoverParty, settings?: HandoverSettings) =>
      pickHandover(client, chatId, to, from, settings),
    [client, chatId],
  );
  const clear = useCallback(() => store.set(null), [store]);
  const settle = useCallback(
    (settings: HandoverSettings) =>
      store.update((last) =>
        last.accountReviewRequired && settings.permission
          ? last
          : { ...last, choice: { ...last.choice, ...settings } },
      ),
    [store],
  );
  const reviewAccount = useCallback(
    (asked: HandoverPick, preview: HandoverPreview) => {
      const current = store.snapshot();
      const label = preview.to.account;
      const marker = preview.account_review;
      if (
        !label ||
        !marker ||
        !current ||
        current.to !== asked.to ||
        current.accountReview ||
        current.accountReviewRequired !== asked.accountReviewRequired
      )
        return;
      const { accountReviewRequired, ...kept } = current;
      const permission = preview.to.permission?.id;
      store.set({
        ...kept,
        ...(accountReviewRequired &&
          permission && {
            choice: { ...current.choice, permission },
          }),
        accountReview: { label, marker },
      });
    },
    [store],
  );
  const accountChanged = useCallback(
    (asked: HandoverPick) => {
      const current = store.snapshot();
      if (!current || current.to !== asked.to) return false;
      const next: HandoverPick = {
        ...current,
        choice: { ...current.choice },
        accountReviewRequired: true,
      };
      delete next.accountReview;
      delete next.choice.permission;
      store.set(next);
      return true;
    },
    [store],
  );
  const keep = useCallback(
    (sectionId: string, kept: boolean) =>
      store.update((last) => ({
        ...last,
        leftOut: kept
          ? last.leftOut.filter((id) => id !== sectionId)
          : [...last.leftOut.filter((id) => id !== sectionId), sectionId],
      })),
    [store],
  );
  const edit = useCallback(
    (change: BriefEdit) =>
      store.update((last) => {
        // Ticking a part back takes its removal away; Add has none to take.
        const removal = (each: BriefEdit) =>
          each.id === change.id && each.action === "remove";
        if (change.action === "include" && last.edits.some(removal))
          return {
            ...last,
            edits: last.edits.filter((each) => !removal(each)),
          };
        // Typing replaces the last change of the same text; Undo drops them all.
        const others = last.edits.filter((each) => {
          if (each.id !== change.id) return true;
          // Removing an empty excerpt must not submit the invalid rewrite first.
          const discardsEmptyText =
            change.action === "remove" &&
            each.action === "text" &&
            !each.text.trim();
          return (
            change.action !== "undo" &&
            each.action !== change.action &&
            !discardsEmptyText
          );
        });
        return {
          ...last,
          edits: change.action === "undo" ? others : [...others, change],
        };
      }),
    [store],
  );

  /** Sends the message with its handoff. Throws when nothing was saved. */
  const send = useCallback(
    async (
      text: string,
      links: LinkRef[],
      attachments: { name: string; dataUrl: string }[],
      restartAt?: string | null,
      previewAccount?: HandoverAccountReview,
    ) => {
      const current = store.snapshot();
      if (!current || current.accountReviewRequired || !client.sendHandover)
        return "keep_draft" as const;
      const accountReview = current.accountReview?.marker ?? previewAccount;
      const input = {
        chat_id: chatId,
        to: current.choice,
        // A Turn can start or end before this arrives; it still goes at once when
        // nothing runs.
        timing: "after_turn" as const,
        ...(restartAt && { cancel_restart: restartAt }),
        ...(accountReview && { account_review: accountReview }),
        text,
        links,
        attachments,
        left_out: [...current.leftOut],
        edits: [...current.edits],
      };
      // The same try asks with the same ID, so that it is sent once.
      const request_id = draft.requestId(JSON.stringify(input));
      await client.sendHandover({ request_id, ...input });
      store.set(null);
    },
    [client, chatId, draft, store],
  );

  /** Edit: words, files and choices are back in the box, ahead of what is there. */
  const takeBack = useCallback(
    async (handoverId: string, to: HandoverParty, from: HandoverParty) => {
      if (!client.takeBackHandover) return;
      const taken = await client.takeBackHandover(handoverId);
      const { text, tokens } = draft.snapshot();
      const ahead = text.trim() ? `${taken.text}\n\n` : taken.text;
      draft.setText(
        text.trim() ? ahead + text : taken.text,
        tokens.map((token: Token) => ({
          ...token,
          start: token.start + ahead.length,
          end: token.end + ahead.length,
        })),
      );
      if (taken.attachments.length)
        draft.attachments.addCaptured(taken.attachments);
      store.set({
        to,
        from,
        choice: taken.to,
        leftOut: taken.left_out,
        edits: taken.edits,
      });
    },
    [client, draft, store],
  );

  return {
    pick,
    choose,
    clear,
    settle,
    reviewAccount,
    accountChanged,
    keep,
    edit,
    send,
    takeBack,
  };
}

/**
 * Who has the Chat and who could take it over. Read while something asks (`open`), and
 * again when `signal` changes.
 */
export function useHandoverChoices(
  chatId: string,
  open: boolean,
  signal?: unknown,
) {
  const client = useChatClient();
  const [read, setRead] = useState<{
    chatId: string;
    choices: HandoverChoices;
  }>();
  useEffect(() => {
    if (!open || !client.handoverChoices) return;
    let current = true;
    void client.handoverChoices(chatId).then(
      (choices) => {
        if (current) setRead({ chatId, choices });
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [client, chatId, open, signal]);
  return read?.chatId === chatId ? read.choices : undefined;
}

/**
 * What the picked one would get. The draft words select matching memories, so
 * a change reads again after typing pauses.
 */
export function useHandoverPreview(
  chatId: string,
  pick: HandoverPick | null,
  externalRevision?: unknown,
) {
  const client = useChatClient();
  const asked = pick && JSON.stringify([chatId, pick.choice, pick.edits]);
  const { quotes } = useQuotes(chatId);
  const signal = useMemo(
    () => ({ externalRevision, quotes }),
    [externalRevision, quotes],
  );
  const [read, setRead] = useState<{
    chatId: string;
    to: string;
    signal: unknown;
    refreshing?: boolean;
    preview?: HandoverPreview;
    failure?: unknown;
  }>();
  useEffect(() => {
    if (!asked || !client.previewHandover) return;
    const [chat_id, to, edits] = JSON.parse(asked) as [
      string,
      HandoverTo,
      BriefEdit[],
    ];
    const key = JSON.stringify(to);
    const draft = draftOf(client, chat_id);
    let current = true;
    let later: number | undefined;
    let revision = 0;
    let started = false;
    const message = () => {
      const { text, tokens } = draft.snapshot();
      return {
        text: quotedMessage(quotes, text.trim()),
        links: [...linksOf(tokens), ...quoteLinks(quotes)],
      };
    };
    const ask = () => {
      started = true;
      const askedRevision = revision;
      void client.previewHandover?.({ chat_id, to, edits, ...message() }).then(
        (preview) => {
          if (!current || revision !== askedRevision) return;
          setRead({ chatId: chat_id, to: key, signal, preview });
        },
        (failure: unknown) => {
          if (current && revision === askedRevision)
            setRead((last) => ({
              chatId: chat_id,
              to: key,
              signal,
              failure,
              // Keep the editable rows for this destination after a refusal.
              ...(last?.chatId === chat_id && last.to === key && last.preview
                ? { preview: last.preview }
                : {}),
            }));
        },
      );
    };
    const soon = (after: number) => {
      window.clearTimeout(later);
      later = window.setTimeout(ask, after);
    };
    // Somebody new is read at once; typing into a part waits for a pause.
    soon(edits.some((each) => each.action === "text") ? 300 : 0);
    let typed = JSON.stringify(message());
    const stop = draft.subscribe(() => {
      const currentMessage = JSON.stringify(message());
      if (currentMessage === typed) return;
      typed = currentMessage;
      revision += 1;
      setRead((last) =>
        last?.chatId === chat_id && last.to === key && !last.refreshing
          ? { ...last, refreshing: true }
          : last,
      );
      // A scheduled first check already reads the latest words. Once it is
      // in flight, wait for a pause before checking the draft again.
      if (started) soon(300);
    });
    return () => {
      current = false;
      window.clearTimeout(later);
      stop();
    };
  }, [client, asked, quotes, signal]);
  // What was read for somebody else is never shown as this one's.
  const own =
    pick && read?.chatId === chatId && read.to === JSON.stringify(pick.choice);
  return {
    preview: own ? read.preview : undefined,
    failure: own ? read.failure : undefined,
    refreshing: Boolean(
      client.previewHandover &&
      (!own || read.refreshing || read.signal !== signal),
    ),
  };
}
