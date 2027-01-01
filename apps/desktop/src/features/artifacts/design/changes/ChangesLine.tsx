/** The line that says what the new version changed, with the ways to see it. */
import { useContext, useRef, useState } from "react";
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
import { discussions } from "@/lib/api/discussions";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { CanvasContext } from "../canvas/canvas-context";
import { BroughtLine } from "./BroughtLine";
import type { Changes } from "./context";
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

function Resolve({
  changes,
  onFailed,
}: {
  changes: Changes;
  onFailed: (failed: boolean) => void;
}) {
  const [busy, setBusy] = useState(false);
  const count = changes.answered.length;
  if (!count) return null;
  const resolve = async () => {
    setBusy(true);
    onFailed(false);
    try {
      await Promise.all(
        changes.answered.map((id) =>
          discussions.setResolved(id, true, crypto.randomUUID()),
        ),
      );
      changes.hide();
    } catch {
      onFailed(true);
      setBusy(false);
    }
  };
  return (
    <Button
      variant="ghost"
      size="sm"
      aria-label={`Resolve ${count} ${count === 1 ? "comment" : "comments"}`}
      disabled={busy}
      onClick={() => void resolve()}
    >
      {count === 1 ? "Resolve" : `Resolve ${count}`}
    </Button>
  );
}

export function ChangesLine({ changes }: { changes: Changes }) {
  const comparable = changes.old && changes.different.length > 0;
  const [failed, setFailed] = useState(false);
  const controls = (
    <>
      {comparable && <BeforeNow changes={changes} />}
      <Resolve changes={changes} onFailed={setFailed} />
      <IconButton label="Hide" size="icon-compact" onClick={changes.hide}>
        <DesktopIcon name="X" />
      </IconButton>
    </>
  );
  // With the Discussion open the words stand there: only the controls stay here.
  if (useContext(PreviewDiscussionContext)?.fieldPlace)
    return comparable || changes.answered.length ? (
      <div role="status" className="design-line" data-bare="">
        {failed && <p>Not resolved. Try again.</p>}
        {controls}
      </div>
    ) : null;
  return (
    <BroughtLine
      by={changes.by}
      // No count and no list before every screen is compared.
      words={
        failed
          ? "Not resolved. Try again."
          : changes.compared
            ? changeWords(changes)
            : changes.changes.note
      }
      onPoint={(resting) => {
        if (!changes.before) changes.setFlash(resting);
      }}
      links={
        changes.compared ? (
          <Links changes={changes} />
        ) : (
          <span className="design-brought-quiet">Comparing…</span>
        )
      }
      actions={controls}
    />
  );
}
