/** Follows what the shown version changed: which screens look different, and how. */
import { useEffect, useMemo, useRef, useState } from "react";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { artifactDesign, type DesignChanges } from "@/lib/api/artifact-design";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { designPictures } from "@/lib/api/design-picture";
import { designRequests, type DesignRequest } from "@/lib/api/design-requests";
import { useWorkspaceChange } from "@/lib/workspace-change";
import type { FileLocator } from "@/lib/api/bindings/FileLocator";
import { placeDestination } from "../design-comments";
import { destinationsOf } from "../design-model";
import { useDesignPreview } from "../use-design";
import type { Changes } from "./context";
import { hideLine, isHidden } from "./hidden";

/** Wide enough to see that two pictures differ. */
const WIDTH = 400;
/** How long to wait for a picture that is not drawn yet, and how often. */
const AGAIN_MS = 2_000;
const TRIES = 15;

type Verdict = "different" | "same" | "unsure";

/** A pin of this version or an earlier one, and the open comments it holds. */
export type Asked = { locator: FileLocator; ids: string[] };

/** The comments that were sent to make this version. */
const sentComments = (requests: DesignRequest[], versionId: string) =>
  requests
    .filter((each) => each.result?.version_id === versionId)
    .flatMap((each) => each.comments);

/**
 * A later request ended with nothing new, so what this version did has been said:
 * one sent after the request that made it, or one that looked at it.
 */
function overtaken(requests: DesignRequest[], versionId: string) {
  const ids = requests.map((each) => each.result?.version_id);
  const made = ids.lastIndexOf(versionId);
  return requests.some(
    ({ state, result, version_id }, at) =>
      (version_id === versionId || (made >= 0 && at > made)) &&
      (state === "stopped" ||
        state === "unanswered" ||
        (state === "answered" && result?.number == null)),
  );
}

/** The screens those comments are on. */
const screensOf = (sent: Set<string>, pins: Asked[]) =>
  new Set(
    pins.flatMap((pin) =>
      pin.locator.kind === "design" && pin.ids.some((id) => sent.has(id))
        ? [placeDestination(pin.locator)]
        : [],
    ),
  );

/** The screens of the canvas that are on the glass now. */
export const inSight = () =>
  new Set(
    [...document.querySelectorAll<HTMLElement>("[data-screen]")]
      .filter((each) => {
        const box = each.getBoundingClientRect();
        return (
          box.width > 0 &&
          box.right > 0 &&
          box.bottom > 0 &&
          box.left < window.innerWidth &&
          box.top < window.innerHeight
        );
      })
      .map((each) => each.dataset.screen),
  );

/** Compares one screen's two pictures, once both are drawn. */
async function compare(
  artifactId: string,
  versions: [string, string],
  screen: string,
  live: () => boolean,
): Promise<Verdict> {
  const dark = document.documentElement.dataset.theme === "dark";
  for (let tries = 0; tries < TRIES && live(); tries++) {
    const answers = await Promise.all(
      versions.map((versionId) =>
        designPictures.take({
          artifactId,
          versionId,
          screen,
          width: WIDTH,
          dark,
        }),
      ),
    );
    if (answers.some((answer) => answer.status === "unavailable")) break;
    const [before, after] = answers;
    if (before!.status === "ready" && after!.status === "ready")
      return before!.url === after!.url ? "same" : "different";
    await new Promise((done) => setTimeout(done, AGAIN_MS));
  }
  return "unsure";
}

export function useChanges({
  artifactId,
  versionId,
  design,
  session,
  old: looksBack,
  pins,
}: {
  artifactId: string;
  versionId: string;
  design: ArtifactDesign | null;
  session: HtmlPreviewSession | null;
  /** An older version is on screen: nothing is new there. */
  old: boolean;
  /** The open comments, which say what was asked about. */
  pins: Asked[] | undefined;
}): Changes | null {
  const key = `${artifactId}/${versionId}`;
  const [read, setRead] = useState<{
    key: string;
    value: DesignChanges | null;
  }>();
  const [closed, setClosed] = useState<string>();
  const hidden = closed === versionId || isHidden(versionId);
  // Nothing is asked about a version whose list of screens cannot be used.
  const listed = !!design;
  useEffect(() => {
    if (looksBack || hidden || !listed) return;
    let wanted = true;
    artifactDesign.changes(artifactId, versionId).then(
      (value) => wanted && setRead({ key, value }),
      // Without an answer there is nothing to say.
      () => {},
    );
    return () => {
      wanted = false;
    };
  }, [artifactId, versionId, key, looksBack, hidden, listed]);
  const found = read?.key === key ? read.value : null;
  // The person's own saves are no news to them.
  const changes = !looksBack && !hidden && found?.by ? found : null;
  const base = changes?.comparable ? changes.base_version_id : null;

  const { preview } = useDesignPreview(artifactId, base);
  // The one before stays up while another is read; it is not the base.
  const atBase = preview.state === "open" && preview.versionId === base;
  const oldDesign =
    atBase && preview.status.status === "ready" ? preview.status.design : null;
  const oldSession = atBase ? preview.session : null;

  const [verdicts, setVerdicts] = useState<Record<string, Verdict>>({});
  const maybe = changes?.maybe.join("\n") ?? "";
  const readPins = useRef(pins ?? []);
  useEffect(() => {
    readPins.current = pins ?? [];
  });
  useEffect(() => {
    if (!base || !maybe) return;
    let live = true;
    void (async () => {
      const sent = await designRequests.list(artifactId).then(
        ({ requests }) =>
          new Set(
            sentComments(requests, versionId).map((each) => each.discussion_id),
          ),
        () => new Set<string>(),
      );
      const left = maybe.split("\n");
      // One at a time, behind the pictures the canvas itself asks for: those
      // asked about first, then those in sight.
      while (live && left.length) {
        const asked = screensOf(sent, readPins.current);
        const seen = inSight();
        const found = [asked, seen]
          .map((wanted) => left.findIndex((each) => wanted.has(each)))
          .find((at) => at >= 0);
        const [id] = left.splice(found ?? 0, 1) as [string];
        const verdict = await compare(
          artifactId,
          [base, versionId],
          id,
          () => live,
        ).catch(() => "unsure" as const);
        if (!live) return;
        setVerdicts((now) => ({ ...now, [`${versionId}/${id}`]: verdict }));
      }
    })();
    return () => {
      live = false;
    };
  }, [artifactId, versionId, base, maybe]);

  // Which comments the version answered; a reply can arrive after the version.
  const [replied, setReplied] = useState<{
    key: string;
    ids: string[];
    over: boolean;
  }>();
  const revision = useWorkspaceChange();
  const news = !!changes;
  useEffect(() => {
    if (!news) return;
    let wanted = true;
    designRequests.list(artifactId).then(
      ({ requests }) =>
        wanted &&
        setReplied({
          key,
          ids: sentComments(requests, versionId)
            .filter((each) => each.reply_entry_id)
            .map((each) => each.discussion_id),
          over: overtaken(requests, versionId),
        }),
      () => wanted && setReplied({ key, ids: [], over: false }),
    );
    return () => {
      wanted = false;
    };
  }, [artifactId, versionId, key, news, revision]);

  const [before, setBefore] = useState(false);
  const [flash, setFlash] = useState(true);
  // The canvas stays while versions change: each one starts from Now.
  const [shownFor, setShownFor] = useState(versionId);
  if (shownFor !== versionId) {
    setShownFor(versionId);
    setBefore(false);
    setFlash(true);
  }
  const [here, setHere] = useState<string | null>(null);
  // Outlines stay until the person does something.
  const active = !!changes;
  useEffect(() => {
    if (!active) return;
    const done = () => setFlash(false);
    const events = ["pointerdown", "keydown", "wheel"] as const;
    for (const type of events) window.addEventListener(type, done, true);
    return () => {
      for (const type of events) window.removeEventListener(type, done, true);
    };
  }, [active]);

  const destinations = useMemo(
    () => (design ? destinationsOf(design) : null),
    [design],
  );
  const oldDestinations = useMemo(
    () => (oldDesign ? destinationsOf(oldDesign) : new Map()),
    [oldDesign],
  );
  const different = useMemo(() => {
    if (!changes || !destinations) return [];
    const certain = new Set([...changes.added, ...changes.changed]);
    return [...destinations.values()]
      .filter(
        ({ id }) =>
          certain.has(id) || verdicts[`${versionId}/${id}`] === "different",
      )
      .map(({ id, title }) => ({ id, title }));
  }, [changes, destinations, verdicts, versionId]);
  const pictures = useMemo(
    () => (base ? { artifactId, versionId: base } : null),
    [artifactId, base],
  );

  if (!changes || !destinations) return null;
  const open = new Set(pins?.flatMap((pin) => pin.ids));
  const answered =
    replied?.key === key
      ? [...new Set(replied.ids)].filter((id) => open.has(id))
      : [];
  const outcomes = changes.maybe.map((id) => verdicts[`${versionId}/${id}`]);
  // Nothing is said until it is known that no later request ended.
  const over = replied?.key !== key || replied.over;
  return {
    changes,
    different,
    compared: outcomes.every(Boolean),
    unsure: outcomes.includes("unsure"),
    old: pictures && {
      session: oldSession,
      pictures,
      destinations: oldDestinations,
    },
    session,
    by: changes.by!,
    answered,
    over,
    // The line holds the way back, so nothing stays on Before without it.
    before: before && !over,
    setBefore,
    flash,
    setFlash,
    here,
    setHere,
    hide: () => {
      hideLine(versionId);
      setClosed(versionId);
      setBefore(false);
    },
  };
}
