import { attachQuietScroll } from "@/features/tickets/detail-scroll";
import { useLayoutEffect, useRef, useState } from "react";
import { Check, Copy, PanelTopOpen, TextWrap } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import type { ChatOutput } from "./chat-file-tabs";
import { IconButton } from "@/components/ui/icon-button";
import { useCopy } from "@/components/ui/use-copy";
import { plainOutput } from "@/features/chats/model";

const TOLERANCE = 1;

function clipsOutputWidth(view: HTMLElement, output: HTMLElement | null) {
  if (!output || view.scrollWidth - view.clientWidth <= TOLERANCE) return false;
  if (output.scrollWidth - output.clientWidth > TOLERANCE) return true;

  // WebKit can include the vertical scrollbar in a block's layout width.
  // Check whether the text reaches past the scrollbar's visible edge.
  const lines = document.createRange();
  lines.selectNodeContents(output);
  const textEdge = lines.getBoundingClientRect().right;
  return (
    textEdge - output.getBoundingClientRect().left - view.clientWidth >
    TOLERANCE
  );
}

/** The same command and output block in a Step, an output tab or a task log. */
export function OutputBox({
  id,
  command = "",
  output,
  onOpen,
  expanded = false,
  initialWrap = false,
  details,
  following,
  onFollowingChange,
  streaming = false,
  empty,
  label,
  copyOutputOnly = false,
}: {
  id: string;
  command?: string | undefined;
  output?: string | null | undefined;
  onOpen?: ((output: ChatOutput, opener: HTMLElement) => void) | undefined;
  expanded?: boolean;
  initialWrap?: boolean;
  details?: string | undefined;
  following?: boolean | undefined;
  onFollowingChange?: ((following: boolean) => void) | undefined;
  streaming?: boolean;
  empty?: string | undefined;
  label?: string | undefined;
  copyOutputOnly?: boolean;
}) {
  const view = useRef<HTMLDivElement>(null);
  const outputView = useRef<HTMLPreElement>(null);
  const text = output ? plainOutput(output) : "";
  const [wrap, setWrap] = useState(initialWrap);
  const [clipped, setClipped] = useState({ width: false, height: false });
  const { copied, error, copy } = useCopy();
  useLayoutEffect(() => {
    if (view.current) return attachQuietScroll(view.current);
  }, []);
  useLayoutEffect(() => {
    const box = view.current;
    if (!box) return;
    const measure = () => {
      const width = clipsOutputWidth(box, outputView.current);
      const height = box.scrollHeight - box.clientHeight > TOLERANCE;
      setClipped((last) =>
        last.width === width && last.height === height
          ? last
          : { width, height },
      );
    };
    measure();
    document.fonts?.addEventListener("loadingdone", measure);
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(box);
    for (const child of box.children) observer?.observe(child);
    return () => {
      observer?.disconnect();
      document.fonts?.removeEventListener("loadingdone", measure);
    };
  }, [text, command, streaming, empty, wrap]);
  useLayoutEffect(() => {
    const box = view.current;
    if (box && following) box.scrollTop = box.scrollHeight;
  }, [text, following, wrap]);

  const showWrap = wrap || clipped.width;
  const showOpen = onOpen && (clipped.width || clipped.height);
  const copyText =
    copyOutputOnly && text
      ? text
      : [command, text].filter(Boolean).join("\n\n");
  return (
    <div
      className="chat-output"
      id={id}
      data-expanded={expanded ? "" : undefined}
    >
      <div className="chat-output-block">
        <div
          ref={view}
          className="chat-output-view q-scroll"
          data-wrap={wrap ? "" : undefined}
          role="region"
          aria-label={
            label ??
            (command ? `Output of ${command.split("\n", 1)[0]}` : "Output")
          }
          tabIndex={0}
          onScroll={
            onFollowingChange &&
            ((event) => {
              const box = event.currentTarget;
              onFollowingChange(
                box.scrollHeight - box.scrollTop - box.clientHeight < 8,
              );
            })
          }
          onKeyDown={
            onFollowingChange &&
            ((event) => {
              if (event.key === "End") onFollowingChange(true);
            })
          }
        >
          {command && (
            <pre className="chat-output-command">
              <span aria-hidden="true" className="chat-output-prompt">
                {"$ "}
              </span>
              {command}
            </pre>
          )}
          {command && text && "\n\n"}
          {(text || streaming || empty) && (
            <pre ref={outputView} className="chat-output-text">
              {text ||
                (!streaming && empty && (
                  <span className="chat-output-empty">{empty}</span>
                ))}
              {streaming && <span className="chat-output-caret" aria-hidden />}
            </pre>
          )}
        </div>
        <div className="chat-output-copy">
          <IconButton
            label="Copy output"
            onClick={() => void copy("Output", copyText)}
          >
            {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
          </IconButton>
        </div>
      </div>
      {(details || showWrap || showOpen) && (
        <div className="chat-output-footer">
          <span className="chat-output-details">{details}</span>
          {showWrap && (
            <Button
              type="button"
              variant="ghost"
              size="compact-caption"
              aria-pressed={wrap}
              onClick={() => setWrap(!wrap)}
            >
              <TextWrap data-icon="inline-start" aria-hidden /> Wrap
            </Button>
          )}
          {showOpen && (
            <Button
              type="button"
              variant="ghost"
              size="compact-caption"
              onClick={(event) =>
                onOpen({ command, text, wrap }, event.currentTarget)
              }
            >
              <PanelTopOpen data-icon="inline-start" aria-hidden /> Open in tab
            </Button>
          )}
        </div>
      )}
      {error && (
        <span className="sr-only" role="status">
          {error}
        </span>
      )}
    </div>
  );
}
