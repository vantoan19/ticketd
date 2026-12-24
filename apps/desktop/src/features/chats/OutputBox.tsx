import { useLayoutEffect, useRef, useState } from "react";
import { WrapText } from "lucide-react";
import { Check, Copy, PanelTopOpen } from "@/features/chats/icons";
import { Button } from "@/components/ui/button";
import type { ChatOutput } from "./chat-file-tabs";
import { IconButton } from "@/components/ui/icon-button";
import { useCopy } from "@/components/ui/use-copy";
import { plainOutput } from "@/features/chats/model";

/**
 * A command's detail: `$ command`, its output and Copy, in one box at most 12 lines
 * tall that scrolls inside. It mounts when its row opens, at the output's last line,
 * where a command says how it went. The `$` is neither selected nor copied.
 */
export function OutputBox({
  id,
  command,
  output,
  onOpen,
  expanded = false,
  initialWrap = false,
}: {
  id: string;
  command: string;
  output?: string | null | undefined;
  onOpen?: ((output: ChatOutput, opener: HTMLElement) => void) | undefined;
  expanded?: boolean;
  initialWrap?: boolean;
}) {
  const view = useRef<HTMLDivElement>(null);
  const text = output ? plainOutput(output) : "";
  const [wrap, setWrap] = useState(initialWrap);
  const lines = `${command}\n${text}`.split("\n", 13);
  const long = lines.length > 12 || lines.some((line) => line.length > 80);
  const { copied, error, copy } = useCopy();
  useLayoutEffect(() => {
    const box = view.current;
    if (box) box.scrollTop = box.scrollHeight;
  }, []);
  return (
    <div
      className="chat-output"
      id={id}
      data-expanded={expanded ? "" : undefined}
      data-controls={long || expanded ? "" : undefined}
    >
      <div
        ref={view}
        className="chat-output-view"
        data-wrap={wrap ? "" : undefined}
        role="region"
        aria-label={`Output of ${command.split("\n")[0] ?? command}`}
        tabIndex={0}
      >
        <pre>
          <span aria-hidden="true" className="chat-output-prompt">
            {"$ "}
          </span>
          {command}
          {text ? `\n\n${text}` : ""}
        </pre>
      </div>
      <span className="chat-output-actions">
        {(long || expanded) && (
          <Button
            type="button"
            variant="ghost"
            size="xs"
            aria-pressed={wrap}
            onClick={() => setWrap(!wrap)}
          >
            <WrapText data-icon="inline-start" aria-hidden /> Wrap
          </Button>
        )}
        {long && onOpen && (
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={(event) =>
              onOpen({ command, text, wrap }, event.currentTarget)
            }
          >
            <PanelTopOpen data-icon="inline-start" aria-hidden /> Open in tab
          </Button>
        )}
        <IconButton
          label="Copy output"
          onClick={() =>
            void copy("Output", text ? `${command}\n\n${text}` : command)
          }
        >
          {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
        </IconButton>
      </span>
      {error && (
        <span className="sr-only" role="status">
          {error}
        </span>
      )}
    </div>
  );
}
