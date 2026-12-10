import { useState } from "react";
import { ArrowUp, ChartNoAxesColumn } from "lucide-react";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { StaticHtmlStage } from "@/features/attachments/StaticHtmlStage";
import { BlockHeader } from "@/features/markdown/BlockHeader";
import "./rich-blocks.css";

const kpiSchema = z.object({
  label: z.string().min(1),
  value: z.union([z.string(), z.number()]),
  delta: z.string().optional(),
  tone: z.enum(["neutral", "positive", "caution", "negative"]).optional(),
});

const barSchema = z.object({
  label: z.string().min(1),
  value: z.number().finite().nonnegative(),
  display: z.string().optional(),
  tone: z.enum(["neutral", "accent", "positive", "caution"]).optional(),
});

const viewSchema = z.object({
  id: z.string().min(1),
  label: z.string().min(1),
  kpis: z.array(kpiSchema).max(12).optional(),
  bars: z.array(barSchema).max(24).optional(),
  prompt: z.string().optional(),
  actionLabel: z.string().optional(),
});

const structuredVisualSchema = z
  .object({
    kind: z.literal("chart").optional(),
    title: z.string().min(1),
    subtitle: z.string().optional(),
    kpis: z.array(kpiSchema).max(12).optional(),
    bars: z.array(barSchema).max(24).optional(),
    views: z.array(viewSchema).min(1).max(8).optional(),
    prompt: z.string().optional(),
    actionLabel: z.string().optional(),
  })
  .refine(
    (data) =>
      Boolean(data.views?.length) ||
      Boolean(data.kpis?.length) ||
      Boolean(data.bars?.length),
    { message: "Visual block requires at least one view, KPI, or bar." },
  );

const htmlVisualSchema = z.object({
  kind: z.enum(["html", "svg"]),
  title: z.string().min(1).optional(),
  subtitle: z.string().optional(),
  html: z.string().min(1),
  prompt: z.string().optional(),
  actionLabel: z.string().optional(),
});

type StructuredVisual = z.infer<typeof structuredVisualSchema>;
type BarItem = z.infer<typeof barSchema>;

type ParsedVisual =
  | { kind: "structured"; data: StructuredVisual }
  | {
      kind: "html";
      title: string;
      showTitle: boolean;
      subtitle?: string | undefined;
      html: string;
      prompt?: string | undefined;
      actionLabel?: string | undefined;
    }
  | { kind: "invalid"; reason: string };

const HTML_SNIPPET_RE =
  /^<(?:!doctype\s+html|html|svg|div|section|main|figure|article|table|style)\b/i;

function parseVisualPayload(source: string): ParsedVisual {
  const trimmed = source.trim();
  if (!trimmed) {
    return { kind: "invalid", reason: "Empty visual block." };
  }

  if (trimmed.startsWith("{")) {
    let parsed: unknown;
    try {
      parsed = JSON.parse(trimmed);
    } catch {
      return {
        kind: "invalid",
        reason: "Malformed visual JSON; showing source.",
      };
    }

    const htmlCandidate = htmlVisualSchema.safeParse(parsed);
    if (htmlCandidate.success) {
      return {
        kind: "html",
        title: htmlCandidate.data.title ?? "Visual Snapshot",
        showTitle: htmlCandidate.data.title !== undefined,
        html: htmlCandidate.data.html,
        ...(htmlCandidate.data.subtitle !== undefined && {
          subtitle: htmlCandidate.data.subtitle,
        }),
        ...(htmlCandidate.data.prompt !== undefined && {
          prompt: htmlCandidate.data.prompt,
        }),
        ...(htmlCandidate.data.actionLabel !== undefined && {
          actionLabel: htmlCandidate.data.actionLabel,
        }),
      };
    }

    const chartCandidate = structuredVisualSchema.safeParse(parsed);
    if (chartCandidate.success) {
      return { kind: "structured", data: chartCandidate.data };
    }

    return {
      kind: "invalid",
      reason: "Invalid visual schema; showing source.",
    };
  }

  if (HTML_SNIPPET_RE.test(trimmed)) {
    return {
      kind: "html",
      title: /^<svg\b/i.test(trimmed) ? "SVG Visual" : "Visual Snapshot",
      showTitle: false,
      html: trimmed,
    };
  }

  return {
    kind: "invalid",
    reason: "Unsupported visual block payload; showing source.",
  };
}

/** Uses typographic minus U+2212 on leading negative signs for diffs and values. */
function formatSignedText(value: string | number): string {
  const raw = String(value);
  return raw.startsWith("-") ? `\u2212${raw.slice(1)}` : raw;
}

function truncateLabel(label: string, maxChars = 19): string {
  return label.length > maxChars ? `${label.slice(0, maxChars - 1)}…` : label;
}

const CHART_WIDTH = 480;
const TRACK_X = 148;
const TRACK_WIDTH = 248;
const VALUE_X = 406;
const ROW_STEP = 28;
const BAR_HEIGHT = 18;

function BarChart({ title, bars }: { title: string; bars: BarItem[] }) {
  const maxVal = bars.reduce((max, item) => Math.max(max, item.value), 0);
  const height = Math.max(ROW_STEP, bars.length * ROW_STEP);

  return (
    <div
      className="rich-chart-wrap"
      tabIndex={0}
      role="region"
      aria-label="Scrollable chart"
    >
      <svg
        className="rich-chart-svg"
        viewBox={`0 0 ${CHART_WIDTH} ${height}`}
        style={{ minWidth: CHART_WIDTH }}
        role="img"
        aria-label={`${title} bar chart`}
      >
        {bars.map((bar, index) => {
          const y = index * ROW_STEP + 5;
          const ratio =
            maxVal > 0 ? Math.max(0, Math.min(1, bar.value / maxVal)) : 0;
          const barWidth =
            bar.value > 0 ? Math.max(4, Math.round(ratio * TRACK_WIDTH)) : 0;
          const valueLabel = formatSignedText(bar.display ?? bar.value);
          return (
            <g key={`${bar.label}-${index}`}>
              <text x={0} y={y + 13} fontSize={12}>
                {truncateLabel(bar.label)}
              </text>
              <rect
                className="rich-chart-track"
                x={TRACK_X}
                y={y}
                width={TRACK_WIDTH}
                height={BAR_HEIGHT}
                rx={4}
              />
              {barWidth > 0 && (
                <rect
                  className="rich-chart-bar"
                  data-tone={bar.tone ?? "neutral"}
                  x={TRACK_X}
                  y={y}
                  width={barWidth}
                  height={BAR_HEIGHT}
                  rx={4}
                />
              )}
              <text
                className="rich-chart-value"
                x={VALUE_X}
                y={y + 13}
                fontSize={12}
              >
                {valueLabel}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

export type InlineVisualCardProps = {
  source: string;
  onSendToChat?: ((prompt: string, title?: string) => void) | undefined;
  onOpenPreview?: ((source: string, title: string) => void) | undefined;
};

/**
 * Renders a `visual` / `ticketd-visual` fenced block as either a schema-validated
 * KPI/chart card or a sandboxed `StaticHtmlStage` frame with host-confirmed actions.
 */
export function InlineVisualCard({
  source,
  onSendToChat,
  onOpenPreview,
}: InlineVisualCardProps) {
  const [selectedViewId, setSelectedViewId] = useState<string | null>(null);
  const parsed = parseVisualPayload(source);

  if (parsed.kind === "invalid") {
    return (
      <div className="rich-card">
        <div className="rich-card-error" role="alert">
          {parsed.reason}
        </div>
        <div className="markdown-code-block">
          <BlockHeader label="visual">
            <CopyButton
              label="Copy visual source"
              text={source}
              size="icon-card"
            />
          </BlockHeader>
          <pre tabIndex={0}>
            <code>{source}</code>
          </pre>
        </div>
      </div>
    );
  }

  if (parsed.kind === "html") {
    const explicitPrompt = parsed.prompt?.trim();
    const prompt = explicitPrompt || `Follow up on "${parsed.title}"`;
    const actionLabel = parsed.actionLabel?.trim() || "Send to Chat";

    return (
      <section className="rich-card" aria-label={parsed.title}>
        {(parsed.showTitle || parsed.subtitle) && (
          <div className="rich-card-head">
            <div className="rich-card-head-text">
              {parsed.showTitle && (
                <div className="rich-card-title">{parsed.title}</div>
              )}
              {parsed.subtitle && (
                <div className="rich-card-subtitle">{parsed.subtitle}</div>
              )}
            </div>
          </div>
        )}
        <div className="rich-visual-frame">
          <StaticHtmlStage
            title={parsed.title}
            content={parsed.html}
            renderUnusable={(reason) => (
              <div className="rich-visual-unusable" role="alert">
                {reason}
              </div>
            )}
          />
        </div>
        {(onSendToChat || onOpenPreview) && (
          <div className="rich-card-footer">
            {onSendToChat && explicitPrompt && (
              <span className="rich-card-footer-note">{explicitPrompt}</span>
            )}
            <div className="rich-card-footer-actions">
              {onOpenPreview && (
                <Button
                  type="button"
                  variant="ghost"
                  size="compact-caption"
                  onClick={() => onOpenPreview(source, parsed.title)}
                >
                  Open in Preview
                </Button>
              )}
              {onSendToChat && (
                <Button
                  type="button"
                  size="compact-caption"
                  onClick={() => onSendToChat(prompt, parsed.title)}
                >
                  <ArrowUp aria-hidden />
                  {actionLabel}
                </Button>
              )}
            </div>
          </div>
        )}
      </section>
    );
  }

  const { data } = parsed;
  const views = data.views ?? [];
  const activeView =
    views.find((view) => view.id === selectedViewId) ?? views[0];
  const kpis = activeView?.kpis ?? data.kpis ?? [];
  const bars = activeView?.bars ?? data.bars ?? [];
  const explicitPrompt = activeView?.prompt?.trim() || data.prompt?.trim();
  const prompt =
    explicitPrompt ||
    (activeView
      ? `Follow up on "${data.title}" (${activeView.label})`
      : `Follow up on "${data.title}"`);
  const actionLabel =
    activeView?.actionLabel?.trim() ||
    data.actionLabel?.trim() ||
    "Send to Chat";

  return (
    <section className="rich-card" aria-label={data.title}>
      <div className="rich-card-head">
        <div className="rich-card-head-text">
          <div className="rich-card-title rich-chart-title">
            <ChartNoAxesColumn aria-hidden size={14} />
            <span>{data.title}</span>
          </div>
          {data.subtitle && (
            <div className="rich-card-subtitle">{data.subtitle}</div>
          )}
        </div>
        {views.length > 0 && (
          <div
            className="rich-card-views"
            role="group"
            aria-label="Visual views"
          >
            {views.map((view) => (
              <button
                key={view.id}
                type="button"
                className="rich-card-view-btn"
                aria-pressed={view.id === activeView?.id}
                onClick={() => setSelectedViewId(view.id)}
              >
                {view.label}
              </button>
            ))}
          </div>
        )}
      </div>

      <div className="rich-card-body">
        {kpis.length > 0 && (
          <div className="rich-kpi-grid">
            {kpis.map((kpi, index) => (
              <div key={`${kpi.label}-${index}`} className="rich-kpi-item">
                <span className="rich-kpi-label">{kpi.label}</span>
                <span className="rich-kpi-val">
                  {formatSignedText(kpi.value)}
                </span>
                {kpi.delta && (
                  <span
                    className="rich-kpi-delta"
                    data-tone={kpi.tone ?? "neutral"}
                  >
                    {formatSignedText(kpi.delta)}
                  </span>
                )}
              </div>
            ))}
          </div>
        )}
        {bars.length > 0 && <BarChart title={data.title} bars={bars} />}
      </div>

      {onSendToChat && (
        <div className="rich-card-footer">
          {explicitPrompt && (
            <span className="rich-card-footer-note">{explicitPrompt}</span>
          )}
          <div className="rich-card-footer-actions">
            <Button
              type="button"
              size="compact-caption"
              onClick={() => onSendToChat(prompt, data.title)}
            >
              <ArrowUp aria-hidden />
              {actionLabel}
            </Button>
          </div>
        </div>
      )}
    </section>
  );
}
