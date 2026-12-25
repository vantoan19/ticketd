import type { ComponentType } from "react";
import type { ArtifactType, ArtifactView } from "@/lib/api/artifacts";
import { DesignArtifactViewer } from "./design/DesignArtifactViewer";
import { PresentationArtifact } from "./presentation-artifact";
import { SpreadsheetArtifact } from "./spreadsheet-artifact";

export interface ArtifactViewerProps {
  view: ArtifactView;
  /** The library is out of the way. */
  expanded: boolean;
}

/** The viewer of each type. A type without one shows its primary File's preview. */
export const artifactViewers: Partial<
  Record<ArtifactType, ComponentType<ArtifactViewerProps>>
> = {
  design: DesignArtifactViewer,
  presentation: PresentationArtifact,
  spreadsheet: SpreadsheetArtifact,
};
