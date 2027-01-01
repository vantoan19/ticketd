import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  clampTabsPanelWidth,
  readTabsPanelWidth,
} from "@/features/tabs/tabs-storage";
import "@/features/tabs/tabs-panel.css";
import { typeIcons } from "../artifact-words";
import { NewDesignEmpty } from "./NewDesignEmpty";
import { MIN_NEW_DESIGN_CHAT_WIDTH, NEW_DESIGN_TITLE } from "./new-design-tab";
import "./new-design.css";

/**
 * The tab "New Design" beside a Chat that has not been started: there is no Chat
 * to keep it yet, so it holds the empty canvas only.
 */
export function NewDesignPane({
  canvasWidth = 0,
  onClose,
}: {
  canvasWidth?: number;
  onClose: () => void;
}) {
  // Start on the same divider as the real tab that takes over on Send.
  const [preferredWidth] = useState(readTabsPanelWidth);
  const width = clampTabsPanelWidth(
    preferredWidth,
    canvasWidth,
    MIN_NEW_DESIGN_CHAT_WIDTH,
  );
  return (
    <aside
      className="new-design-pane"
      aria-label={NEW_DESIGN_TITLE}
      style={{ width }}
    >
      <div className="tph">
        <div className="tabs-strip">
          <div className="tabs-tab on">
            <span className="tabs-tab-icon" aria-hidden="true">
              <DesktopIcon name={typeIcons.design} />
            </span>
            <span className="tabs-tab-label">{NEW_DESIGN_TITLE}</span>
            <button
              aria-label={`Close ${NEW_DESIGN_TITLE}`}
              className="tabs-tab-close"
              type="button"
              onClick={onClose}
            >
              <DesktopIcon name="X" size={14} />
            </button>
          </div>
        </div>
      </div>
      <NewDesignEmpty asked={false} />
    </aside>
  );
}
