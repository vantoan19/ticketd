/**
 * The time line of the open Design, for whoever holds its view and chooses its
 * version: the Artifacts page, or a tab beside a Chat.
 */
import { useMemo, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type { ArtifactView } from "@/lib/api/artifacts";
import { useBackLayer } from "@/lib/back-layers";
import { useSteady } from "@/lib/steady";
import { skip, useRead } from "@/lib/workspace-reads";
import { followsCurrent } from "../../artifact-words";
import { artifactCleanupRead } from "../../history/history-reads";
import type { HistoryDialog } from "../../history/HistoryDialogs";
import type { TimeLineControl } from "./context";
import { TimeLine } from "./TimeLine";
import { useDesignVersions, type DesignVersion } from "./use-versions";

export function useTimeLine({
  view,
  asked,
  onAsked,
  onVersion,
  onDialog,
  onSend,
  onAll,
  onExpand,
}: {
  view: ArtifactView | undefined;
  /** The person opened it from the version in the path. */
  asked: boolean;
  onAsked: (open: boolean) => void;
  onVersion: (version: string | null) => void;
  onDialog: (dialog: HistoryDialog) => void;
  /** Puts the shown version into a Chat draft. */
  onSend?: (() => void) | undefined;
  /** Every version with its discussions, drafts and unfinished work. */
  onAll?: (() => void) | undefined;
  /** Opens this Design on the Artifacts page. */
  onExpand?: (() => void) | undefined;
}) {
  const design = view?.artifact_type === "design" ? view : undefined;
  const { versions, all } = useDesignVersions(design?.id ?? null);
  const shown = versions.find((each) => each.id === design?.version_id);
  // An earlier version always shows where you are and the way back.
  const old =
    !!shown &&
    !design!.unresolved &&
    design!.version_id !== design!.current_version_id;
  const open = !!design && (asked || old);
  const [placed, place] = useState<HTMLElement | null>(null);
  // Set when the person opened it, so that the keys go to the line.
  const [byHand, setByHand] = useState(false);
  const cleanup = useRead(
    artifactCleanupRead,
    design && open ? design.id : skip,
  );

  const close = () => {
    const canvas = placed?.closest<HTMLElement>(".design-viewer");
    if (design && old) onVersion(null);
    onAsked(false);
    setByHand(false);
    canvas?.focus({ preventScroll: true });
  };
  const toggle = () => {
    if (open) return close();
    setByHand(true);
    onAsked(true);
  };
  useBackLayer(open, close);

  const closing = useSteady(close);
  const control = useMemo<TimeLineControl>(
    () => ({ open, close: closing, setPlace: place }),
    [open, closing],
  );

  let line: ReactNode = null;
  if (design && open && shown) {
    const complete = !design.files.some((file) => file.missing !== null);
    const actions = (version: DesignVersion) => {
      // Only what the canvas shows can be acted on.
      const arrived = version.id === design.version_id;
      const usable = complete && !version.released;
      const fork = design.unresolved;
      const earlier = !fork && !version.current;
      const approve = () =>
        onDialog({ kind: "approve", version: version.summary });
      let main: ReactNode = null;
      if (usable && fork && version.contender)
        main = (
          <Button
            variant="edge"
            size="compact"
            disabled={!arrived}
            onClick={() =>
              onDialog({ kind: "choose", version: version.summary })
            }
          >
            Continue with v{version.number}
          </Button>
        );
      else if (usable && earlier && !version.passedOver)
        main = (
          <Button
            variant="edge"
            size="compact"
            disabled={!arrived}
            onClick={() =>
              onDialog({ kind: "restore", version: version.summary })
            }
          >
            Restore v{version.number}
          </Button>
        );
      else if (!fork && version.current && version.approved)
        main = (
          <span className="design-time-approved">
            <DesktopIcon name="CheckCheck" size={14} />
            Approved
          </span>
        );
      else if (usable && !fork && version.current)
        main = (
          <Button
            variant="edge"
            size="compact"
            disabled={!arrived}
            onClick={approve}
          >
            Approve v{version.number}
          </Button>
        );
      const drafts = (all ?? []).filter((each) => each.draft_base !== null);
      const cleanable = cleanup.value?.versions.some(
        (each) => each.status === "eligible",
      );
      return (
        <>
          {main}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <IconButton label="More about versions" size="icon-compact">
                <DesktopIcon name="MoreHorizontal" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {usable && earlier && !version.approved && (
                <DropdownMenuItem disabled={!arrived} onSelect={approve}>
                  <DesktopIcon name="CircleCheck" />
                  Approve v{version.number}…
                </DropdownMenuItem>
              )}
              {onSend && (
                <DropdownMenuItem disabled={!arrived} onSelect={onSend}>
                  <DesktopIcon name="Send" />
                  Send v{version.number} to Chat
                </DropdownMenuItem>
              )}
              {drafts.map((draft) => (
                <DropdownMenuItem
                  key={draft.id}
                  onSelect={() =>
                    onDialog({
                      kind: "newer",
                      draftId: draft.id,
                      reopened: true,
                    })
                  }
                >
                  <DesktopIcon name="FilePen" />
                  Saved draft · v{draft.draft_base}
                </DropdownMenuItem>
              ))}
              {cleanable && (
                <DropdownMenuItem
                  onSelect={() => onDialog({ kind: "cleanup" })}
                >
                  <DesktopIcon name="Broom" />
                  Clean up old versions…
                </DropdownMenuItem>
              )}
              {onAll && (
                <DropdownMenuItem onSelect={onAll}>
                  <DesktopIcon name="PanelRight" />
                  All versions
                </DropdownMenuItem>
              )}
              {onExpand && (
                <DropdownMenuItem onSelect={onExpand}>
                  <DesktopIcon name="Maximize2" />
                  Open in Artifacts
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </>
      );
    };
    const timeLine = (
      <TimeLine
        key={design.id}
        versions={versions}
        shownId={design.version_id}
        currentNumber={design.current_number}
        onShow={(version) =>
          onVersion(followsCurrent(design, version.id) ? null : version.id)
        }
        onClose={close}
        actions={actions}
        autoFocus={byHand}
      />
    );
    // Without a canvas there is still a way back.
    line = placed ? createPortal(timeLine, placed) : timeLine;
  }

  return {
    control: design ? control : null,
    line,
    open,
    toggle,
  };
}
