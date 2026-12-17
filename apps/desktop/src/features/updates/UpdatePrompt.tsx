import { useState } from "react";
import { LoaderCircle } from "lucide-react";
import { FloatingPromptCard } from "@/components/ui/floating-prompt-card";
import { Presence } from "@/components/ui/motion";
import { Progress } from "@/components/ui/progress";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { useUpdateNotice, type UpdatePromptAction } from "./update-state";

/**
 * Renders manual download progress, ready, manual-install, and failed app
 * update prompts in the shared bottom-right `FloatingPromptCard`, independent of
 * the bottom-centre `StatusLineRegion`.
 */
export function UpdatePrompt({
  suppressed = false,
}: {
  /** Suppressed on Settings > About, which already displays the update inline. */
  suppressed?: boolean | undefined;
}) {
  const notice = useUpdateNotice();
  const prompt = suppressed ? undefined : notice;
  const statusLine = useStatusLine();
  const [linkRunning, setLinkRunning] = useState(false);
  const [primaryRunning, setPrimaryRunning] = useState(false);

  async function act(slot: "link" | "primary", action: UpdatePromptAction) {
    const setBusy = slot === "link" ? setLinkRunning : setPrimaryRunning;
    setBusy(true);
    try {
      await action.run();
    } catch (reason) {
      const failure = describeFailure(reason, action.what);
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: action.run },
        }),
      });
    } finally {
      setBusy(false);
    }
  }

  const description =
    prompt === undefined ? undefined : prompt.progress === undefined ? (
      prompt.description
    ) : prompt.progress === null ? (
      <span className="flex items-center gap-2">
        <LoaderCircle
          className="size-3.5 shrink-0 animate-spin"
          aria-hidden="true"
        />
        <span>{prompt.description}</span>
      </span>
    ) : (
      <span className="flex flex-col gap-1.5">
        <span>{prompt.description}</span>
        <span className="flex items-center gap-2">
          <Progress aria-label="Download progress" value={prompt.progress} />
          <span className="tabular-nums">{prompt.progress}%</span>
        </span>
      </span>
    );

  return (
    <>
      {/* Mount the live region before any background update can arrive. */}
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {prompt && prompt.tone !== "attention"
          ? `${prompt.title} ${prompt.reference}. ${prompt.description}`
          : ""}
      </div>
      <Presence>
        {prompt && (
          <FloatingPromptCard
            key="app-update"
            tone={prompt.tone}
            title={prompt.title}
            reference={prompt.reference}
            description={description}
            {...(prompt.details !== undefined && { details: prompt.details })}
            {...(prompt.linkAction && {
              linkAction: {
                label: prompt.linkAction.label,
                disabled: linkRunning,
                onClick: () => {
                  if (!linkRunning && prompt.linkAction)
                    void act("link", prompt.linkAction);
                },
              },
            })}
            {...(prompt.primaryAction && {
              primaryAction: {
                label: prompt.primaryAction.label,
                ...(prompt.primaryAction.icon !== undefined && {
                  icon: prompt.primaryAction.icon,
                }),
                busy: primaryRunning,
                onClick: () => {
                  if (!primaryRunning && prompt.primaryAction)
                    void act("primary", prompt.primaryAction);
                },
              },
            })}
            onDismiss={prompt.onDismiss}
          />
        )}
      </Presence>
    </>
  );
}
