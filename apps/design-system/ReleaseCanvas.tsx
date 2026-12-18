import { useState } from "react";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { ContextGraphCanvas } from "@/features/documents/ContextGraphCanvas";
import { GraphRow } from "@/components/ui/graph-kit";
import {
  ResizablePanelGroup,
  ResizablePanel,
  ResizableHandle,
} from "@/components/ui/resizable";
import { ContentFrame, type ContentState } from "./ContentFrame";

const nodes = [
  { id: "draft", label: "Review notes", status: "Done", caption: "Done" },
  {
    id: "build",
    label: "Verify build",
    status: "In progress",
    caption: "In progress",
  },
  { id: "publish", label: "Publish release", status: "Todo", caption: "Todo" },
];
const edges = [
  { id: "first", source: "draft", target: "build", label: "blocks" },
  { id: "second", source: "build", target: "publish", label: "blocks" },
];
// Supply workspace coordinates so the preview never needs a layout worker.
const positions = {
  draft: { x: 0, y: 0 },
  build: { x: 290, y: 64 },
  publish: { x: 580, y: 0 },
};

export function Connections({ initial }: ContentState) {
  const [selected, setSelected] = useState("draft");
  const [center, setCenter] = useState<string | null>(null);
  const [viewport, setViewport] = useState({ x: 28, y: 72, zoom: 1 });
  const [error, setError] = useState("");
  function choose(id: string) {
    setSelected(id);
    setCenter(id);
  }
  return (
    <ContentFrame
      key={initial}
      initial={initial}
      title="Release dependencies"
      canvas
    >
      <div className="min-h-0 flex-1">
        <ResizablePanelGroup
          orientation="vertical"
          resizeTargetMinimumSize={{ fine: 8, coarse: 44 }}
        >
          <ResizablePanel
            defaultSize="65%"
            minSize="40%"
            className="flex h-full min-h-0 flex-col"
          >
            <ContextGraphCanvas
              nodes={nodes}
              edges={edges}
              islands={[]}
              selected={selected}
              positions={positions}
              onPositions={() => {}}
              viewport={viewport}
              onViewport={setViewport}
              onSelect={choose}
              centerOn={center}
              onFitted={() => setCenter(null)}
              onError={setError}
            />
          </ResizablePanel>
          <ResizableHandle aria-label="Resize canvas" withHandle />
          <ResizablePanel minSize="25%">
            <section
              aria-label="Selection"
              className="q-scroll h-full overflow-auto p-3"
            >
              {error && <p role="alert">{error}</p>}
              <p role="status">
                Selected · {nodes.find((node) => node.id === selected)?.label}
              </p>
              {nodes.map((node) => (
                <GraphRow
                  key={node.id}
                  icon={<StatusIcon status={node.status} decorative />}
                  title={node.label}
                  caption={node.status}
                  current={selected === node.id}
                  onClick={() => choose(node.id)}
                />
              ))}
            </section>
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>
    </ContentFrame>
  );
}
