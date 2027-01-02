/**
 * The words of one live screen: shows the draft's text edits on its page, and lets a
 * double-click write new ones where they stand. The core says whether that is possible
 * before the caret appears; where it is not, the comment box takes the change.
 */
import { useContext, useEffect, useRef } from "react";
import { z } from "zod";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { DesignTextEdit, DesignWords } from "@/lib/api/design-hand";
import { CommentsContext } from "../comments/context";
import type { Destination } from "../design-model";
import type { HandBoard } from "./use-hand-canvas";

export type WordsBoard = Pick<HandBoard, "ask" | "keep">;

const found = z.object({
  type: z.literal("words-found"),
  requestId: z.number(),
  selector: z.string().optional(),
  words: z.string().optional(),
});
const done = z.object({
  type: z.literal("words-done"),
  requestId: z.number(),
  words: z.string(),
});
const answer = z.discriminatedUnion("type", [found, done]);

const WHY: Record<Extract<DesignWords, { status: "refused" }>["why"], string> =
  {
    not_text: "This page is not UTF-8 text, so it is changed with a comment.",
    not_found:
      "These words are not written as one text in the page, so they are changed with a comment.",
    repeated:
      "These words stand more than once in the page, so they are changed with a comment.",
    elsewhere:
      "This part is not certainly the one in the page’s file, so it is changed with a comment.",
  };

/** The words quoted in a comment are a line, not the whole paragraph. */
const quoted = (words: string) =>
  words.length > 80 ? `${words.slice(0, 79).trimEnd()}…` : words;

export function ScreenWords({
  session,
  frame,
  item,
  here,
  texts,
  board,
  onWriting,
}: {
  session: HtmlPreviewSession;
  frame: HTMLIFrameElement;
  item: Destination;
  here: boolean;
  texts: readonly DesignTextEdit[];
  board: WordsBoard | undefined;
  /** The caret stands in the page, which then must not be replaced. */
  onWriting: (writing: boolean) => void;
}) {
  const comments = useContext(CommentsContext);
  const latest = useRef({ here, texts, board, comments, item, onWriting });
  useEffect(() => {
    latest.current = { here, texts, board, comments, item, onWriting };
  });
  const post = useRef<(message: object) => void>(() => {});
  useEffect(() => {
    post.current = (message) =>
      frame.contentWindow?.postMessage(
        { ...message, nonce: session.nonce },
        session.origin,
      );
  }, [frame, session]);

  // Each time the page loads, and each time the draft says something else.
  const shown = useRef(false);
  useEffect(() => {
    const apply = () => {
      const edits = latest.current.texts.map(({ address, from, to }) => ({
        selector: address,
        from,
        to,
      }));
      if (!edits.length && !shown.current) return;
      shown.current = edits.length > 0;
      post.current({ type: "words-apply", edits });
    };
    apply();
    frame.addEventListener("load", apply);
    return () => frame.removeEventListener("load", apply);
  }, [frame, texts]);

  useEffect(() => {
    // A frame that was replaced is no longer anywhere.
    const page = frame.parentElement;
    if (!page) return;
    let request = 0;
    /** The screen was open when the double-click started. */
    let wasHere = false;
    let asked: ((words: z.infer<typeof found>) => void) | null = null;
    let written: ((words: string) => void) | null = null;
    const listen = (event: MessageEvent<unknown>) => {
      if (
        event.source !== frame.contentWindow ||
        event.origin !== session.origin ||
        (event.data as { nonce?: unknown } | null)?.nonce !== session.nonce
      )
        return;
      const data = answer.safeParse(event.data).data;
      if (!data || data.requestId !== request) return;
      if (data.type === "words-found") asked?.(data);
      else written?.(data.words);
    };

    const rest = () => {
      written = null;
      if (page.hasAttribute("data-writing")) latest.current.onWriting(false);
      page.removeAttribute("data-writing");
      frame.setAttribute("inert", "");
      frame.setAttribute("aria-hidden", "true");
    };
    /** Puts the caret in the page and keeps what is written there. */
    const write = (
      selector: string,
      words: string,
      answered: Extract<DesignWords, { status: "editable" }>,
    ) => {
      latest.current.comments?.close();
      // The screen as it was when the writing began.
      const screen = latest.current.item.id;
      latest.current.onWriting(true);
      page.setAttribute("data-writing", "");
      frame.removeAttribute("inert");
      frame.removeAttribute("aria-hidden");
      written = (to) => {
        rest();
        if (to !== words)
          latest.current.board?.keep([
            {
              kind: "text",
              screen,
              file: answered.file,
              from: words,
              to,
              address: selector,
              digest: answered.digest,
            },
          ]);
      };
      frame.focus({ preventScroll: true });
      post.current({
        type: "words-edit",
        requestId: request,
        selector,
        words,
      });
    };

    const start = (x: number, y: number) => {
      const { board } = latest.current;
      if (!board || written) return;
      request += 1;
      asked = ({ selector, words }) => {
        asked = null;
        if (!selector || !words) return;
        void board
          .ask(latest.current.item.id, words, selector)
          .then((answered) => {
            if (answered.status === "editable")
              return write(selector, words, answered);
            latest.current.comments?.reword(
              `Change “${quoted(words)}” to `,
              WHY[answered.why],
            );
          });
      };
      post.current({ type: "words-at", requestId: request, x, y });
    };

    const pressed = (event: globalThis.MouseEvent) => {
      if (event.detail <= 1) wasHere = latest.current.here;
    };
    const doubled = (event: globalThis.MouseEvent) => {
      if (!wasHere || !latest.current.here) return;
      const box = frame.getBoundingClientRect();
      const scale = box.width / latest.current.item.screen.width || 1;
      start(
        (event.clientX - box.left) / scale,
        (event.clientY - box.top) / scale,
      );
    };
    // The keyboard: the comment surface names the part it is on.
    const keyed = (event: Event) => {
      wasHere = true;
      const { x, y } = (event as CustomEvent<{ x: number; y: number }>).detail;
      start(x, y);
    };
    // Says that a double-click here writes.
    page.setAttribute("data-words", "");
    window.addEventListener("message", listen);
    page.addEventListener("pointerdown", pressed, true);
    page.addEventListener("dblclick", doubled);
    page.addEventListener("design-write", keyed);
    return () => {
      page.removeAttribute("data-words");
      window.removeEventListener("message", listen);
      page.removeEventListener("pointerdown", pressed, true);
      page.removeEventListener("dblclick", doubled);
      page.removeEventListener("design-write", keyed);
      rest();
    };
    // The list is read anew with every change of the Workspace: only another
    // screen ends what is being written.
  }, [frame, session, item.id]);

  return null;
}
