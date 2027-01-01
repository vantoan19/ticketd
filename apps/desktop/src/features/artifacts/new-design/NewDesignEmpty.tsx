import { DesktopIcon } from "@/components/ui/desktop-icon";
import { typeIcons } from "../artifact-words";
import "./new-design.css";

/** The canvas of a New Design before a screen was handed over. */
export function NewDesignEmpty({ asked }: { asked: boolean | undefined }) {
  return (
    <div className="new-design-empty">
      <div className="new-design-outline">
        <DesktopIcon name={typeIcons.design} size={24} />
      </div>
      <strong>Your screens will appear here</strong>
      <p>
        {asked
          ? "You can close this tab before work starts."
          : "Describe what you want in Chat."}
      </p>
    </div>
  );
}
