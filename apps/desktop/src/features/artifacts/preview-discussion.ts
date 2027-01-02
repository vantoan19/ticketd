/** What the open discussion draws on the preview, and what it learns about it. */
import { createContext, type ReactNode } from "react";
import type { DesignQuestion } from "@/lib/api/design-questions";
import type { WorkJob } from "./design/work/context";
import type { HtmlPlacing } from "@/features/attachments/HtmlStage";
import type { PdfPlacing } from "@/features/attachments/PdfStage";
import type { MediaPlacing } from "@/features/discussions/media-player";
import type { TimeSpan } from "@/features/discussions/media-time";
import type { PreviewPlaceKind } from "@/features/discussions/use-preview-places";
import type { FileLocator } from "@/lib/api/discussions";

/** A commented place on the version and member on screen, or the one that is read. */
export type PlaceMark = {
  id: string;
  number: number;
  locator: FileLocator;
  /** Open comments there. */
  count: number;
  /** The one the list or thread is on. */
  current: boolean;
  /** Everything said there still waits to be sent. */
  waits?: boolean;
  /** An Agent answered there and you have not read it. */
  fresh?: boolean;
  /** A turn works on a comment there now. */
  working?: boolean;
  /** An Agent asks there; its mark stands in place of the number. */
  asker?: string;
  /** Each comment there, for a list when there are several. */
  items?: { id: string; words: string; number?: number }[];
};

/** An open comment made on an earlier version of the member on screen. */
export type OlderPin = PlaceMark & {
  /** The version it was made on. */
  versionId: string;
  versionNumber: number;
  /** The comments there. */
  ids: string[];
  items: { id: string; words: string }[];
};

/** Comments on exact places, for a Design, a deck or a workbook. */
export type PlaceMarks = {
  pins: PlaceMark[];
  /** Comments of earlier versions, which may be at home on this one too. */
  older?: OlderPin[] | undefined;
  /** Reads the comments at a pin. */
  open: (id: string) => void;
  /** Comments on a picked place, or moves the waiting comment there. */
  pick: (locator: FileLocator) => void;
  /** A comment waits for a new place. */
  relocating: boolean;
  cancel: () => void;
};

export type PreviewFacts = {
  /** Set by the viewers whose places are a Design's, a deck's or a workbook's. */
  exact?: "design" | "slide" | "cells" | undefined;
  /** The File name the facts are about. */
  member: string;
  picture: boolean;
  places: PreviewPlaceKind | null;
};

/** What an Agent does now, by the Chat it does it in. */
export type AtWork = ReadonlyMap<
  string,
  {
    words: string;
    since: WorkJob["since"];
    /** Absent where the field under the conversation has Stop itself. */
    stop: (() => void) | undefined;
  }
>;

export type Answerer = (
  question: DesignQuestion,
  words: string,
) => Promise<boolean>;

export type PreviewDiscussion = {
  /** Where the canvas puts its own way to answer a question, for the conversation. */
  setAnswerer?: (answerer: Answerer | null) => void;
  /** Told who is at work on the Design on the canvas. */
  onDoing?: (atWork: AtWork) => void;
  /** Where the canvas's field stands while a Design's conversation is open. */
  fieldPlace?: HTMLElement | null;
  /** A covering Discussion leaves the canvas where it was underneath. */
  coversCanvas?: boolean;
  /** A comment the conversation asks the canvas to open; `n` tells asks apart. */
  ask?: {
    id: string;
    n: number;
    /** The version to open it on, and where it was made. */
    at?: { on: string; versionId: string; locator: FileLocator };
  } | null;
  /** Told that its part is not on that version. */
  onMissing?: (n: number) => void;
  /** Shows a comment on the version it was made on, open at its pin. */
  showOriginal?: (discussionId: string) => void;
  /** Moves a comment by hand to a part of the newest version. */
  moveTo?: { number: number; run: (discussionId: string) => void } | undefined;
  /** Told that it is open. */
  onAsked?: () => void;
  /** Told which comment the canvas has open. */
  onCurrent?: (discussionId: string | null) => void;
  onFacts: (facts: PreviewFacts) => void;
  marks?: PlaceMarks | undefined;
  overlay?: ReactNode;
  /** Picking a place on the picture, from the bar under it. */
  pin?: { picking: boolean; toggle: () => void } | undefined;
  pdf?: PdfPlacing | undefined;
  html?: HtmlPlacing | undefined;
  media?: MediaPlacing | undefined;
  /** Drafts a comment on a moment or range of the recording on screen. */
  markTime?: ((span: TimeSpan) => void) | undefined;
};

export const PreviewDiscussionContext = createContext<PreviewDiscussion | null>(
  null,
);
