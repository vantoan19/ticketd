import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRead } from "@/lib/workspace-reads";
import { olderCountRead } from "../organize/organize-reads";
import { OlderDialog } from "./OlderDialog";
import "./grouping.css";

/**
 * Under the library: the older Files waiting for review. Absent when there is
 * nothing to review and nothing to undo. The count is read apart from the list.
 */
export function OlderFooter({ onOpen }: { onOpen: (id: string) => void }) {
  const count = useRead(olderCountRead, null).value;
  const [reviewing, setReviewing] = useState(false);
  const waiting = count && (count.files > 0 || count.grouped > 0);
  return (
    <>
      {waiting && (
        <div className="artifact-older-foot">
          <button type="button" onClick={() => setReviewing(true)}>
            <DesktopIcon name="GitMerge" />
            <span>Review older files</span>
            <span className="artifact-older-count">
              {count.files > 0 ? count.files : "Grouped"}
            </span>
          </button>
        </div>
      )}
      {reviewing && (
        <OlderDialog onClose={() => setReviewing(false)} onOpen={onOpen} />
      )}
    </>
  );
}
