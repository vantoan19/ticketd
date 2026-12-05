import { RecordOriginLine } from "./RecordOriginLine";
import type { ReactElement } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  AttachmentActionRows,
  type AttachmentActions,
} from "@/features/attachments/AttachmentActionRows";
import { openMenuFromInside } from "@/lib/context-menu-keys";
import { AttachmentCard } from "@/features/attachments/AttachmentCard";
import type { Attachment } from "@/lib/api/attachments";
import { useAvailability } from "@/features/sync-review/availability";

import { relativeDateTime } from "@/lib/format";
import { actorAction } from "./record-origin";

/**
 * The attached files as card items. Each opens its preview.
 */
export function useAttachmentItems(
  files: Attachment[],
  onOpen: (file: Attachment) => void,
  cardWidth: number,
  /** The file's menu, opened by right-click or Shift+F10 on its card. */
  actionsOf?: (file: Attachment) => AttachmentActions,
): ReactElement[] {
  const availability = useAvailability(
    files
      .filter((file) => file.kind !== "external_reference")
      .map((file) => file.id),
  );
  return files.map((file) => {
    const card = (
      <li
        key={file.id}
        className="file-card-item"
        onKeyDown={openMenuFromInside}
      >
        <AttachmentCard
          file={file}
          storage={availability.of(file.id)}
          storageKnown={availability.known}
          onOpen={() => onOpen(file)}
          width={cardWidth}
        />
        <RecordOriginLine
          parts={[
            file.kind === "external_reference"
              ? file.origin?.source_label
              : (file.origin?.device_label ??
                (file.added_at
                  ? `Added ${relativeDateTime(file.added_at)}`
                  : null)),
            actorAction("Attached", file.link_origin),
          ]}
        />
      </li>
    );
    return actionsOf ? (
      <ContextMenuTarget
        key={file.id}
        label={`Actions for ${file.display_name}`}
        ring="card"
        menu={() => <AttachmentActionRows actions={actionsOf(file)} />}
      >
        {card}
      </ContextMenuTarget>
    ) : (
      card
    );
  });
}
