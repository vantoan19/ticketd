/** What the open discussion draws on the preview, and what it learns about it. */
import { createContext, type ReactNode } from "react";
import type { HtmlPlacing } from "@/features/attachments/HtmlStage";
import type { PdfPlacing } from "@/features/attachments/PdfStage";
import type { MediaPlacing } from "@/features/discussions/media-player";
import type { PreviewPlaceKind } from "@/features/discussions/use-preview-places";

export type PreviewFacts = {
  /** The File name the facts are about. */
  member: string;
  picture: boolean;
  places: PreviewPlaceKind | null;
};

export type PreviewDiscussion = {
  onFacts: (facts: PreviewFacts) => void;
  overlay?: ReactNode;
  pdf?: PdfPlacing | undefined;
  html?: HtmlPlacing | undefined;
  media?: MediaPlacing | undefined;
};

export const PreviewDiscussionContext = createContext<PreviewDiscussion | null>(
  null,
);
