/** One thing that needs the person, drawn as a card in the reading. */
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import "./agent-chat.css";

export function IssueCard({
  icon = "warning",
  title,
  text,
  children,
  actions,
}: {
  icon?: "warning" | "approval" | "failed";
  title: string;
  text?: ReactNode;
  children?: ReactNode;
  actions: ReactNode;
}) {
  return (
    <section className="agent-issue" data-tone={icon} role="status">
      <div className="agent-issue-title">
        <DesktopIcon
          name={icon === "approval" ? "ShieldCheck" : "TriangleAlert"}
          size={16}
        />
        <strong>{title}</strong>
      </div>
      {text && <p>{text}</p>}
      {children}
      <div className="agent-issue-actions">{actions}</div>
    </section>
  );
}

/** A button of an issue card: the first is filled, the others raised. */
export function IssueButton({
  primary = false,
  ...props
}: ComponentProps<typeof Button> & { primary?: boolean }) {
  return (
    <Button
      type="button"
      variant={primary ? "default" : "paper"}
      size="control"
      {...props}
    />
  );
}
