import { useLayoutEffect, useRef, useState } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import type { PendingRequest } from "./model";
import {
  approvalWarnings,
  isDeleteApproval,
  showHiddenCharacters,
} from "./connector-approval-warnings";

type Approval = NonNullable<PendingRequest["connector_approval"]>;
type Preview = NonNullable<Approval["preview"]>;
type ApprovalView = "preview" | "exact";

const offlineComponents: Components = {
  a: ({ children }) => <span className="chat-connector-link">{children}</span>,
  img: ({ alt }) => <span>{alt ? `[Image: ${alt}]` : "[Image]"}</span>,
  table: ({ children }) => (
    <div
      className="markdown-table-scroll q-scroll"
      role="region"
      aria-label="Scrollable table"
      tabIndex={0}
      onKeyDown={(event) => {
        const table = event.currentTarget;
        if (
          event.altKey ||
          event.ctrlKey ||
          event.metaKey ||
          (event.key !== "ArrowLeft" && event.key !== "ArrowRight") ||
          table.scrollWidth <= table.clientWidth
        ) {
          return;
        }
        // WebKit may leave the focused table still for its arrow keys.
        event.preventDefault();
        const direction = event.key === "ArrowRight" ? 1 : -1;
        table.scrollLeft += (direction * table.clientWidth) / 8;
      }}
    >
      <table>{children}</table>
    </div>
  ),
};

/** Allow only passive Markdown. No product link handlers or remote resources. */
function OfflineMarkdown({ source }: { source: string }) {
  return (
    <div className="markdown-document chat-connector-markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        skipHtml
        urlTransform={() => ""}
        allowedElements={[
          "a",
          "blockquote",
          "br",
          "code",
          "del",
          "em",
          "h1",
          "h2",
          "h3",
          "h4",
          "h5",
          "h6",
          "hr",
          "img",
          "li",
          "ol",
          "p",
          "pre",
          "section",
          "strong",
          "sup",
          "table",
          "tbody",
          "td",
          "th",
          "thead",
          "tr",
          "ul",
        ]}
        components={offlineComponents}
      >
        {source}
      </ReactMarkdown>
    </div>
  );
}

function ApprovalPreview({
  preview,
  before,
}: {
  preview: Preview;
  before: string | null;
}) {
  switch (preview.kind) {
    case "page":
      return (
        <div className="chat-connector-paper">
          <h3 className="chat-connector-page-title">{preview.title}</h3>
          <OfflineMarkdown source={preview.markdown} />
        </div>
      );
    case "comment":
      return (
        <div className="chat-connector-paper">
          <OfflineMarkdown source={preview.markdown} />
        </div>
      );
    case "change":
      return (
        <dl className="chat-connector-preview">
          {before !== null && (
            <div>
              <dt>Current text</dt>
              <dd>{before}</dd>
            </div>
          )}
          <div>
            <dt>Replacement text</dt>
            <dd>{showHiddenCharacters(preview.replacement)}</dd>
          </div>
        </dl>
      );
    case "comparison":
      return (
        <ul
          className="chat-connector-comparison"
          role="list"
          aria-label="Passage changes"
        >
          {preview.passages.map(({ before, after }, index) => (
            <li key={index}>
              <del aria-label="Current text">
                {before === "" ? "Empty" : showHiddenCharacters(before)}
              </del>
              <ins aria-label="Replacement text">
                {after === "" ? "Empty" : showHiddenCharacters(after)}
              </ins>
            </li>
          ))}
        </ul>
      );
    case "delete":
      return null;
  }
}

export function ConnectorApprovalDetails({
  approval,
  focusable = false,
}: {
  approval: Approval;
  focusable?: boolean;
}) {
  const [view, setView] = useState<ApprovalView>("preview");
  const preview = approval.preview;
  return (
    <div className="chat-connector-approval">
      <div className="chat-connector-toolbar">
        <p className="chat-connector-place">
          <span>{approval.place}</span>
        </p>
        {preview && preview.kind !== "delete" && (
          <SegmentedControl
            className="shrink-0"
            variant="section"
            aria-label="Approval input"
            value={view}
            onValueChange={setView}
            options={[
              { value: "preview", label: "Preview" },
              { value: "exact", label: "Exact text" },
            ]}
          />
        )}
      </div>
      <div
        className="chat-connector-input"
        role={focusable ? "region" : undefined}
        aria-label={focusable ? "Proposed input" : undefined}
        tabIndex={focusable ? 0 : undefined}
      >
        {preview && preview.kind !== "delete" && view === "preview" ? (
          <ApprovalPreview preview={preview} before={approval.before} />
        ) : (
          <pre className="chat-connector-exact" aria-label="Exact text">
            {showHiddenCharacters(approval.exact)}
          </pre>
        )}
      </div>
    </div>
  );
}

function WarningText({ text }: { text: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [scrollable, setScrollable] = useState(false);
  useLayoutEffect(() => {
    const box = ref.current;
    if (!box) return;
    const measure = () => setScrollable(box.scrollHeight > box.clientHeight);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [text]);

  return (
    <span
      ref={ref}
      className="chat-connector-warning-text q-scroll"
      role={scrollable ? "region" : undefined}
      aria-label={scrollable ? "Approval warning" : undefined}
      tabIndex={scrollable ? 0 : undefined}
    >
      {text}
    </span>
  );
}

/** Stays beside the decision buttons while the preview scrolls. */
export function ConnectorApprovalWarnings({
  approval,
  id,
}: {
  approval: Approval;
  id?: string;
}) {
  const preview = approval.preview;
  const markdown =
    preview?.kind === "page" || preview?.kind === "comment"
      ? preview.markdown
      : "";
  const warnings = approvalWarnings(markdown, approval.exact, approval.place);
  if (isDeleteApproval(approval))
    warnings.unshift("This delete can’t be undone.");
  if (preview?.kind === "change" && approval.before === null) {
    warnings.unshift(
      "This tool can’t read the current values or check for changes before sending. The preview shows only the new values.",
    );
  }
  if (!warnings.length) return null;
  return (
    <Alert
      role="note"
      tone="attention"
      flat
      size="compact"
      data-connector-warnings=""
    >
      <AlertDescription id={id}>
        <DesktopIcon name="TriangleAlert" size={16} />
        <WarningText text={warnings.join(" ")} />
      </AlertDescription>
    </Alert>
  );
}
