import type { Ref } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
} from "@/components/ui/select";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { Destination, Selection } from "./design-model";

export function DesignToolbar({
  design,
  destinations,
  selection,
  canGoBack,
  incomplete,
  playHint = "Retry the missing File to play.",
  outlineOpen,
  outlineToggle,
  onToggleOutline,
  onMode,
  onFlow,
  onChoose,
  onPlay,
  onStop,
  onBack,
  onRestart,
}: {
  design: ArtifactDesign;
  destinations: Map<string, Destination>;
  selection: Selection;
  canGoBack: boolean;
  incomplete: boolean;
  /** Why Play is off. */
  playHint?: string | undefined;
  outlineOpen: boolean;
  outlineToggle: Ref<HTMLButtonElement>;
  onToggleOutline: () => void;
  onMode: (mode: "overview" | "focus") => void;
  onFlow: (id: string) => void;
  onChoose: (id: string) => void;
  onPlay: () => void;
  onStop: () => void;
  onBack: () => void;
  onRestart: () => void;
}) {
  const { selected, flow, focus, play } = selection;
  const current = destinations.get(selected);
  const flowTitle = design.flows.find((item) => item.id === flow)?.title;
  return (
    <div className="design-toolbar" role="toolbar" aria-label="Design">
      {play ? (
        <>
          <IconButton
            label="Previous screen"
            size="icon-compact"
            disabled={!canGoBack}
            onClick={onBack}
          >
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
          <IconButton
            label="Restart flow"
            size="icon-compact"
            onClick={onRestart}
          >
            <DesktopIcon name="RotateCcw" />
          </IconButton>
        </>
      ) : (
        <>
          <IconButton
            ref={outlineToggle}
            label="Design outline"
            size="icon-compact"
            aria-pressed={outlineOpen}
            onClick={onToggleOutline}
          >
            <DesktopIcon name="PanelLeft" />
          </IconButton>
          <span className="design-modes">
            <SegmentedControl
              aria-label="View"
              value={focus ? "focus" : "overview"}
              onValueChange={onMode}
              options={[
                {
                  value: "overview",
                  label: "Overview",
                  icon: (
                    <span className="design-mode-icon">
                      <DesktopIcon name="Layers" />
                    </span>
                  ),
                },
                {
                  value: "focus",
                  label: "Focus",
                  icon: (
                    <span className="design-mode-icon">
                      <DesktopIcon name="Frame" />
                    </span>
                  ),
                },
              ]}
            />
          </span>
        </>
      )}
      <span className="design-divider" aria-hidden="true" />
      {design.flows.length > 0 && (
        <span className="design-picker design-flow-picker">
          <Select value={flow ?? ""} onValueChange={onFlow}>
            <SelectTrigger
              size="compact"
              variant="ghost"
              aria-label="Choose flow"
            >
              <DesktopIcon name="Route" size={15} />
              <span className="design-picker-label">
                {flowTitle ?? current?.title}
              </span>
            </SelectTrigger>
            <SelectContent>
              {design.flows.map((item) => (
                <SelectItem key={item.id} value={item.id}>
                  {item.title}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </span>
      )}
      <span className="design-picker">
        <Select value={selected} onValueChange={onChoose}>
          <SelectTrigger
            size="compact"
            variant="ghost"
            aria-label="Screens and states"
          >
            <DesktopIcon name="Frame" size={15} />
            <span className="design-picker-label">{current?.title}</span>
          </SelectTrigger>
          <SelectContent>
            {(["screen", "state"] as const).map((kind) => {
              const items = [...destinations.values()].filter(
                (item) => item.kind === kind,
              );
              return items.length ? (
                <SelectGroup key={kind}>
                  <SelectLabel>
                    {kind === "screen" ? "Screens" : "States"}
                  </SelectLabel>
                  {items.map((item) => (
                    <SelectItem key={item.id} value={item.id}>
                      {item.title}
                    </SelectItem>
                  ))}
                </SelectGroup>
              ) : null;
            })}
          </SelectContent>
        </Select>
      </span>
      <span className="design-spacer" />
      {play ? (
        <Button variant="outline" size="compact" onClick={onStop}>
          <DesktopIcon name="Square" size={13} />
          Stop
        </Button>
      ) : (
        <span className="design-play">
          <Button
            size="compact"
            disabled={incomplete}
            title={incomplete ? playHint : undefined}
            onClick={onPlay}
          >
            <DesktopIcon name="Play" size={13} />
            Play
          </Button>
        </span>
      )}
    </div>
  );
}
