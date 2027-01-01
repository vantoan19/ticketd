/**
 * What is being chosen over the canvas of a Design: a notice or a panel, and what
 * would be saved where it differs from the version on screen. The viewer under it
 * keeps its field.
 */
import { createContext, type ReactNode } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { HtmlPreviewSession } from "@/lib/api/attachments";

export type Proposal = {
  over: ReactNode;
  /** Drawn in the version's place. */
  shown?: {
    design: ArtifactDesign;
    session: HtmlPreviewSession | null;
    /** The first screen that asks something. */
    screen: string | undefined;
  };
};

export const ProposalContext = createContext<Proposal | null>(null);
