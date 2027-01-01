import { DesktopIcon } from "@/components/ui/desktop-icon";
import { typeIcons } from "../artifact-words";
import "./new-design.css";

/** The canvas of a New Design before a screen was handed over. */
export function NewDesignEmpty() {
  return (
    <div className="new-design-empty">
      <div className="new-design-outline">
        <DesktopIcon name={typeIcons.design} size={24} />
      </div>
      <strong>Your screens will appear here</strong>
      <p>Describe what you want in Chat.</p>
    </div>
  );
}
