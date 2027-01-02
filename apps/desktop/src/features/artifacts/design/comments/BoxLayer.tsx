/** The open box and the outline of its part, on the canvas in canvas units. */
import { memo, useRef, useContext, useEffect, useState } from "react";
import { useBackLayer } from "@/lib/back-layers";
import { designWaiting } from "@/lib/api/design-waiting";
import type { CommentState } from "../../discussion/design-states";
import type { PlacedScreen } from "../canvas/arrange";
import { CanvasContext } from "../canvas/canvas-context";
import { CommentBox } from "./CommentBox";
import { CommentsContext, type CanvasComments, type OpenBox } from "./context";
import { PartOutline } from "./PartOutline";
import { registerBox } from "./open-boxes";
import { boxOf, nameSide, resizable, union } from "./part";
import { useDraft } from "./use-draft";
import { useSeat } from "./use-seat";
import { toSend } from "./use-send";
import { ThreadBox } from "./ThreadBox";
import { travel } from "./travel";

/** What to say over a comment; the version on screen goes without saying. */
const said = (state: CommentState | undefined, versionId: string) =>
  state && state.answeredIn !== versionId ? state.words : null;

/** Somebody is at the box: the keys are in it, or words are. */
const written = (box: HTMLElement | null) =>
  !!box &&
  (box.contains(document.activeElement) ||
    [...box.querySelectorAll("textarea")].some((each) => each.value.trim()));

function Box({
  comments,
  open,
  screen,
}: {
  comments: CanvasComments;
  open: OpenBox;
  screen: PlacedScreen;
}) {
  const draft = useDraft(open.start, comments.reload);
  const { close, send, artifactId } = comments;
  useBackLayer(true, close);
  const handle = useRef(draft);
  useEffect(() => {
    handle.current = draft;
  });
  const thread = open.thread;
  useEffect(
    () =>
      registerBox({
        artifactId,
        keep: () => handle.current.keep(),
        left: (ids) => {
          const id = thread ?? handle.current.keptId();
          if (id && ids.includes(id)) void handle.current.close().then(close);
        },
      }),
    [artifactId, thread, close],
  );
  // A box opened from the line takes the canvas to its screen.
  const goTo = useRef(useContext(CanvasContext)?.open);
  const target = open.travel ? open.destination.id : null;
  useEffect(() => {
    if (target) goTo.current?.(target);
  }, [target]);
  const [element, setElement] = useState<HTMLDivElement | null>(null);
  // A press anywhere else on the canvas closes the box; its words wait.
  useEffect(() => {
    const press = (event: PointerEvent) => {
      const target = event.target as Element;
      if (
        target.closest("[data-box-part], [data-radix-popper-content-wrapper]")
      )
        return;
      const canvas = element?.closest(".design-viewer");
      if (canvas && target.closest(".design-viewer") === canvas) close();
    };
    document.addEventListener("pointerdown", press, true);
    return () => document.removeEventListener("pointerdown", press, true);
  }, [close, element]);

  const { place, destination } = open;
  const part = boxOf(place, destination);
  const held = comments.waiting.find(
    (each) => each.discussion_id === open.start.discussion_id,
  );
  const [pulling, setPulling] = useState(false);
  const area = !place.selector && place.words === "Area";
  // While an edge is pulled, the box stays where it was.
  const [wishAtRest, setWishAtRest] = useState(draft.wish);
  if (!pulling && wishAtRest !== draft.wish) setWishAtRest(draft.wish);
  const shown = wishAtRest ? union(part, { ...part, ...wishAtRest }) : part;
  // A thread is about something already said, so the ring does not name it.
  const named = !area && !wishAtRest && !open.thread;
  // A box under the part keeps clear of the label there: the name, or the wished size.
  const under =
    !open.thread && !area && nameSide(part, [], destination.screen) === "under";
  useSeat(element, screen, shown, under);

  // A version that arrives closes a box only if nobody writes in it. One you walk
  // back to takes no words, so the box goes with the version it was on.
  const begun = useRef(comments.versionId);
  const { versionId, old } = comments;
  useEffect(() => {
    if (begun.current === versionId) return;
    begun.current = versionId;
    if (old || !written(element)) close();
  }, [versionId, old, element, close]);

  const add = async () => {
    const id = await draft.flush();
    if (!id) return;
    if (draft.note) {
      await designWaiting.note(id);
      comments.reload();
    }
    await draft.close();
    // A note is said now; a comment goes to wait at the field.
    if (!draft.note) {
      const ring = document.querySelector(".design-outline");
      travel(
        ring?.getBoundingClientRect() ?? null,
        ring?.closest(".design-canvas") ?? null,
      );
    }
    close();
  };
  const sendNow = async () => {
    if (!(await draft.flush())) return;
    if (await comments.sendAll()) {
      await draft.close();
      close();
    }
  };
  const bin = async () => {
    const id = await draft.close();
    close();
    if (id) await comments.remove(id);
  };

  const others = toSend(comments.waiting).filter(
    (each) => each.discussion_id !== draft.id,
  ).length;
  const box = open.thread ? (
    <ThreadBox
      ref={setElement}
      id={open.thread}
      question={comments.questions.find(
        (each) => each.discussion_id === open.thread,
      )}
      onAnswer={(question, words) => comments.answer(question, words)}
      name={place.words || place.title}
      draft={draft}
      pulling={pulling}
      send={send}
      waiting={others}
      replying={!!held}
      sending={held?.sending ?? null}
      state={said(comments.states?.get(open.thread), comments.versionId)}
      old={comments.old}
      onAdd={() => void add()}
      onSend={() => void sendNow()}
      onDelete={() => void bin()}
      onClose={close}
    />
  ) : (
    <CommentBox
      ref={setElement}
      name={place.words || place.title}
      why={open.why}
      draft={draft}
      pulling={pulling}
      send={send}
      waiting={others}
      existing={!!open.start.revision}
      sending={held?.sending ?? null}
      gone={held?.gone ?? false}
      old={comments.old}
      onAdd={() => void add()}
      onSend={() => void sendNow()}
      onDelete={() => void bin()}
      onClose={close}
    />
  );
  return (
    <>
      <div
        className="design-outline-at"
        style={{ left: screen.x, top: screen.y }}
      >
        <PartOutline
          part={part}
          wish={draft.wish}
          screen={destination.screen}
          area={area}
          name={named ? place.words || undefined : undefined}
          side={nameSide(part, [], destination.screen)}
          onWish={
            resizable(place) && !held?.sending && !open.thread
              ? draft.resize
              : undefined
          }
          onPulling={setPulling}
        />
      </div>
      {box}
    </>
  );
}

export const BoxLayer = memo(function BoxLayer({
  screens,
}: {
  screens: PlacedScreen[];
}) {
  const comments = useContext(CommentsContext);
  const open = comments?.open;
  const found = open && screens.find(({ id }) => id === open.destination.id);
  // A newer version may not have the screen: the box stays where it was.
  const [stood, setStood] = useState<{ key: number; screen: PlacedScreen }>();
  if (open && found && (stood?.key !== open.key || stood.screen !== found))
    setStood({ key: open.key, screen: found });
  const screen =
    found ?? (open && stood?.key === open.key ? stood.screen : undefined);
  if (!comments || !open || !screen) return null;
  return <Box key={open.key} comments={comments} open={open} screen={screen} />;
});
