/** One thing that needs the person, drawn as a card in the reading. */
import { useState, type ComponentProps, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useCopy } from "@/components/ui/use-copy";
import "./agent-chat.css";

export function IssueCard({
  icon = "warning",
  presentation,
  title,
  text,
  children,
  actions,
}: {
  icon?: "warning" | "approval" | "failed";
  presentation?: "advice";
  title: string;
  text?: ReactNode;
  children?: ReactNode;
  actions: ReactNode;
}) {
  return (
    <section
      className="agent-issue"
      data-tone={icon}
      data-presentation={presentation}
      role="status"
    >
      <div className="agent-issue-title">
        {presentation !== "advice" && (
          <DesktopIcon
            name={icon === "approval" ? "ShieldCheck" : "TriangleAlert"}
            size={16}
          />
        )}
        <strong>{title}</strong>
      </div>
      {text && <p>{text}</p>}
      {children}
      <div className="agent-issue-actions">{actions}</div>
    </section>
  );
}

/** A button of an issue card: the primary action is filled. */
export function IssueButton({
  primary = false,
  ...props
}: ComponentProps<typeof Button> & { primary?: boolean }) {
  return (
    <Button
      type="button"
      variant={primary ? "default" : "edge"}
      size="control"
      {...props}
    />
  );
}
export function CopyDetails({ text }: { text: string }) {
  const { copy, copied } = useCopy();
  return (
    <IssueButton onClick={() => void copy("Details", text)}>
      {copied ? "Copied" : "Copy details"}
    </IssueButton>
  );
}

export function Undelivered({
  name,
  text,
  onRetry,
  onDiscard,
}: {
  name: string;
  text: string;
  onRetry: () => void;
  onDiscard: () => void;
}) {
  const [asking, setAsking] = useState(false);
  return (
    <>
      <IssueCard
        title="Request wasn’t delivered"
        text={`${name} didn’t receive the message. You can safely retry.`}
        actions={
          <>
            <IssueButton primary onClick={onRetry}>
              Try again
            </IssueButton>
            <IssueButton onClick={() => setAsking(true)}>Discard</IssueButton>
          </>
        }
      />
      <DialogShell
        open={asking}
        onOpenChange={setAsking}
        variant="centered"
        size="sm"
        title="Discard request?"
        primaryLabel="Discard request"
        blockedReason={null}
        busy={false}
        onSubmit={() => {
          setAsking(false);
          onDiscard();
        }}
      >
        <p className="agent-discard">The Agent never received this message.</p>
        <blockquote className="agent-discard-words">{text}</blockquote>
      </DialogShell>
    </>
  );
}
