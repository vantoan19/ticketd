/** What can be done with an Agent's answer in a discussion's Chat. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useCopy } from "@/components/ui/use-copy";
import "./agent-chat.css";

export function AgentReplyMenu({
  text,
  onSave,
  onQuote,
}: {
  text: string;
  onSave: (() => void) | undefined;
  onQuote: (() => void) | undefined;
}) {
  const { copy } = useCopy();
  return (
    <div className="turn-actions-bar agent-reply-actions">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton
            type="button"
            variant="ghost"
            size="icon-control"
            label="More actions"
          >
            <DesktopIcon name="Ellipsis" />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuItem onSelect={() => void copy("Response", text)}>
            Copy response
          </DropdownMenuItem>
          {onSave && (
            <DropdownMenuItem onSelect={onSave}>
              Save as Document
            </DropdownMenuItem>
          )}
          {onQuote && (
            <DropdownMenuItem onSelect={onQuote}>Quote</DropdownMenuItem>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
