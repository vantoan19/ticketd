import { useId, type ComponentProps } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PopoverContent } from "@/components/ui/popover";
import { ShieldOff } from "@/lib/icons";

/**
 * What Full access allows, asked before it is given. It stands where the
 * Permissions menu was; closing it or going back changes nothing.
 */
export function FullAccessConfirm({
  to,
  harness,
  before,
  remember,
  onBack,
  onClose,
  onAllow,
  ...place
}: {
  /** Who gets it: the Chat's Agent, or its harness. */
  to: string;
  harness: string;
  /** Applies from the first message of a new Chat. */
  before: boolean;
  /** New Chat also keeps the choice for the next one. */
  remember: boolean;
  onBack: () => void;
  onClose: () => void;
  onAllow: () => void;
} & Pick<
  ComponentProps<typeof PopoverContent>,
  "side" | "sideOffset" | "onCloseAutoFocus"
>) {
  const title = useId();
  const words = useId();
  return (
    <PopoverContent
      variant="form-footer"
      align="start"
      side="top"
      collisionPadding={8}
      role="alertdialog"
      aria-labelledby={title}
      aria-describedby={words}
      {...place}
    >
      <div className="chat-full-access">
        <header>
          <strong>Permissions</strong>
          <small>{harness}</small>
          <Button
            type="button"
            variant="ghost-foreground"
            size="icon-control"
            aria-label="Close"
            onClick={onClose}
          >
            <DesktopIcon name="X" size={16} />
          </Button>
        </header>
        <div className="chat-full-access-body q-scroll">
          <ShieldOff size={16} aria-hidden />
          <h2 id={title}>Allow full access?</h2>
          <div id={words}>
            <p>
              {to} could change files and run commands without asking, including
              outside this project.
            </p>
            <p className="chat-full-access-scope">
              {before
                ? `This applies to ${to} in this Chat from the first message.${remember ? " New Chat keeps this choice until you change it." : ""}`
                : `This applies to ${to} in this Chat from the next message.`}
            </p>
          </div>
          <footer>
            <Button
              type="button"
              variant="ghost-foreground"
              size="control"
              onClick={onBack}
            >
              Back
            </Button>
            <Button type="button" size="control" onClick={onAllow}>
              Allow full access
            </Button>
          </footer>
        </div>
      </div>
    </PopoverContent>
  );
}
