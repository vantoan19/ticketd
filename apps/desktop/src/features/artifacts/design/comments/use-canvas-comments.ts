/**
 * Comments on the canvas of one Design: the box beside a part, the pins of those that
 * wait, and what the field sends.
 */
import type { FileLocator } from "@/lib/api/discussions";
import { useCallback, useMemo, useRef, useState } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import type { PlaceMark, PlaceMarks } from "../../preview-discussion";
import { placeDestination, type DesignPlace } from "../design-comments";
import { destinationsOf } from "../design-model";
import type { CanvasComments, OpenBox } from "./context";
import { isDesignPlace, partKey } from "./part";
import {
  commentStates,
  useDesignRequests,
} from "../../discussion/design-states";
import type { PinItem } from "./pins";
import { heldBeside, leaving, toCarry, useSend, whatWaits } from "./use-send";
import { takePictures } from "./pictures";
import { useDesignQuestions } from "../questions/use-questions";
import type { DesignQuestion } from "@/lib/api/design-questions";
import { useWaiting } from "./use-waiting";

/** The waiting comments as pins, together with the shared ones at the same part. */
function pinsWith(
  shared: PlaceMark[],
  waiting: DesignWaiting[],
  current: string | null,
  writing: DesignPlace | null,
  numbers: ReadonlyMap<string, number>,
  /** Comments that came back into the field. */
  held: ReadonlySet<string>,
): PlaceMark[] {
  const pins = new Map<string, PlaceMark>();
  for (const pin of shared) {
    const key = isDesignPlace(pin.locator) ? partKey(pin.locator) : pin.id;
    // Threads of two versions can stand on one part: one pin that counts both.
    const there = pins.get(key);
    const also =
      pin.current ||
      pin.id === current ||
      !!pin.items?.some((item) => item.id === current);
    pins.set(
      key,
      there
        ? {
            ...there,
            count: there.count + pin.count,
            items: [...(there.items ?? []), ...(pin.items ?? [])],
            current: there.current || also,
          }
        : { ...pin, current: also },
    );
  }
  // For what is not numbered yet: the next one.
  let last = Math.max(
    0,
    ...(numbers.size ? numbers.values() : shared.map((pin) => pin.number)),
  );
  for (const each of waiting) {
    if (!isDesignPlace(each.locator) || each.gone) continue;
    // A reply belongs to the pin of its thread, which now waits.
    const threaded = [...pins.values()].find((pin) =>
      pin.items?.some((item) => item.id === each.discussion_id),
    );
    if (each.reply && threaded) {
      threaded.waits = true;
      continue;
    }
    const key = partKey(each.locator);
    const there = pins.get(key);
    const item = { id: each.discussion_id, words: each.words };
    pins.set(key, {
      // A shared pin still leads to its Discussion.
      id: there ? there.id : each.discussion_id,
      number: there?.number ?? numbers.get(item.id) ?? ++last,
      locator: each.locator,
      count: (there?.count ?? 0) + 1,
      current: !!there?.current || each.discussion_id === current,
      waits: !there || there.waits === true,
      items: [...(there?.items ?? []), item],
    });
  }
  // The part written about has its pin already, with the number to come.
  if (writing) {
    const key = partKey(writing);
    const there = pins.get(key);
    pins.set(
      key,
      there
        ? { ...there, current: true }
        : {
            id: "next",
            number: last + 1,
            locator: writing,
            // Not a comment yet, so no screen counts it.
            count: 0,
            current: true,
          },
    );
  }
  return [...pins.values()].map((pin) => {
    const items = pin.items?.map((item) => {
      const number = numbers.get(item.id);
      return number ? { ...item, number } : item;
    });
    // A pin of several comments is named by its first.
    const first = Math.min(
      ...(items ?? []).flatMap((item) => item.number ?? []),
    );
    // What came back waits again, until the next Send takes it.
    const back = !!items?.length && items.every((item) => held.has(item.id));
    return {
      ...pin,
      ...(back && { waits: true }),
      ...(items && { items }),
      number: Number.isFinite(first) ? first : pin.number,
    };
  });
}

/** A pin that holds only a question carries its asker's mark, also once answered. */
function askedPins(pins: PlaceMark[], questions: DesignQuestion[]) {
  return pins.map((pin) => {
    const question =
      (pin.items?.length ?? 0) <= 1
        ? questions.find(
            (each) => each.discussion_id === (pin.items?.[0]?.id ?? pin.id),
          )
        : undefined;
    return question ? { ...pin, asker: question.asked_by } : pin;
  });
}

/** The replies of Agents that were not read here yet, kept on this computer. */
function useFresh(artifactId: string | null) {
  const { found } = useDesignRequests(artifactId, !!artifactId);
  const key = `design-seen-replies:${artifactId}`;
  const [seen, setSeen] = useState<string[]>(() => readSeen(key));
  const [from, setFrom] = useState(key);
  if (from !== key) {
    setFrom(key);
    setSeen(readSeen(key));
  }
  const replies = new Map(
    (found?.requests ?? []).flatMap((request) =>
      request.comments.flatMap((comment): [string, string][] =>
        comment.reply_entry_id
          ? [[comment.discussion_id, comment.reply_entry_id]]
          : [],
      ),
    ),
  );
  const read = (discussionId: string) => {
    const reply = replies.get(discussionId);
    if (!reply || seen.includes(reply)) return;
    const next = [...seen, reply].slice(-200);
    localStorage.setItem(key, JSON.stringify(next));
    setSeen(next);
  };
  return {
    states: found ? commentStates(found.requests) : null,
    isFresh: (discussionId: string) => {
      const reply = replies.get(discussionId);
      return !!reply && !seen.includes(reply);
    },
    read,
  };
}

function readSeen(key: string): string[] {
  try {
    const found: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    return Array.isArray(found)
      ? found.filter((each) => typeof each === "string")
      : [];
  } catch {
    return [];
  }
}

export function useCanvasComments({
  artifactId,
  versionId,
  member,
  design,
  marks,
  old,
  name,
}: {
  artifactId: string;
  name?: string | undefined;
  versionId: string;
  member: string | undefined;
  design: ArtifactDesign | null;
  marks: PlaceMarks | undefined;
  /** An older version is on screen: it can be read, not commented on. */
  old: boolean;
}): { context: CanvasComments; marks: PlaceMarks | undefined } {
  // Read only where comments are, and only for a Design that has a canvas.
  const read = marks && design ? artifactId : null;
  const { waiting, numbers, reload } = useWaiting(read);
  const send = useSend(read, versionId, name);
  const questions = useDesignQuestions(read);
  const [open, setOpen] = useState<OpenBox | null>(null);
  const [removed, setRemoved] = useState<DesignWaiting | null>(null);
  const [listing, setListing] = useState<CanvasComments["listing"]>(null);
  const fresh = useFresh(read);
  const opening = useRef(0);
  const destinations = useMemo(
    () => (design ? destinationsOf(design) : null),
    [design],
  );

  const openAt = useCallback(
    (
      place: DesignPlace,
      start: OpenBox["start"],
      thread?: string,
      travel?: boolean,
    ) => {
      const destination = destinations?.get(placeDestination(place));
      if (!destination) return false;
      setRemoved(null);
      setListing(null);
      setOpen({
        key: ++opening.current,
        destination,
        place,
        start,
        ...(thread && { thread }),
        ...(travel && { travel }),
      });
      return true;
    },
    [destinations],
  );
  const show = useCallback(
    (each: DesignWaiting) => {
      if (old || !isDesignPlace(each.locator)) return false;
      return openAt(each.locator, {
        artifact_id: artifactId,
        version_id: each.version_id,
        discussion_id: each.discussion_id,
        spot: each.reply
          ? null
          : { member: each.member, locator: each.locator },
        words: each.words,
        note: each.note,
        revision: each.revision,
      });
    },
    [artifactId, old, openAt],
  );
  const close = useCallback(() => setOpen(null), []);
  const unlist = useCallback(() => setListing(null), []);
  const openPin = (id: string, travel?: boolean, at?: FileLocator) => {
    const mine = waiting.find((each) => each.discussion_id === id);
    if (mine && !mine.reply) return show(mine);
    const pin = marks?.pins.find(
      (each) => each.id === id || each.items?.some((item) => item.id === id),
    );
    const locator = at ?? mine?.locator ?? pin?.locator;
    if (!locator || !isDesignPlace(locator)) return false;
    const opened = openAt(
      locator,
      {
        artifact_id: artifactId,
        version_id: mine?.version_id ?? versionId,
        discussion_id: id,
        spot: null,
        words: mine?.words ?? "",
        note: mine?.note ?? false,
        ...(mine && { revision: mine.revision }),
      },
      id,
      travel,
    );
    if (opened) fresh.read(id);
    return opened;
  };
  const list = (items: PinItem[]) => {
    setOpen(null);
    const parts = new Set(
      items.map(({ id }) => {
        const at =
          waiting.find((each) => each.discussion_id === id)?.locator ??
          marks?.pins.find((each) => each.items?.some((item) => item.id === id))
            ?.locator;
        // "2 comments here", not "on Area".
        return at && isDesignPlace(at) && at.words !== "Area" ? at.words : "";
      }),
    );
    const [name] = parts;
    setListing({ items, name: parts.size === 1 && name ? name : null });
  };
  const reword = useCallback((words: string, why: string) => {
    const key = ++opening.current;
    setOpen(
      (now) =>
        now && {
          ...now,
          key,
          why,
          // Words that already wait there stay as they are.
          start: now.start.words
            ? now.start
            : { ...now.start, words, offered: words },
        },
    );
  }, []);

  const remove = useCallback(
    async (discussionId: string) => {
      setRemoved(await designWaiting.remove(discussionId));
      reload();
    },
    [reload],
  );
  const undo = async () => {
    if (!removed) return;
    await designWaiting.keep({
      artifact_id: artifactId,
      version_id: removed.version_id,
      discussion_id: removed.discussion_id,
      spot: removed.reply
        ? null
        : { member: removed.member, locator: removed.locator },
      words: removed.words,
      note: removed.note,
      revision: 0,
    });
    setRemoved(null);
    reload();
  };
  // Read afresh: what was typed a moment ago goes along.
  const sendAll = async (words?: string) => {
    // Nothing leaves from an earlier version: what waits stays waiting.
    if (!marks || old) return false;
    const now = await whatWaits(artifactId);
    if (!now) return false;
    const pictures = takePictures(artifactId);
    if (!pictures) return false;
    const sent = await send.send(
      toCarry(now, send.held),
      words,
      undefined,
      undefined,
      pictures.files,
    );
    if (sent) pictures.sent();
    reload();
    return sent;
  };

  // A new comment has its pin once its first words are kept, and it is this box's.
  const current = !open
    ? null
    : (open.thread ??
      open.start.discussion_id ??
      [...waiting]
        .reverse()
        .find(
          (each) =>
            !each.reply &&
            isDesignPlace(each.locator) &&
            partKey(each.locator) === partKey(open.place),
        )?.discussion_id ??
      null);
  // A sent comment stops waiting before its Discussion is listed: it stands until then.
  const [stood, setStood] = useState<DesignWaiting[]>([]);
  // On a newer version it is listed with the older ones.
  const listed = new Set(
    [...(marks?.pins ?? []), ...(marks?.older ?? [])].flatMap((pin) => [
      pin.id,
      ...(pin.items ?? []).map((item) => item.id),
    ]),
  );
  const onPins = [
    ...waiting,
    ...stood.filter(
      (each) =>
        leaving.has(each.discussion_id) &&
        !waiting.some((one) => one.discussion_id === each.discussion_id),
    ),
  ].filter((each) => each.reply || !listed.has(each.discussion_id));
  // A reply's pin is its thread's, which is listed already.
  const kept = onPins.filter((each) => !each.reply);
  if (
    kept.length !== stood.length ||
    kept.some((each, index) => each !== stood[index])
  )
    setStood(kept);
  const merged: PlaceMarks | undefined = marks && {
    ...marks,
    // An earlier version takes no words, so nothing waits on it.
    pins: askedPins(
      pinsWith(
        marks.pins,
        old ? [] : onPins,
        current,
        open && !current ? open.place : null,
        numbers,
        new Set(send.held.map((each) => each.discussion_id)),
      ),
      questions,
    ).map((pin) => {
      const working = !!pin.items?.some(
        (item) => fresh.states?.get(item.id)?.working,
      );
      return {
        ...pin,
        working,
        // A reply shows as unread with the version, or when the turn is over.
        fresh: !working && !!pin.items?.some((item) => fresh.isFresh(item.id)),
      };
    }),
    open: openPin,
    pick: (locator) => {
      if (marks.relocating || !member || !isDesignPlace(locator))
        marks.pick(locator);
      else if (!old) {
        // A part that already has a comment waiting opens that one.
        const there = [...waiting]
          .reverse()
          .find(
            (each) =>
              !each.reply &&
              !each.gone &&
              isDesignPlace(each.locator) &&
              partKey(each.locator) === partKey(locator),
          );
        if (there) show(there);
        else
          openAt(locator, {
            artifact_id: artifactId,
            version_id: versionId,
            discussion_id: null,
            spot: { member, locator },
            words: "",
            note: false,
          });
      }
    },
  };

  const context: CanvasComments = {
    artifactId,
    versionId,
    design,
    writable: !!marks && !old,
    waiting,
    held: heldBeside(waiting, send.held),
    open,
    send,
    questions,
    answer: (question, words) => send.send([], words, undefined, question),
    removed,
    forget: () => setRemoved(null),
    reload,
    openPin,
    listing,
    list,
    unlist,
    old,
    states: fresh.states,
    show,
    close,
    reword,
    remove,
    undo,
    sendAll,
  };
  return {
    context,
    marks:
      old && marks
        ? { ...marks, pins: merged!.pins, open: merged!.open }
        : merged,
  };
}
