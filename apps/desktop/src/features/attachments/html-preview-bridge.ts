import { useEffectEvent, useLayoutEffect, useRef, type RefObject } from "react";
import { z } from "zod";
import type { HtmlPreviewSession } from "@/lib/api/attachments";

export type HtmlPreviewMetrics = {
  width: number;
  height: number;
  viewportWidth: number;
  clientWidth: number;
  shrinkRevision: number;
};
export type HtmlPreviewFindResult = {
  total: number;
  current: number;
  rect?: { left: number; top: number; right: number; bottom: number };
};

type FindDirection = -1 | 0 | 1;
type FindCommand =
  | { type: "find"; query: string; direction: FindDirection }
  | { type: "find-refresh"; query: string }
  | { type: "find-clear" };

export type HtmlPreviewBridgeCallbacks = {
  onOpenExternal?: ((url: string) => void) | undefined;
  onOpenFind?: (() => void) | undefined;
  onFindResult?: ((result: HtmlPreviewFindResult) => void) | undefined;
  onEscape?: (() => void) | undefined;
  onMetrics?: ((metrics: HtmlPreviewMetrics) => void) | undefined;
  onLocation?: ((path: string, documentId: string) => void) | undefined;
  onLocationConfirmed?:
    ((path: string | undefined, documentId: string) => void) | undefined;
  onNavigate?: ((path: string) => void) | undefined;
  onPageFailure?: ((path: string) => void) | undefined;
};

const nonce = z.string();
const pagePath = z.string().min(1).max(8192);
const documentId = z.string().regex(/^[0-9a-f]{32}$/);
const dimension = z.int().positive().max(1_000_000);
const coordinate = z.number().min(-1_000_000).max(1_000_000);
const previewMessage = z.discriminatedUnion("type", [
  z.strictObject({
    type: z.literal("open-external"),
    nonce,
    url: z
      .string()
      .max(8192)
      .regex(/^(?:https:\/\/|mailto:)/i),
  }),
  z.strictObject({ type: z.literal("open-find"), nonce }),
  z.strictObject({
    type: z.literal("find-result"),
    nonce,
    requestId: z.int().positive(),
    total: z.int().nonnegative(),
    current: z.int().nonnegative(),
    rect: z
      .strictObject({
        left: coordinate,
        top: coordinate,
        right: coordinate,
        bottom: coordinate,
      })
      .refine(({ left, top, right, bottom }) => left <= right && top <= bottom)
      .optional(),
  }),
  z.strictObject({ type: z.literal("escape"), nonce }),
  z.strictObject({
    type: z.literal("metrics"),
    nonce,
    width: dimension,
    height: dimension,
    viewportWidth: dimension,
    clientWidth: dimension,
    shrinkRevision: z.int().nonnegative().optional(),
  }),
  z.strictObject({
    type: z.literal("location"),
    nonce,
    path: pagePath,
    documentId,
  }),
  z.strictObject({
    type: z.literal("location-confirmed"),
    nonce,
    path: pagePath.optional(),
    documentId,
    requestId: z.int().positive(),
  }),
  z.strictObject({
    type: z.literal("navigate"),
    nonce,
    path: pagePath,
  }),
  z.strictObject({
    type: z.literal("page-failed"),
    nonce,
    path: pagePath,
    status: z.literal("unavailable"),
  }),
]);

// Activation can stay active across several messages from one gesture.
const EXTERNAL_LINK_INTERVAL = 1000;

function knownPage(session: HtmlPreviewSession, path: string) {
  return session.pages.length
    ? session.pages.includes(path)
    : session.url === session.origin + "/p/" + session.token + "/" + path;
}

export function useHtmlPreviewBridge(
  session: HtmlPreviewSession | null,
  iframe: RefObject<HTMLIFrameElement | null>,
  callbacks: HtmlPreviewBridgeCallbacks,
) {
  const lastExternal = useRef(-Infinity);
  const lastFind = useRef(0);
  const pendingFind = useRef<{ token: string; requestId: number } | null>(null);
  const lastLocationCheck = useRef(0);
  const pendingLocationCheck = useRef<{
    token: string;
    requestId: number;
  } | null>(null);
  const receive = useEffectEvent((event: MessageEvent<unknown>) => {
    const frame = iframe.current;
    if (
      !session ||
      !frame?.contentWindow ||
      event.source !== frame.contentWindow ||
      event.origin !== session.origin
    )
      return;

    const parsed = previewMessage.safeParse(event.data);
    if (!parsed.success || parsed.data.nonce !== session.nonce) return;

    const data = parsed.data;
    const focused = () =>
      document.activeElement === frame && document.hasFocus();
    switch (data.type) {
      case "open-external": {
        // A preview script can see its nonce. The embedding document verifies
        // focus and browser activation before trusting a request to use the OS.
        const now = performance.now();
        if (
          !focused() ||
          !navigator.userActivation?.isActive ||
          now - lastExternal.current < EXTERNAL_LINK_INTERVAL
        )
          return;
        lastExternal.current = now;
        callbacks.onOpenExternal?.(data.url);
        break;
      }
      case "open-find":
        if (focused()) callbacks.onOpenFind?.();
        break;
      case "find-result":
        if (
          pendingFind.current?.token !== session.token ||
          pendingFind.current.requestId !== data.requestId ||
          data.current > data.total ||
          (data.total > 0 && data.current === 0) ||
          (data.rect && data.current === 0)
        )
          return;
        pendingFind.current = null;
        callbacks.onFindResult?.({
          total: data.total,
          current: data.current,
          ...(data.rect && { rect: data.rect }),
        });
        break;
      case "escape":
        if (focused()) callbacks.onEscape?.();
        break;
      case "metrics":
        if (data.clientWidth <= data.viewportWidth)
          callbacks.onMetrics?.({
            width: data.width,
            height: data.height,
            viewportWidth: data.viewportWidth,
            clientWidth: data.clientWidth,
            shrinkRevision: data.shrinkRevision ?? 0,
          });
        break;
      case "location":
        if (knownPage(session, data.path))
          callbacks.onLocation?.(data.path, data.documentId);
        break;
      case "location-confirmed":
        if (
          pendingLocationCheck.current?.token !== session.token ||
          pendingLocationCheck.current.requestId !== data.requestId
        )
          return;
        pendingLocationCheck.current = null;
        // A live report can be on an authored History API route. Only known
        // entries can replace the page the picker, Reload, and Retry use.
        callbacks.onLocationConfirmed?.(
          data.path && knownPage(session, data.path) ? data.path : undefined,
          data.documentId,
        );
        break;
      case "navigate":
        if (session.pages.includes(data.path))
          callbacks.onNavigate?.(data.path);
        break;
      case "page-failed":
        if (session.pages.includes(data.path))
          callbacks.onPageFailure?.(data.path);
        break;
    }
  });

  useLayoutEffect(() => {
    const listen = (event: MessageEvent<unknown>) => receive(event);
    window.addEventListener("message", listen);
    return () => window.removeEventListener("message", listen);
  }, []);

  function send(command: FindCommand) {
    const target = iframe.current?.contentWindow;
    if (!session || !target) return;
    const requestId = ++lastFind.current;
    pendingFind.current = { token: session.token, requestId };
    target.postMessage(
      { ...command, nonce: session.nonce, requestId },
      session.origin,
    );
  }
  return {
    checkLocation: () => {
      const target = iframe.current?.contentWindow;
      if (!session || !target) return;
      const requestId = ++lastLocationCheck.current;
      pendingLocationCheck.current = { token: session.token, requestId };
      target.postMessage(
        { type: "check-location", nonce: session.nonce, requestId },
        session.origin,
      );
    },
    find: (query: string, direction: FindDirection = 0) =>
      send({ type: "find", query, direction }),
    refreshFind: (query: string) => send({ type: "find-refresh", query }),
    clearFind: () => send({ type: "find-clear" }),
  };
}
