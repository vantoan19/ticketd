/** The line that says what the new version changed, with the ways to see it. */
import { useContext, useRef } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { CanvasContext } from "../canvas/canvas-context";
import { BroughtLine } from "./BroughtLine";
import { ChangesContext, type Changes } from "./context";
import { changeWords } from "./words";

/** A press held longer than this shows the version before only while it lasts. */
const HELD_MS = 350;

function Links({ changes }: { changes: Changes }) {
  const canvas = useContext(CanvasContext)!;
  const { different, here } = changes;
  const open = (id: string) => {
    canvas.open(id);
    changes.setFlash(true);
  };
  if (!different.length) return null;
  if (different.length === 1)
    return different[0]!.id === here ? null : (
      <Button variant="ghost" size="sm" onClick={() => open(different[0]!.id)}>
        Show {different[0]!.title}
      </Button>
    );
  return (
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="sm">
          {different.length} screens
          <DesktopIcon name="ChevronDown" size={12} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="center">
        {different.map(({ id, title }) => (
          <DropdownMenuItem key={id} onSelect={() => open(id)}>
            {title}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function BeforeNow({ changes }: { changes: Changes }) {
  // Set by a long press, whose click must not switch back.
  const held = useRef(false);
  return (
    <span
      onPointerDownCapture={(event) => {
        const pressed = (event.target as Element).closest("[role=radio]");
        if (pressed?.textContent !== "Before") return;
        const from = performance.now();
        changes.setBefore(true);
        window.addEventListener(
          "pointerup",
          () => {
            if (performance.now() - from <= HELD_MS) return;
            held.current = true;
            changes.setBefore(false);
            // The click follows at once, if the pointer is still on Before.
            setTimeout(() => (held.current = false));
          },
          { once: true },
        );
      }}
    >
      <SegmentedControl
        aria-label="Compare with the version before"
        value={changes.before ? "before" : "now"}
        options={[
          { value: "before", label: "Before" },
          { value: "now", label: "Now" },
        ]}
        onValueChange={(value) => {
          if (held.current) return;
          changes.setBefore(value === "before");
          if (value === "now") changes.setFlash(true);
        }}
      />
    </span>
  );
}

function Line({ changes }: { changes: Changes }) {
  const comparable = changes.old && changes.different.length > 0;
  return (
    <BroughtLine
      by={changes.by}
      words={changeWords(changes)}
      onPoint={(resting) => {
        if (!changes.before) changes.setFlash(resting);
      }}
      links={<Links changes={changes} />}
      actions={
        <>
          {comparable && <BeforeNow changes={changes} />}
          <IconButton label="Hide" onClick={changes.hide}>
            <DesktopIcon name="X" />
          </IconButton>
        </>
      }
    />
  );
}

/** For FieldSlot: nothing unless a new version has something to say. */
export function useChangesLine() {
  const changes = useContext(ChangesContext);
  return changes && <Line key={changes.changes.base_version_id} changes={changes} />;
}
