import { cn } from "cn";

/** `ready`, `blocked` and `unread` are ticket status vocabulary. Use `positive`
 * and `attention` for other good and needs-attention states, such as an active
 * Plan or the command-line check. */
export type StatusDotTone =
  | "ready"
  | "blocked"
  | "unread"
  | "checked"
  | "neutral"
  | "positive"
  | "attention"
  | "monitoring"
  | "recording";

const TONE_COLOR: Record<StatusDotTone, string> = {
  ready: "bg-status-ready",
  checked: "bg-status-checked",
  /** Blocked and failed: red. Amber is only for `attention`, "you are needed". */
  blocked: "bg-(--error-foreground)",
  unread: "bg-status-unread",
  neutral: "bg-status-neutral",
  positive: "bg-status-ready",
  attention: "bg-status-blocked",
  /** Background tasks keep running: the existing --teal token, as a quiet dot. */
  monitoring: "bg-(--teal)",
  /** The screen is being recorded: red, as on every recorder. */
  recording: "bg-(--error-foreground)",
};

/** A small colored dot. Always place it beside a word; color alone carries no meaning. */
export function StatusDot({
  tone,
  size = 6,
  className,
}: {
  tone: StatusDotTone;
  size?: number;
  className?: string;
}) {
  return (
    <span
      aria-hidden="true"
      data-slot="status-dot"
      data-tone={tone}
      className={cn(
        "inline-block shrink-0 rounded-full",
        TONE_COLOR[tone],
        className,
      )}
      // A page may size its dots with --status-dot-size.
      style={{
        width: `var(--status-dot-size, ${size}px)`,
        height: `var(--status-dot-size, ${size}px)`,
      }}
    />
  );
}
