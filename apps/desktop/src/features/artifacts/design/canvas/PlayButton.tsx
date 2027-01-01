/** Play in the header: pressed while it plays, and a choice where there are flows. */
import { useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";

export function PlayButton({
  flows,
  playing,
  disabled,
  hint,
  onPlay,
  onStop,
}: {
  flows: ArtifactDesign["flows"];
  playing: boolean;
  disabled: boolean;
  /** Why Play is off. */
  hint?: string | undefined;
  /** The flow chosen: absent to take the screen's own, "" for all screens. */
  onPlay: (flow?: string) => void;
  onStop: () => void;
}) {
  const offers = !playing && flows.length > 1;
  // What was chosen plays: the keys go to Play, not back to this button.
  const chose = useRef(false);
  const play = (flow: string) => {
    chose.current = true;
    onPlay(flow);
  };
  const button = (
    <Button
      variant="outline"
      size="compact"
      data-play-button=""
      aria-label="Play"
      aria-pressed={playing}
      disabled={disabled}
      title={hint}
      {...(!offers && { onClick: () => (playing ? onStop() : onPlay()) })}
    >
      <DesktopIcon name="Play" size="inherit" />
      {/* Where there is only room for the icon, this is what leaves. */}
      <span className="design-word">Play</span>
    </Button>
  );
  if (!offers) return button;
  return (
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger asChild>{button}</DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onCloseAutoFocus={(event) => {
          if (chose.current) event.preventDefault();
          chose.current = false;
        }}
      >
        {flows.map((flow) => (
          <DropdownMenuItem key={flow.id} onSelect={() => play(flow.id)}>
            {flow.title}
          </DropdownMenuItem>
        ))}
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => play("")}>
          All screens
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
