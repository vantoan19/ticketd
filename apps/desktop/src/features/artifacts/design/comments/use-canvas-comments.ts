/**
 * Comments on the canvas of one Design: the box beside a part, the pins of those that
 * wait, and what the field sends.
 */
import { useCallback, useMemo, useRef, useState } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import type { PlaceMark, PlaceMarks } from "../../preview-discussion";
import { placeDestination, type DesignPlace } from "../design-comments";
import { destinationsOf } from "../design-model";
import type { BoxSide } from "./CommentBox";
import type { CanvasComments, OpenBox } from "./context";
import { isDesignPlace, partKey } from "./part";
import { toSend, useSend } from "./use-send";
import { useWaiting } from "./use-waiting";

/** The room a box takes, on the glass. */
const BOX = { width: 340, height: 180 };

/** Which way the box has room to grow from this part, as the screen stands now. */
function sideFor(place: DesignPlace): BoxSide {
  const id = placeDestination(place);
  const page = [...document.querySelectorAll<HTMLElement>("[data-screen]")]
    .filter((screen) => screen.dataset.screen === id)
    .flatMap((screen) => [...screen.querySelectorAll(".design-screen-page")])
    .map((each) => ({
      page: each.getBoundingClientRect(),
      canvas: each.closest(".design-canvas")?.getBoundingClientRect(),
    }))
    .find(({ page }) => page.width > 0);
  if (!page?.canvas) return { x: "right", y: "down" };
  const left = page.page.left + (place.x / 10_000) * page.page.width;
  const right = left + (place.width / 10_000) * page.page.width;
  const top = page.page.top + (place.y / 10_000) * page.page.height;
  const bottom = top + (place.height / 10_000) * page.page.height;
  const x =
    right + BOX.width <= page.canvas.right
      ? "right"
      : left - BOX.width >= page.canvas.left
        ? "left"
        : "under";
  const from = x === "under" ? bottom : top;
  return { x, y: from + BOX.height > page.canvas.bottom ? "up" : "down" };
}

/** The waiting comments as pins, together with the shared ones at the same part. */
function pinsWith(
  shared: PlaceMark[],
  waiting: DesignWaiting[],
  current: string | null,
): PlaceMark[] {
  const pins = new Map<string, PlaceMark>();
  for (const pin of shared)
    pins.set(isDesignPlace(pin.locator) ? partKey(pin.locator) : pin.id, pin);
  let number = Math.max(0, ...shared.map((pin) => pin.number));
  for (const each of waiting) {
    if (!isDesignPlace(each.locator) || each.gone) continue;
    const key = partKey(each.locator);
    const there = pins.get(key);
    pins.set(key, {
      // A shared pin still leads to its Discussion.
      id: there && !there.waits ? there.id : each.discussion_id,
      number: there?.number ?? ++number,
      locator: each.locator,
      count: (there?.count ?? 0) + 1,
      current: !!there?.current || each.discussion_id === current,
      waits: !there || there.waits === true,
    });
  }
  return [...pins.values()];
}

export function useCanvasComments({
  artifactId,
  versionId,
  member,
  design,
  marks,
  old,
}: {
  artifactId: string;
  versionId: string;
  member: string | undefined;
  design: ArtifactDesign | null;
  marks: PlaceMarks | undefined;
  /** An older version is on screen: it can be read, not commented on. */
  old: boolean;
}): { context: CanvasComments; marks: PlaceMarks | undefined } {
  // Read only where comments are, and only for a Design that has a canvas.
  const read = marks && design ? artifactId : null;
  const { waiting, reload } = useWaiting(read);
  const send = useSend(read, versionId);
  const [open, setOpen] = useState<OpenBox | null>(null);
  const [removed, setRemoved] = useState<DesignWaiting | null>(null);
  const [sheet, setSheet] = useState<HTMLElement | null>(null);
  const opening = useRef(0);
  const destinations = useMemo(
    () => (design ? destinationsOf(design) : null),
    [design],
  );

  const openAt = useCallback(
    (place: DesignPlace, start: OpenBox["start"]) => {
      const destination = destinations?.get(placeDestination(place));
      if (!destination) return;
      setRemoved(null);
      setOpen({
        key: ++opening.current,
        destination,
        place,
        side: sideFor(place),
        start,
      });
    },
    [destinations],
  );
  const show = useCallback(
    (each: DesignWaiting) => {
      if (old || !isDesignPlace(each.locator)) return;
      openAt(each.locator, {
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
  const sendAll = async () => {
    const now = await designWaiting.list(artifactId);
    const sent = await send.send(toSend(now).map((each) => each.discussion_id));
    reload();
    return sent;
  };

  const current = open?.start.discussion_id ?? null;
  const merged = useMemo<PlaceMarks | undefined>(() => {
    if (!marks) return undefined;
    return {
      ...marks,
      pins: pinsWith(marks.pins, waiting, current),
      open: (id) => {
        const each = waiting.find((one) => one.discussion_id === id);
        if (each) show(each);
        else marks.open(id);
      },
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
  }, [
    marks,
    waiting,
    current,
    show,
    member,
    old,
    openAt,
    artifactId,
    versionId,
  ]);

  const context: CanvasComments = {
    artifactId,
    waiting,
    open,
    send,
    removed,
    reload,
    sheet,
    setSheet,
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
