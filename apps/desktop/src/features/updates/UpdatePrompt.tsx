import { lazyView } from "@/app/lazy-view";
import { useVisited } from "@/hooks/use-visited";
import { useUpdateNotice } from "./update-state";

const LazyUpdatePromptCard = lazyView(() =>
  import("./UpdatePromptCard").then((module) => module.UpdatePromptCard),
);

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
  const seen = useVisited(prompt !== undefined);

  return (
    <>
      {/* Mount the live region before any background update can arrive. */}
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {prompt && prompt.tone !== "attention"
          ? `${prompt.title} ${prompt.reference}. ${prompt.description}`
          : ""}
      </div>
      {seen && <LazyUpdatePromptCard prompt={prompt} />}
    </>
  );
}
