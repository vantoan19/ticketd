/** The played prototype, over the canvas, which stays as it was underneath. */
import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { PlayFrame } from "../DesignFrame";
import type { Destination } from "../design-model";
import { useElementSize } from "../use-design";

export function PlayStage({
  design,
  session,
  destination,
  flow,
  command,
  run,
  canGoBack,
  onBack,
  onRestart,
  onFlow,
  onReached,
  onStop,
}: {
  design: ArtifactDesign;
  session: HtmlPreviewSession;
  destination: Destination;
  flow: string | null;
  command: number;
  run: number;
  canGoBack: boolean;
  onBack: () => void;
  onRestart: () => void;
  onFlow: (id: string) => void;
  onReached: (reached: { path: string; query: string; hash: string }) => void;
  onStop: () => void;
}) {
  const [root, setRoot] = useState<HTMLDivElement | null>(null);
  const size = useElementSize(root);
  const { width, height } = destination.screen;
  const scale = Math.max(
    0.2,
    Math.min(1.25, (size.width - 40) / width, (size.height - 92) / height),
  );
  return (
    <div ref={setRoot} className="design-play-stage">
      <div className="wb-float design-play-bar">
        <IconButton
          label="Back"
          size="icon-compact"
          disabled={!canGoBack}
          onClick={onBack}
        >
          <DesktopIcon name="ChevronLeft" />
        </IconButton>
        <IconButton label="Restart" size="icon-compact" onClick={onRestart}>
          <DesktopIcon name="RotateCcw" />
        </IconButton>
        {design.flows.length > 1 && (
          <Select value={flow ?? ""} onValueChange={onFlow}>
            <SelectTrigger size="compact" variant="ghost" aria-label="Flow">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {design.flows.map((each) => (
                <SelectItem key={each.id} value={each.id}>
                  {each.title}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </div>
      {size.width > 0 && (
        <PlayFrame
          key={`${session.token}/${run}`}
          session={session}
          destination={destination}
          scale={scale}
          command={command}
          onReached={onReached}
          onEscape={onStop}
        />
      )}
    </div>
  );
}
