import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { typeIcons } from "../artifact-words";
import { NewDesignEmpty } from "./NewDesignEmpty";
import { NEW_DESIGN_TITLE } from "./new-design-tab";
import "./new-design.css";

/**
 * The tab "New Design" beside a Chat that has not been started: there is no Chat
 * to keep it yet, so it holds the empty canvas only.
 */
export function NewDesignPane({ onClose }: { onClose: () => void }) {
  return (
    <aside className="new-design-pane" aria-label={NEW_DESIGN_TITLE}>
      <div className="new-design-tabs">
        <span>
          <DesktopIcon name={typeIcons.design} size={14} />
          {NEW_DESIGN_TITLE}
          <IconButton
            label={`Close ${NEW_DESIGN_TITLE}`}
            size="icon-row-action"
            onClick={onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </span>
      </div>
      <NewDesignEmpty asked={false} />
    </aside>
  );
}
