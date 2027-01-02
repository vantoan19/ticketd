/**
 * What is being chosen over the canvas of a Design: a notice or a panel, and what
 * would be saved where it differs from the version on screen. The viewer under it
 * keeps its field.
 */
import { createContext, type ReactNode } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ScreenPicture } from "./use-screen-picture";

export type Proposal = {
  over: ReactNode;
  /** Drawn in the version's place. */
  shown?: {
    design: ArtifactDesign;
    session: HtmlPreviewSession | null;
    /** The selected version has actually appeared in its live screen. */
    onDisplay?: ((drawn: boolean) => void) | undefined;
    /** The picture of a screen that is a version's as it is. */
    pictureOf?: ((id: string) => ScreenPicture) | undefined;
    /** The first screen that asks something. */
    screen: string | undefined;
  };
};

export const ProposalContext = createContext<Proposal | null>(null);
