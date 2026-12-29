import { useState } from "react";
import { Button } from "@/components/ui/button";
import type { TodayOperation } from "./TodayAttention";

export function TodayMessage({
  label,
  disabled,
  send,
  sendNow,
  perform,
}: {
  label: string;
  disabled: boolean;
  send: (words: string) => Promise<void>;
  sendNow?: (words: string) => Promise<void>;
  perform: (operation: TodayOperation) => void;
}) {
  const [draft, setDraft] = useState("");
  function submit(immediate: boolean) {
    const words = draft.trim();
    if (!words || disabled) return;
    perform({
      message: immediate ? "Message sent" : "Sending message",
      delayed: !immediate,
      failureAction: "send the message",
      send: async () => {
        await (immediate ? (sendNow ?? send) : send)(words);
        setDraft((current) => (current === draft ? "" : current));
      },
    });
  }
  return (
    <form
      className="flex flex-wrap items-end gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      <textarea
        aria-label={label}
        placeholder={label + "…"}
        className="min-w-0 flex-1 rounded-md border border-input bg-transparent px-3 py-2 text-sm focus-visible:ring-2 focus-visible:ring-ring"
        rows={1}
        value={draft}
        onChange={(event) => setDraft(event.currentTarget.value)}
        onKeyDown={(event) => {
          if (
            event.key === "Enter" &&
            !event.nativeEvent.isComposing &&
            (event.metaKey || event.ctrlKey)
          ) {
            event.preventDefault();
            submit(Boolean(sendNow));
          }
        }}
      />
      <Button type="submit" size="sm" disabled={disabled || !draft.trim()}>
        Send message
      </Button>
    </form>
  );
}
