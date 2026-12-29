import { useState } from "react";
import { Plug } from "lucide-react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { z } from "zod";
import type { PendingRequest } from "./model";
import {
  approvalWarnings,
  showHiddenCharacters,
} from "./connector-approval-warnings";

type Approval = NonNullable<PendingRequest["connector_approval"]>;
type Preview = NonNullable<Approval["preview"]>;
type ApprovalView = "preview" | "exact";

function legacyPreview(exact: string): Preview | undefined {
  try {
    const parsed = z.object({ text: z.string() }).safeParse(JSON.parse(exact));
    return parsed.success
      ? { kind: "change", replacement: parsed.data.text }
      : undefined;
  } catch {
    return undefined;
  }
}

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
        components={{
          a: ({ children }) => (
            <span className="chat-connector-link">{children}</span>
          ),
          img: ({ alt }) => <span>{alt ? `[Image: ${alt}]` : "[Image]"}</span>,
        }}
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
            <dd>{preview.replacement}</dd>
          </div>
        </dl>
      );
    case "delete":
      return null;
  }
}

export function ConnectorApprovalDetails({ approval }: { approval: Approval }) {
  const [view, setView] = useState<ApprovalView>("preview");
  const preview = approval.preview ?? legacyPreview(approval.exact);
  return (
    <div className="chat-connector-approval">
      <p className="chat-connector-place">
        <Plug aria-hidden />
        <span>{approval.place}</span>
      </p>
      {preview && preview.kind !== "delete" && (
        <SegmentedControl
          className="justify-self-start"
          aria-label="Approval input"
          value={view}
          onValueChange={setView}
          options={[
            { value: "preview", label: "Preview" },
            { value: "exact", label: "Exact text" },
          ]}
        />
      )}
      {preview && preview.kind !== "delete" && view === "preview" ? (
        <ApprovalPreview preview={preview} before={approval.before} />
      ) : (
        <pre className="chat-connector-exact" aria-label="Exact text">
          {showHiddenCharacters(approval.exact)}
        </pre>
      )}
    </div>
  );
}

/** Stays beside the decision buttons while the preview scrolls. */
export function ConnectorApprovalWarnings({
  approval,
}: {
  approval: Approval;
}) {
  const preview = approval.preview ?? legacyPreview(approval.exact);
  const markdown =
    preview?.kind === "page" || preview?.kind === "comment"
      ? preview.markdown
      : "";
  const warnings = approvalWarnings(markdown, approval.exact, approval.place);
  if (preview?.kind === "delete")
    warnings.unshift("This delete can’t be undone.");
  if (preview?.kind === "change" && approval.before === null) {
    warnings.unshift(
      "This tool can’t show the current text. Review the replacement before allowing the change.",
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
      <AlertDescription>{warnings.join(" ")}</AlertDescription>
    </Alert>
  );
}
