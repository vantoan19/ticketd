import { useState } from "react";
import { FloatingPromptCard } from "@/components/ui/floating-prompt-card";
import { Presence } from "@/components/ui/motion";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { DownloadProgress } from "./DownloadProgress";
import type { UpdatePromptAction, UpdatePromptModel } from "./update-state";

export function UpdatePromptCard({
  prompt,
}: {
  prompt: UpdatePromptModel | undefined;
}) {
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
    prompt === undefined ? undefined : (
      <DownloadProgress
        description={prompt.description}
        progress={prompt.progress}
      />
    );

  return (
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
  );
}
