import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import type { PendingRequest } from "./model";
import {
  approvalWarnings,
  isDeleteApproval,
  showHiddenCharacters,
} from "./connector-approval-warnings";
import {
  type ExactField,
  exactFields,
  namedItem,
} from "./connector-exact-text";
import { inlineChanges } from "./connector-inline-changes";
import { placeAddress } from "./connector-steps";

type Approval = NonNullable<PendingRequest["connector_approval"]>;
type Preview = NonNullable<Approval["preview"]>;
type Passage = Extract<Preview, { kind: "comparison" }>["passages"][number];
type ApprovalView = "preview" | "exact";

const changesPage = ({ connector, place }: Approval) =>
  connector === "notion" || place.includes("/wiki/");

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

/** The start of a long text; the rest is one press away. */
function Clip({ source, children }: { source: string; children: ReactNode }) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || open) return;
    const measure = () =>
      setCut(element.scrollHeight > element.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [source, open]);
  const lines = source.split("\n").length;
  return (
    <>
      <div
        ref={box}
        id={id}
        className="chat-connector-clip"
        data-open={open ? "" : undefined}
        data-cut={cut && !open ? "" : undefined}
      >
        {children}
      </div>
      {(cut || open) && (
        <Button
          type="button"
          variant="ghost"
          size="quiet"
          data-command-more=""
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen(!open)}
        >
          {open
            ? "Show less"
            : lines > 1
              ? `Show all ${lines} lines`
              : "Show all text"}
        </Button>
      )}
    </>
  );
}

function Fields({ children }: { children: ReactNode }) {
  return <dl className="chat-connector-fields">{children}</dl>;
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function FieldValue({ value }: { value: string }) {
  const text = showHiddenCharacters(value);
  return value.includes("\n") || value.length > 200 ? (
    <Clip source={value}>
      <div className="chat-connector-exact">{text}</div>
    </Clip>
  ) : (
    <span>{text}</span>
  );
}

function ExactText({ approval }: { approval: Approval }) {
  const fields = exactFields(approval.exact);
  if (!fields)
    return (
      <pre className="chat-connector-exact">
        {showHiddenCharacters(approval.exact)}
      </pre>
    );
  return (
    <Fields>
      {fields.map(({ label, value }, index) => (
        <Field key={index} label={showHiddenCharacters(label)}>
          {label === "Inside" && approval.place_title && (
            <span>{showHiddenCharacters(approval.place_title)} </span>
          )}
          <FieldValue value={value} />
        </Field>
      ))}
    </Fields>
  );
}

function PassageChanges({ before, after }: Passage) {
  return (
    <p>
      {inlineChanges(before, after).map(({ kind, text }, index) => {
        const shown = showHiddenCharacters(text);
        if (kind === "same") return shown;
        const Mark = kind === "removed" ? "del" : "ins";
        return (
          <Mark key={index}>
            <span className="sr-only">
              {kind === "removed" ? "Removed: " : "Added: "}
            </span>
            {shown}
          </Mark>
        );
      })}
    </p>
  );
}

/** The fields of an issue, or the passages of a page with the words that change. */
function Comparison({
  approval,
  passages,
}: {
  approval: Approval;
  passages: Passage[];
}) {
  const page = changesPage(approval);
  const inline = ({ label, before, after }: Passage) =>
    !page && label && !`${before}${after}`.includes("\n");
  const value = (text: string) => showHiddenCharacters(text) || "None";
  const fields = passages.filter(inline);
  const texts = passages.filter((passage) => !inline(passage));
  return (
    <>
      {fields.length > 0 && (
        <dl className="chat-connector-changes">
          {fields.map(({ label, before, after }, index) => (
            <div key={index}>
              <dt>{label}</dt>
              <dd>
                <del>{value(before)}</del>
                <DesktopIcon name="ArrowRight" size={14} label="becomes" />
                <ins>{value(after)}</ins>
              </dd>
            </div>
          ))}
        </dl>
      )}
      {texts.length > 0 && (
        <Clip source={texts.map(({ after }) => after).join("\n")}>
          <div className="chat-connector-passages">
            {texts.map((passage, index) => (
              <section key={index}>
                {passage.label && (
                  <h4>{showHiddenCharacters(passage.label)}</h4>
                )}
                <PassageChanges {...passage} />
              </section>
            ))}
          </div>
        </Clip>
      )}
      {page && (
        <p className="chat-connector-rest">
          The rest of the page stays as it is.
        </p>
      )}
    </>
  );
}

function ApprovalPreview({
  approval,
  preview,
  item,
  sent,
}: {
  approval: Approval;
  preview: Preview;
  /** The field the toolbar already shows. */
  item: ExactField | undefined;
  sent: boolean;
}) {
  const { account, before } = approval;
  switch (preview.kind) {
    case "page":
      return (
        <Clip source={preview.markdown}>
          <h3 className="chat-connector-page-title">{preview.title}</h3>
          <OfflineMarkdown source={preview.markdown} />
        </Clip>
      );
    case "comment":
      return (
        <div className="chat-connector-comment">
          {account && (
            <span className="chat-connector-avatar" aria-hidden="true">
              {account.charAt(0).toUpperCase()}
            </span>
          )}
          <div>
            {(account || !sent) && (
              <p className="chat-connector-author">
                {account && <span>{account}</span>}
                {!sent && <small>Will be posted as you</small>}
              </p>
            )}
            <Clip source={preview.markdown}>
              <OfflineMarkdown source={preview.markdown} />
            </Clip>
          </div>
        </div>
      );
    case "change": {
      const fields = exactFields(preview.replacement)?.filter(
        ({ label, value }) => label !== item?.label || value !== item.value,
      ) ?? [{ label: "New text", value: preview.replacement }];
      return (
        <dl className="chat-connector-fields" data-new="">
          {before !== null && (
            <Field label="Current text">
              <FieldValue value={before} />
            </Field>
          )}
          {fields.map(({ label, value }, index) => (
            <Field key={index} label={showHiddenCharacters(label)}>
              <FieldValue value={value} />
            </Field>
          ))}
        </dl>
      );
    }
    case "comparison":
      return <Comparison approval={approval} passages={preview.passages} />;
    case "delete":
      return <ExactText approval={approval} />;
  }
}

/** The name people know, beside the exact place it stands for. */
function Place({
  approval: { place, place_title },
  item,
}: {
  approval: Approval;
  item: ExactField | undefined;
}) {
  if (item) {
    const text = showHiddenCharacters(`${item.label} ${item.value}`);
    return (
      <Tooltip content={text} overflowOnly>
        <strong>{text}</strong>
      </Tooltip>
    );
  }
  // Nothing else names this place, so it wraps instead of being cut.
  if (!place_title)
    return <span data-whole="">{showHiddenCharacters(place)}</span>;
  const name = showHiddenCharacters(place_title);
  const title = (
    <Tooltip content={name} overflowOnly>
      <span>{name}</span>
    </Tooltip>
  );
  const address = showHiddenCharacters(placeAddress(place) ?? "");
  return address ? (
    <>
      {title}{" "}
      <Tooltip content={address}>
        <small>{address.replace(/^https:\/\/(?:www\.)?/, "")}</small>
      </Tooltip>
    </>
  ) : (
    <>
      <strong>{showHiddenCharacters(place)}</strong> {title}
    </>
  );
}

export function ConnectorApprovalDetails({
  approval,
  action = "",
  sent = false,
  footer,
}: {
  approval: Approval;
  /** What the agent asked to do: "change a job". */
  action?: string;
  /** The Step that already sent it, instead of the request that asks to. */
  sent?: boolean;
  footer?: ReactNode;
}) {
  const [view, setView] = useState<ApprovalView>("preview");
  const { preview, place, service } = approval;
  const twoViews = preview && preview.kind !== "delete";
  const exact = !twoViews || view === "exact";
  // The title already names the service; what changes there says more.
  const item =
    twoViews && place === service
      ? namedItem(approval.exact, action)
      : undefined;
  return (
    <div className="chat-connector-approval">
      {(twoViews || place !== service) && (
        <div className="chat-connector-toolbar">
          <p className="chat-connector-place">
            <Place approval={approval} item={item} />
          </p>
          {twoViews && (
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
      )}
      <div
        className="chat-connector-input"
        data-exact={exact ? "" : undefined}
        role={sent ? undefined : "region"}
        aria-label={sent ? undefined : "Proposed input"}
        tabIndex={sent ? undefined : 0}
      >
        {exact ? (
          <ExactText approval={approval} />
        ) : (
          <ApprovalPreview
            approval={approval}
            preview={preview}
            item={item}
            sent={sent}
          />
        )}
      </div>
      {footer}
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
    warnings.unshift(
      approval.service
        ? `${approval.service} can’t undo this.`
        : "This can’t be undone.",
    );
  const unseen = preview?.kind === "change" && approval.before === null;
  return (
    <>
      {warnings.length > 0 && (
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
      )}
      {unseen && (
        <Alert role="note" flat size="compact" data-connector-warnings="quiet">
          <AlertDescription>
            <DesktopIcon name="Info" size={16} />
            <WarningText text="These are only the new values. ticketd can’t see what is there now." />
          </AlertDescription>
        </Alert>
      )}
    </>
  );
}
