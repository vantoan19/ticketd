/** Who answers, and the one Send that takes the words and every waiting comment along. */
import { useContext, useEffect, useRef, useState } from "react";
import {
  rememberedHarness,
  rememberedPick,
} from "@/features/chats/harness-selection";
import {
  designRequests,
  type Answerer,
  type DesignAnswerers,
  type DesignHeldComment,
  type DesignLooking,
} from "@/lib/api/design-requests";
import { describeFailure } from "@/lib/api/describe-failure";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import {
  designQuestions,
  type DesignQuestion,
} from "@/lib/api/design-questions";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useDesignRequests } from "../../discussion/design-states";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import { WorkContext, type WorkJob } from "../work/context";
import { busy as atWork, phaseOf, shownJob } from "../work/phase";
import { BesideChatContext } from "./beside";
import {
  doneSending,
  omitHeld,
  sentHere,
  startSending,
  useOmittedHeld,
  useSending,
} from "./on-the-way";
import { keepOpenBoxes, leftWith } from "./open-boxes";

/** What a Send takes: not notes, and nothing gone or already on its way. */
export const toSend = (waiting: DesignWaiting[]) =>
  waiting.filter((each) => !each.note && !each.gone && !each.sending);

const NONE: DesignHeldComment[] = [];

/** The held comments that do not wait themselves. A note on one says nothing to an Agent. */
export const heldBeside = (
  waiting: DesignWaiting[],
  held: DesignHeldComment[],
) =>
  held.filter(
    (each) =>
      !waiting.some(
        (one) => one.discussion_id === each.discussion_id && !one.note,
      ),
  );

/** Every comment the next Send takes along. */
export const toCarry = (waiting: DesignWaiting[], held: DesignHeldComment[]) =>
  [...toSend(waiting), ...heldBeside(waiting, held)].map(
    (each) => each.discussion_id,
  );

/** What waits now, with what was typed a moment ago; none where that was not kept. */
export const whatWaits = async (artifactId: string) =>
  (await keepOpenBoxes(artifactId))
    ? await designWaiting.list(artifactId)
    : null;

const CHAT = "chat:";
const key = (artifactId: string) => `ticketd.design-who.${artifactId}`;

/**
 * A choice of who answers, and core's default as it stood then. Core moves the
 * default to whoever made the newest version, which ends the choice.
 */
interface Choice {
  value: string;
  usual: string | null;
}

/** The choice made for this Design on this computer. */
function kept(artifactId: string | null): Choice | null {
  try {
    return artifactId
      ? (JSON.parse(
          localStorage.getItem(key(artifactId)) ?? "null",
        ) as Choice | null)
      : null;
  } catch {
    return null;
  }
}

function keep(artifactId: string, choice: Choice) {
  try {
    localStorage.setItem(key(artifactId), JSON.stringify(choice));
  } catch {
    // Remembering is a convenience; the choice itself still applies.
  }
}

function useAnswerers(artifactId: string | null, again: unknown) {
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ id: string; found: DesignAnswerers }>();
  useEffect(() => {
    if (!artifactId) return;
    let stale = false;
    designRequests.answerers(artifactId).then(
      (found) => !stale && setRead({ id: artifactId, found }),
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [artifactId, change, again]);
  return read?.id === artifactId ? read?.found : undefined;
}

const closed = (question: DesignQuestion) =>
  designQuestions.list(question.artifact_id).then(
    (list) =>
      list.some(
        (each) => each.discussion_id === question.discussion_id && !each.open,
      ),
    () => false,
  );

/** The comments a Send from this window carries or carried. */
export const leaving = new Set<string>();

/** How a chosen row is written into a Send: a Chat as it is, else a new one. */
export function addressed(value: string, continues: string | null) {
  const [kind, id] = value.split(/:(.*)/s) as [string, string];
  const pick = kind === "harness" ? rememberedPick(id) : null;
  return {
    chat_id: kind === "chat" ? id : null,
    agent_id: kind === "agent" ? id : null,
    ...(kind === "harness" && { harness_id: id }),
    ...(kind !== "chat" && { continues }),
    ...(pick?.model && { model: pick.model }),
    ...(pick?.effort && { effort: pick.effort }),
    ...(pick?.permission && { permission: pick.permission }),
  };
}

/** The Chat at work on this Design, as a row of the list. It takes what is sent. */
function workingRow(job: WorkJob, list: Answerer[]): Answerer {
  const value = CHAT + job.chat_id;
  return {
    ...(list.find((each) => each.value === value) ?? {
      value,
      kind: "chat",
      name: job.name,
      about: "",
      harness: job.chat?.harness.id ?? "",
      agent_id: job.agent_id,
      uses: null,
    }),
    off: null,
  };
}

/** Who is asked unless the person picks: core's choice, else a harness in a new Chat. */
function usual(found: DesignAnswerers): Answerer | null {
  if (found.default)
    return found.list.find((row) => row.value === found.default) ?? null;
  const usable = found.list.filter((row) => row.kind === "harness" && !row.off);
  const last = rememberedHarness();
  return usable.find((row) => row.harness === last) ?? usable[0] ?? null;
}

export function useSend(
  artifactId: string | null,
  versionId: string,
  /** The Design's name. */
  name?: string,
) {
  // The field's list and a box's list open apart, never together.
  const [menu, setMenu] = useState(false);
  const [boxMenu, setBoxMenu] = useState(false);
  const found = useAnswerers(artifactId, menu || boxMenu);
  const { found: sent } = useDesignRequests(artifactId, !!artifactId);
  const [choice, setChoice] = useState<Choice | null>(null);
  // A Send of this Design from anywhere, also by a field that is gone since.
  const busy = useSending(artifactId);
  const omitted = useOmittedHeld(artifactId);
  /** Why the last Send did not leave. */
  const [why, setWhy] = useState<string | null>(null);
  // Beside a Chat, its own box is the field, and it answers.
  const beside = useContext(BesideChatContext)?.chatId;
  const list = found?.list ?? [];
  const stands = (each: Choice | null) =>
    each && found && each.usual === found.default ? each.value : null;
  const picked = stands(choice);
  const stored = stands(kept(artifactId));
  /** The new Chat a Send made, until the list of who answers holds it. */
  const [made, setMade] = useState<Answerer | null>(null);
  // A choice made just now holds even when it is gone: nothing goes elsewhere unsaid.
  // A Chat kept from before that is gone with the Design's own is not held to.
  const remembered = list.find(
    (each) => each.value === stored && !(found?.away && each.off),
  );
  const asked = picked
    ? (list.find((each) => each.value === picked) ??
      (made?.value === picked ? made : null))
    : (remembered ?? (found ? usual(found) : null));
  // While an Agent works it cannot change hands: what is sent waits for that Chat.
  const jobs = useContext(WorkContext)?.jobs ?? [];
  const working = shownJob(
    jobs.filter((job) => atWork(phaseOf(job))),
    beside,
  );
  const row = working ? workingRow(working, list) : asked;
  const chosen = working
    ? CHAT + working.chat_id
    : beside
      ? CHAT + beside
      : row && !row.off
        ? row.value
        : null;
  // A retry of the same Send keeps its request, so it is not sent twice.
  const request = useRef<{
    key: string;
    files: ChatAttachmentInput[];
    id: string;
  } | null>(null);

  const choose = (value: string) => {
    const next = { value, usual: found?.default ?? null };
    setChoice(next);
    setWhy(null);
    if (artifactId) keep(artifactId, next);
  };

  const send = async (
    ids: string[],
    words?: string,
    looking?: DesignLooking,
    answers?: DesignQuestion,
    files: ChatAttachmentInput[] = [],
  ) => {
    // An answer goes to the Chat that asked, while that one can be reached.
    const to = answers?.chat_id ? CHAT + answers.chat_id : chosen;
    if (!artifactId || !to) return false;
    if (!ids.length && !words) return false;
    const same = JSON.stringify([
      versionId,
      ids,
      to,
      words ?? null,
      answers?.discussion_id ?? null,
    ]);
    const last = request.current;
    if (
      last?.key !== same ||
      last.files.length !== files.length ||
      files.some((file, index) => file !== last.files[index])
    )
      request.current = { key: same, files, id: crypto.randomUUID() };
    if (!startSending(artifactId)) return false;
    for (const id of ids) leaving.add(id);
    try {
      const done = await designRequests.send({
        request_id: request.current!.id,
        artifact_id: artifactId,
        version_id: versionId,
        discussion_ids: ids,
        ...addressed(to, found?.continues?.chat_id ?? null),
        ...(answers && { answers: answers.discussion_id }),
        ...(words && { words }),
        ...(looking && { looking }),
        ...(files.length && { attachments: files }),
      });
      request.current = null;
      setWhy(null);
      leftWith(artifactId, ids);
      omitHeld(artifactId, ids, false);
      sentHere(artifactId);
      // The new Chat answers from now on, not one more new one.
      if (!beside && !to.startsWith(CHAT)) {
        if (row) setMade({ ...row, value: CHAT + done.chat_id, kind: "chat" });
        choose(CHAT + done.chat_id);
      }
      return true;
    } catch (error) {
      // Answered elsewhere meanwhile: these words are kept under the question.
      // With pictures, that would lose them: the field keeps everything instead.
      if (answers && !files.length && (await closed(answers))) {
        request.current = null;
        setWhy(null);
        return true;
      }
      setWhy(describeFailure(error, "send this", { readable: true }).sentence);
      for (const id of ids) leaving.delete(id);
      return false;
    } finally {
      doneSending(artifactId);
    }
  };

  return {
    name,
    found,
    /** The row on the chooser, also one that cannot answer now. */
    row,
    /** Who a Send goes to; none while that is not known or cannot answer. */
    chosen,
    /** The job under way, whose Chat takes what is sent. */
    working,
    choose,
    menu,
    setMenu,
    boxMenu,
    setBoxMenu,
    requests: sent?.requests ?? [],
    atWork: !!sent?.at_work,
    /** Comments of a request that ended without a result. */
    held:
      sent?.held.filter((comment) => !omitted.has(comment.discussion_id)) ??
      NONE,
    send,
    busy,
    failed: why !== null,
    why,
  };
}

export type Send = ReturnType<typeof useSend>;
