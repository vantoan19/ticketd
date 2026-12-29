import { useId, useRef, useState } from "react";
import { Play } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Reference } from "@/components/ui/reference";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import {
  AttachmentThumbnail,
  FileIcon,
} from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { FileWalk, usePlanOverviewFiles } from "./usePlanOverviewFiles";
import "./plan-overview-work.css";
import "./plan-overview-files.css";

const INITIAL_GROUPS = 3;
const THUMBNAILS_PER_GROUP = 5;

export function PlanOverviewFiles({
  archived,
  state: { groups, failure, retry, walk, setWalk, openGroup },
  onOpenTicket,
}: {
  archived: boolean;
  state: ReturnType<typeof usePlanOverviewFiles>;
  onOpenTicket: (reference: string) => void;
}) {
  const heading = useId();
  const groupsId = useId();
  const goThroughAll = useRef<HTMLButtonElement>(null);
  const [expanded, setExpanded] = useState(false);
  const count = groups.reduce((total, group) => total + group.files.length, 0);
  const hidden = Math.max(0, groups.length - INITIAL_GROUPS);
  return (
    <>
      {(count > 0 || failure) && (
        <section aria-labelledby={heading}>
          <div className="plan-overview-files-heading">
            <h2 className="plan-overview-section-heading flex items-center gap-1.5">
              <span id={heading}>Ticket files</span>{" "}
              {count > 0 && <Count>{count}</Count>}
            </h2>
            {count > 0 && (
              <Button
                ref={goThroughAll}
                variant="ghost"
                size="compact"
                onClick={() => setWalk({ groups, index: 0 })}
              >
                <Play data-icon="inline-start" aria-hidden="true" />
                Go through all
              </Button>
            )}
          </div>
          {failure && (
            <FailureAlert size="compact" failure={failure} onRetry={retry} />
          )}
          {archived && count > 0 && (
            <p className="plan-overview-fold-note">
              Open <strong>Go through all</strong> to inspect member ticket
              files.
            </p>
          )}
          {!archived && count > 0 && (
            <>
              <div className="plan-overview-file-groups" id={groupsId}>
                {(expanded ? groups : groups.slice(0, INITIAL_GROUPS)).map(
                  (group) => (
                    <div key={group.reference}>
                      <h3 className="plan-overview-file-ticket text-sm">
                        <StatusIcon
                          status={group.status}
                          own={group.project_status}
                          size={14}
                          className="plan-overview-row-status"
                        />{" "}
                        <Reference>{group.reference}</Reference>{" "}
                        <span className="plan-overview-row-title">
                          {group.title}
                        </span>
                      </h3>
                      <div className="plan-overview-file-thumbnails">
                        {group.files
                          .slice(0, THUMBNAILS_PER_GROUP)
                          .map((file, index) => {
                            const { family } = fileType(file.original_filename);
                            const extension = extensionLabel(
                              file.original_filename,
                            );
                            return (
                              <Button
                                key={file.id}
                                variant="ghost"
                                size="card"
                                data-overview-file-tile=""
                                aria-label={
                                  family === "image" || !extension
                                    ? file.display_name
                                    : `${file.display_name}, ${extension}`
                                }
                                onClick={() => openGroup(group, index)}
                              >
                                {family === "image" ? (
                                  <AttachmentThumbnail
                                    file={file}
                                    size="tile"
                                  />
                                ) : (
                                  <span className="plan-overview-file-kind text-xs font-medium">
                                    <FileIcon family={family} />
                                    {extension}
                                  </span>
                                )}
                              </Button>
                            );
                          })}
                        {group.files.length > THUMBNAILS_PER_GROUP && (
                          <Button
                            variant="ghost"
                            size="card"
                            data-overview-file-tile=""
                            aria-label={`Show ${group.files.length - THUMBNAILS_PER_GROUP} more files for ${group.reference}`}
                            onClick={() =>
                              openGroup(group, THUMBNAILS_PER_GROUP)
                            }
                          >
                            +{group.files.length - THUMBNAILS_PER_GROUP}
                          </Button>
                        )}
                      </div>
                    </div>
                  ),
                )}
              </div>
              {hidden > 0 && (
                <Button
                  variant="ghost"
                  size="compact"
                  aria-expanded={expanded}
                  aria-controls={groupsId}
                  onClick={() => setExpanded(!expanded)}
                >
                  {expanded
                    ? "Show fewer tickets"
                    : `Show ${hidden} more ${hidden === 1 ? "ticket" : "tickets"}`}
                </Button>
              )}
            </>
          )}
        </section>
      )}
      {walk && (
        <PlanFileViewer
          walk={walk}
          onStep={(index) => setWalk({ ...walk, index })}
          onClose={() => setWalk(null)}
          onOpenTicket={onOpenTicket}
          fallbackFocus={() => goThroughAll.current}
        />
      )}
    </>
  );
}

function PlanFileViewer({
  walk,
  onStep,
  onClose,
  onOpenTicket,
  fallbackFocus,
}: {
  walk: FileWalk;
  onStep: (index: number) => void;
  onClose: () => void;
  onOpenTicket: (reference: string) => void;
  fallbackFocus: () => HTMLElement | null;
}) {
  const pendingTicket = useRef<string | null>(null);
  const entries = walk.groups.flatMap((group) =>
    group.files.map((file) => ({ file, group })),
  );
  const entry = entries[walk.index];
  if (!entry) return null;
  const { file, group } = entry;
  return (
    <AttachmentPreview
      target={{ id: file.id, initial: file }}
      browse={{
        files: entries.map(({ file }) => file),
        index: walk.index,
        onSelect: (_, index) => onStep(index),
      }}
      onClose={() => {
        onClose();
        if (pendingTicket.current) onOpenTicket(pendingTicket.current);
      }}
      fallbackFocus={fallbackFocus}
      source={{
        content: (
          <>
            <StatusIcon
              status={group.status}
              own={group.project_status}
              size={14}
            />
            <Reference>{group.reference}</Reference>
            <span className="truncate">{group.title}</span>
          </>
        ),
        actionLabel: "Open ticket",
        onAction: () => {
          pendingTicket.current = group.reference;
        },
      }}
    />
  );
}
