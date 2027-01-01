/** What the screens and the line share about the new version. */
import { createContext } from "react";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { DesignChanges } from "@/lib/api/artifact-design";
import type { Destination } from "../design-model";
import type { PictureSource } from "../canvas/use-screen-picture";

export type Changes = {
  changes: DesignChanges;
  /** Screens and states that were added or look different, in reading order. */
  different: { id: string; title: string }[];
  /** False while pictures are still being compared. */
  compared: boolean;
  /** A screen could not be compared, so nothing says they all look alike. */
  unsure: boolean;
  /** The version before, for Before and the outlines. */
  old: {
    session: HtmlPreviewSession | null;
    pictures: PictureSource;
    destinations: Map<string, Destination>;
  } | null;
  session: HtmlPreviewSession | null;
  by: string;
  /** A later request has ended without a version: this one's line is past. */
  over: boolean;
  /** Comments the version answered that are still open. */
  answered: string[];
  before: boolean;
  setBefore: (before: boolean) => void;
  /** Outlines stand on the open screen. */
  flash: boolean;
  setFlash: (flash: boolean) => void;
  /** The open screen, as the screens themselves tell it. */
  here: string | null;
  setHere: (id: string | null) => void;
  hide: () => void;
};

export const ChangesContext = createContext<Changes | null>(null);
