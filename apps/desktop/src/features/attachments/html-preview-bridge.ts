import {
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  type RefObject,
} from "react";
import { z } from "zod";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { HtmlStep } from "@/lib/api/bindings/HtmlStep";

export type HtmlPreviewMetrics = {
  width: number;
  height: number;
  viewportWidth: number;
  clientWidth: number;
  shrinkRevision: number;
  rightEdgeBoxes?: number;
  fitsConstrainedWidth?: boolean;
  canvas?: { documentId: string; color: string };
};
export type HtmlPreviewFindResult = {
  total: number;
  current: number;
  rect?: { left: number; top: number; right: number; bottom: number };
};

/** A place in a report, as its bridge names it. All of it is the report's own text. */
export type HtmlPlace = {
  /** What was done on the page before the place was picked. */
  steps?: HtmlStep[];
  selector: string;
  quote: string;
  heading: string;
  excerpt: string;
};

/** An element of a Design's page, by its box in the page's own pixels. */
export type HtmlPreviewElement = {
  selector: string;
  words: string;
  /** What a person would call it, such as "Pay button". */
  name?: string | undefined;
  /** A picture: it can be asked to have another size. */
  picture?: boolean | undefined;
  /** A card or a panel: it can be asked to have another size. */
  box?: boolean | undefined;
  control: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
};

/** A part of a Design's page: what it is and says, how it looks, and where. */
export type HtmlPreviewPart = {
  tag: string;
  words: string;
  look: string;
  x: number;
  y: number;
  width: number;
  height: number;
  /** The part it sits in, by its place in the list; -1 for none. */
  parent: number;
};

type FindDirection = -1 | 0 | 1;
type FindCommand =
  | { type: "find"; query: string; direction: FindDirection }
  | { type: "find-refresh"; query: string }
  | { type: "find-clear" };

export type HtmlPreviewBridgeCallbacks = {
  onRequestExternalLink?: ((url: string) => void) | undefined;
  onOpenFind?: (() => void) | undefined;
  onFindResult?: ((result: HtmlPreviewFindResult) => void) | undefined;
  onEscape?: (() => void) | undefined;
  onMetrics?: ((metrics: HtmlPreviewMetrics) => void) | undefined;
  onLocation?: ((path: string, documentId: string) => void) | undefined;
  onLocationConfirmed?:
    ((path: string | undefined, documentId: string) => void) | undefined;
  onNavigate?: ((path: string) => void) | undefined;
  onPageFailure?: ((path: string) => void) | undefined;
  /** Only a Design's preview reports the page, query and fragment it is on. */
  onDestination?: ((destination: HtmlPreviewDestination) => void) | undefined;
  onPlacePicked?: ((place: HtmlPlace) => void) | undefined;
  onPlaceCancelled?: (() => void) | undefined;
  onPlaceUnavailable?: (() => void) | undefined;
  onPlaceShown?: ((found: boolean, restored?: boolean) => void) | undefined;
  /** The answer to `listElements`. */
  onElements?: ((elements: HtmlPreviewElement[]) => void) | undefined;
  /** The answer to `listParts`. */
  onParts?: ((parts: HtmlPreviewPart[]) => void) | undefined;
};

/** A place in a preview: a page with its query and fragment, without ? and #. */
export type HtmlPreviewDestination = {
  path: string;
  query: string;
  hash: string;
};

const MAX_EXTERNAL_URL_LENGTH = 8192;
const nonce = z.string();
const pagePath = z.string().min(1).max(8192);
const documentId = z.string().regex(/^[0-9a-f]{32}$/);
const dimension = z.int().positive().max(1_000_000);
const coordinate = z.number().min(-1_000_000).max(1_000_000);
const rgbChannel = "(?:[1-9]?\\d|1\\d{2}|2[0-4]\\d|25[0-5])";
const opaqueCanvasColor = z
  .string()
  .regex(new RegExp(`^rgb\\(${rgbChannel}, ${rgbChannel}, ${rgbChannel}\\)$`));
const previewMessage = z.discriminatedUnion("type", [
  z.strictObject({
    type: z.literal("open-external"),
    nonce,
    linkNonce: z.string().regex(/^[0-9a-f]{64}$/),
    url: z
      .string()
      .max(MAX_EXTERNAL_URL_LENGTH)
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
    type: z.literal("reading-position-saved"),
    nonce,
    requestId: z.int().positive(),
  }),
  z.strictObject({
    type: z.literal("metrics"),
    nonce,
    width: dimension,
    // Fit uses the width. A long document can exceed the layout width limit.
    height: z.int().positive(),
    viewportWidth: dimension,
    clientWidth: dimension,
    shrinkRevision: z.int().nonnegative().optional(),
    rightEdgeBoxes: z.int().nonnegative().optional(),
    fitsConstrainedWidth: z.boolean().optional(),
    canvas: z
      .strictObject({
        documentId,
        color: opaqueCanvasColor,
      })
      .optional()
      .catch(undefined),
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
    type: z.literal("destination-reached"),
    nonce,
    path: pagePath,
    query: z.string().max(8192),
    hash: z.string().max(8192),
    documentId,
  }),
  z.strictObject({
    type: z.literal("navigate"),
    nonce,
    path: pagePath,
  }),
  // The limits are the core's, counted in characters.
  z.strictObject({
    type: z.literal("anchor-picked"),
    nonce,
    selector: z.string().min(1).max(2000),
    quote: z.string().max(2000),
    heading: z.string().max(600),
    excerpt: z.string().max(2000),
    steps: z
      .array(
        z.strictObject({
          selector: z.string().min(1).max(2000),
          value: z.string().max(2000).optional(),
          checked: z.boolean().optional(),
        }),
      )
      .max(30)
      .optional(),
  }),
  z.strictObject({ type: z.literal("anchor-cancelled"), nonce }),
  z.strictObject({ type: z.literal("anchor-unavailable"), nonce }),
  z.strictObject({
    type: z.literal("anchor-shown"),
    nonce,
    requestId: z.int().positive(),
    found: z.boolean(),
    restored: z.boolean().optional(),
  }),
  z.strictObject({
    type: z.literal("elements"),
    nonce,
    requestId: z.int().positive(),
    items: z
      .array(
        z.strictObject({
          selector: z.string().min(1).max(2000),
          // The limit is the core's, counted in characters.
          words: z.string().max(600),
          name: z.string().max(100).optional(),
          picture: z.boolean().optional(),
          box: z.boolean().optional(),
          control: z.boolean(),
          x: coordinate,
          y: coordinate,
          width: coordinate,
          height: coordinate,
        }),
      )
      .max(400),
  }),
  z.strictObject({
    type: z.literal("parts"),
    nonce,
    requestId: z.int().positive(),
    items: z
      .array(
        z.strictObject({
          tag: z.string().max(64),
          words: z.string().max(600),
          look: z.string().max(600),
          x: coordinate,
          y: coordinate,
          width: coordinate,
          height: coordinate,
          parent: z.int().min(-1).max(1500),
        }),
      )
      .max(1500)
      // A part sits in one that was listed before it, so walking them ends.
      .refine((items) => items.every((each, at) => each.parent < at)),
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
const CANVAS_SAMPLE_INTERVAL = 500;
const READING_POSITION_TIMEOUT = 150;

function externalLinkDestination(value: string) {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return null;
  }
  const { href, protocol, hostname, username, password, pathname, search } =
    url;
  if (
    new TextEncoder().encode(href).length > MAX_EXTERNAL_URL_LENGTH ||
    /[\\\p{Cc}\p{White_Space}]|%(?![0-9a-f]{2})/iu.test(href)
  )
    return null;
  if (protocol === "https:" && hostname && !username && !password) return href;
  if (
    protocol === "mailto:" &&
    !href.startsWith("mailto:/") &&
    (pathname || search)
  )
    return href;
  return null;
}

function knownPage(session: HtmlPreviewSession, path: string) {
  return session.pages.length
    ? session.pages.includes(path)
    : session.url === session.origin + "/p/" + session.token + "/" + path;
}

export function useHtmlPreviewBridge(
  session: HtmlPreviewSession | null,
  iframe: RefObject<HTMLIFrameElement | null>,
  callbacks: HtmlPreviewBridgeCallbacks & { observeCanvas?: boolean },
) {
  const { observeCanvas } = callbacks;
  const lastExternal = useRef(-Infinity);
  const lastFind = useRef(0);
  const pendingFind = useRef<{ token: string; requestId: number } | null>(null);
  const picking = useRef<string | null>(null);
  const lastElements = useRef(0);
  const pendingElements = useRef<{ token: string; requestId: number } | null>(
    null,
  );
  const lastParts = useRef(0);
  const pendingParts = useRef<{ token: string; requestId: number } | null>(
    null,
  );
  const lastPlaceShown = useRef(0);
  const pendingShow = useRef<{ token: string; requestId: number } | null>(null);
  const lastLocationCheck = useRef(0);
  const pendingLocationCheck = useRef<{
    token: string;
    requestId: number;
  } | null>(null);
  const lastReadingCapture = useRef(0);
  const pendingReadingCapture = useRef<{
    token: string;
    requestId: number;
    finish: () => void;
  } | null>(null);
  const measureLayout = useCallback(
    (target: Window | null | undefined) => {
      if (!session) return;
      target?.postMessage(
        { type: "measure-layout", nonce: session.nonce },
        session.origin,
      );
    },
    [session],
  );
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
        // WebKitGTK can retain shell focus during a report click. The private
        // proof is issued by the report bridge for a genuine link activation.
        const now = performance.now();
        if (
          data.linkNonce !== session.linkNonce ||
          !document.hasFocus() ||
          frame.closest("[inert]") ||
          !navigator.userActivation?.isActive ||
          now - lastExternal.current < EXTERNAL_LINK_INTERVAL
        )
          return;
        const url = externalLinkDestination(data.url);
        if (!url) return;
        lastExternal.current = now;
        callbacks.onRequestExternalLink?.(url);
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
      case "reading-position-saved":
        if (
          pendingReadingCapture.current?.token === session.token &&
          pendingReadingCapture.current.requestId === data.requestId
        ) {
          pendingReadingCapture.current.finish();
        }
        break;
      case "metrics":
        if (data.clientWidth <= data.viewportWidth)
          callbacks.onMetrics?.({
            width: data.width,
            height: data.height,
            viewportWidth: data.viewportWidth,
            clientWidth: data.clientWidth,
            shrinkRevision: data.shrinkRevision ?? 0,
            ...(data.rightEdgeBoxes !== undefined && {
              rightEdgeBoxes: data.rightEdgeBoxes,
            }),
            ...(data.fitsConstrainedWidth !== undefined && {
              fitsConstrainedWidth: data.fitsConstrainedWidth,
            }),
            ...(data.canvas && { canvas: data.canvas }),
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
      case "destination-reached":
        if (knownPage(session, data.path))
          callbacks.onDestination?.({
            path: data.path,
            query: data.query,
            hash: data.hash,
          });
        break;
      case "navigate":
        if (session.pages.includes(data.path))
          callbacks.onNavigate?.(data.path);
        break;
      case "anchor-picked": {
        if (picking.current !== session.token) return;
        picking.current = null;
        const { selector, quote, heading, excerpt, steps } = data;
        callbacks.onPlacePicked?.({
          selector,
          quote,
          heading,
          excerpt,
          ...(steps && { steps: steps as HtmlStep[] }),
        });
        break;
      }
      case "anchor-cancelled":
      case "anchor-unavailable":
        if (picking.current !== session.token) return;
        picking.current = null;
        if (data.type === "anchor-cancelled") callbacks.onPlaceCancelled?.();
        else callbacks.onPlaceUnavailable?.();
        break;
      case "anchor-shown":
        if (
          pendingShow.current?.token !== session.token ||
          pendingShow.current.requestId !== data.requestId
        )
          return;
        pendingShow.current = null;
        callbacks.onPlaceShown?.(data.found, data.restored);
        break;
      case "elements":
        if (
          pendingElements.current?.token !== session.token ||
          pendingElements.current.requestId !== data.requestId
        )
          return;
        pendingElements.current = null;
        callbacks.onElements?.(data.items);
        break;
      case "parts":
        if (
          pendingParts.current?.token !== session.token ||
          pendingParts.current.requestId !== data.requestId
        )
          return;
        pendingParts.current = null;
        callbacks.onParts?.(data.items);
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

  useEffect(() => {
    if (!session || !observeCanvas) return;
    // Editing a CSS rule can change the report's scheme without changing its
    // DOM, dimensions, or media queries. Sample only while the preview is up.
    const timer = window.setInterval(() => {
      if (document.hidden) return;
      iframe.current?.contentWindow?.postMessage(
        { type: "sample-canvas", nonce: session.nonce },
        session.origin,
      );
    }, CANVAS_SAMPLE_INTERVAL);
    return () => window.clearInterval(timer);
  }, [iframe, observeCanvas, session]);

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
  function post(message: Record<string, unknown>) {
    if (!session) return;
    iframe.current?.contentWindow?.postMessage(
      { ...message, nonce: session.nonce },
      session.origin,
    );
  }
  return {
    measureLayout,
    /** Moves a Design's preview without adding to the window's history. */
    goTo: ({ path, query, hash }: HtmlPreviewDestination) => {
      if (!session) return;
      iframe.current?.contentWindow?.postMessage(
        { type: "go-to", path, query, hash, nonce: session.nonce },
        session.origin,
      );
    },
    pickPlace: () => {
      if (!session) return;
      picking.current = session.token;
      // Arrow keys and Enter are heard inside the report.
      iframe.current?.focus({ preventScroll: true });
      post({ type: "anchor-pick" });
    },
    listElements: () => {
      if (!session) return;
      const requestId = ++lastElements.current;
      pendingElements.current = { token: session.token, requestId };
      post({ type: "elements-request", requestId });
    },
    listParts: () => {
      if (!session) return;
      const requestId = ++lastParts.current;
      pendingParts.current = { token: session.token, requestId };
      post({ type: "parts-request", requestId });
    },
    stopPlace: () => {
      picking.current = null;
      post({ type: "anchor-stop" });
    },
    showPlace: ({
      selector,
      quote,
      steps,
    }: {
      selector: string;
      quote: string;
      steps?: HtmlStep[] | undefined;
    }) => {
      if (!session) return;
      const requestId = ++lastPlaceShown.current;
      pendingShow.current = { token: session.token, requestId };
      post({ type: "anchor-show", requestId, selector, quote, steps });
    },
    captureReadingPosition: () => {
      const target = iframe.current?.contentWindow;
      if (!session || !target) return;
      pendingReadingCapture.current?.finish();
      const requestId = ++lastReadingCapture.current;
      return new Promise<void>((resolve) => {
        const finish = () => {
          window.clearTimeout(timer);
          pendingReadingCapture.current = null;
          resolve();
        };
        const timer = window.setTimeout(finish, READING_POSITION_TIMEOUT);
        pendingReadingCapture.current = {
          token: session.token,
          requestId,
          finish,
        };
        target.postMessage(
          { type: "save-reading-position", nonce: session.nonce, requestId },
          session.origin,
        );
      });
    },
    restoreReadingPosition: () => {
      if (!session) return;
      iframe.current?.contentWindow?.postMessage(
        { type: "restore-reading-position", nonce: session.nonce },
        session.origin,
      );
    },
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
