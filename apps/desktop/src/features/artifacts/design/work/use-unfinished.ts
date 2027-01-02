/**
 * The new and changed screens of the unfinished version an Agent writes, to be shown
 * on the canvas of the version it started from.
 */
import { useContext, useMemo } from "react";
import { artifactAttemptRead } from "../../writing/writing-reads";
import {
  useAttemptPreview,
  type DeliveredScreens,
} from "../../writing/use-attempt-preview";
import { artifactAttempts } from "@/lib/api/artifact-attempts";
import { skip, useRead } from "@/lib/workspace-reads";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { FrameState } from "../design-model";
import { WorkContext } from "./context";
import type { ScreenSource } from "../canvas/use-screen-picture";

export type Unfinished = {
  /** The list of screens with those the work adds. */
  design: ArtifactDesign;
  id: string;
  delivered: DeliveredScreens;
  session: HtmlPreviewSession | null;
  /** How a screen or state stands, where the work changed it or plans it. */
  stateOf: (id: string) => FrameState | undefined;
  keyOf: (id: string) => string;
  /** Draws a screen's picture from what was handed over; null while nothing was. */
  draftOf: (id: string) => ScreenSource | null;
};

const NONE: ReadonlyMap<string, string> = new Map();

export function useUnfinishedPlay(work: Unfinished | undefined) {
  return useAttemptPreview(
    work?.id ?? "",
    work?.delivered ?? NONE,
    artifactAttempts.openPlayPreview,
  ).session;
}

export function useUnfinished(base: ArtifactDesign): Unfinished | null {
  const work = useContext(WorkContext);
  // The newest work that handed something over.
  const job = work?.jobs.filter((each) => each.handed.length > 0).at(-1);
  const detail = useRead(artifactAttemptRead, job?.attempt_id ?? skip).value;
  const current = detail?.id === job?.attempt_id ? detail : undefined;
  const delivered = useMemo(() => {
    if (!current) return NONE;
    const files = new Map(
      current.files.map((file) => [file.name, file.locator]),
    );
    return new Map(
      current.parts
        .filter((part) => part.delivered)
        .map((part) => [
          part.screen.id,
          part.files.map((name) => files.get(name)).join("\n"),
        ]),
    );
  }, [current]);
  const { session, screens, keyOf } = useAttemptPreview(
    current?.id ?? "",
    delivered,
  );
  const design = current?.design;
  return useMemo(() => {
    if (!current || !design) return null;
    const screenOf = (id: string) =>
      design.states.find((state) => state.id === id)?.screen ?? id;
    const listed = new Set(base.screens.map((screen) => screen.id));
    return {
      design,
      id: current.id,
      delivered,
      session,
      stateOf: (id) => {
        const screen = screenOf(id);
        if (screens.has(screen)) return "ready";
        if (delivered.has(screen)) return "loading";
        return listed.has(screen) ? undefined : "planned";
      },
      keyOf: (id) => keyOf(screenOf(id)),
      draftOf: (id) => {
        const contents = delivered.get(screenOf(id));
        return contents === undefined
          ? null
          : { attemptId: current.id, contents };
      },
    };
  }, [base, current, design, delivered, session, screens, keyOf]);
}
