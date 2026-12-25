import { useState } from "react";
import type { ArtifactVersionSummary, ArtifactView } from "@/lib/api/artifacts";
import { ComparePane } from "./ComparePane";
import type { ComparisonSide } from "./compare-model";
import "./compare.css";

/** Two Files side by side. Each side keeps its own version, zoom and page. */
export function ArtifactComparison({
  view,
  start,
  versions,
}: {
  view: ArtifactView;
  start: [ComparisonSide, ComparisonSide];
  versions: ArtifactVersionSummary[];
}) {
  const [left, setLeft] = useState(start[0]);
  const [right, setRight] = useState(start[1]);
  return (
    <div className="artifact-compare">
      <div className="artifact-compare-panes">
        <ComparePane
          artifactId={view.id}
          side={left}
          versions={versions}
          onSide={setLeft}
        />
        <ComparePane
          artifactId={view.id}
          side={right}
          versions={versions}
          onSide={setRight}
        />
      </div>
    </div>
  );
}
