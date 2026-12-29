import { useEffect, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient } from "@/features/chats/client";
import { rememberedPick } from "@/features/chats/harness-selection";
import { todayClient, type TodayGiveInput } from "@/lib/api/today";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { useTodaySend } from "./use-today-send";
import type { GiveChoice } from "./use-today-recipients";

type Attempt = {
  choice: GiveChoice;
  input: TodayGiveInput;
  state: "starting" | "failed";
  chat?: string;
  error?: string;
  details?: string;
};

export function useTodayGive() {
  const [attempts, setAttempts] = useState<Record<string, Attempt>>({});
  const delay = useTodaySend();
  const status = useStatusLine();
  const wrote = useWrote();
  const chat = useChatClient();

  function forget(key: string) {
    setAttempts((current) => {
      const remaining = { ...current };
      delete remaining[key];
      return remaining;
    });
  }

  function fail(key: string, attempt: Attempt, reason: unknown) {
    const failure = describeFailure(reason, "start the agent", {
      readable: true,
    });
    const details = failure.details;
    setAttempts((current) => ({
      ...current,
      [key]: {
        ...attempt,
        state: "failed",
        error: navigator.onLine
          ? `${attempt.choice.name} couldn’t start. ${failure.sentence}`
          : `${attempt.choice.name} couldn’t start. You’re offline.`,
        details,
      },
    }));
  }

  function queue(key: string, attempt: Attempt) {
    if (delay.pending) return false;
    const { choice, input } = attempt;
    const scheduled = delay.schedule({
      message: `${choice.name} started`,
      onCancel: () => forget(key),
      onError: (reason) => fail(key, attempt, reason),
      async send() {
        if (!navigator.onLine) throw new Error("The agent needs a connection.");
        const result = await todayClient.give(input);
        setAttempts((current) => ({
          ...current,
          [key]: { choice, input, state: "starting", chat: result.chat_id },
        }));
        await wrote();
        if (result.notice) status.show({ message: result.notice });
      },
    });
    if (scheduled)
      setAttempts((current) => ({
        ...current,
        [key]: { choice, input, state: "starting" },
      }));
    return scheduled;
  }

  function give(key: string, choice: GiveChoice, earlierChat?: string) {
    const previous = attempts[key];
    const same =
      previous?.choice.to.kind === choice.to.kind &&
      previous.choice.to.id === choice.to.id;
    const input: TodayGiveInput = same
      ? previous.input
      : {
          request_id: crypto.randomUUID(),
          row: earlierChat ? null : key,
          earlier_chat: earlierChat ?? null,
          to: choice.to,
          ...rememberedPick(choice.harness),
        };
    return queue(key, { choice, input, state: "starting" });
  }

  useEffect(() => {
    const starting = Object.entries(attempts).filter(
      ([, attempt]) => attempt.state === "starting" && attempt.chat,
    );
    if (!starting.length) return;
    let cancelled = false;
    let timer: number;
    async function poll() {
      const outcomes = await Promise.allSettled(
        starting.map(([, attempt]) => todayClient.giveStatus(attempt.chat!)),
      );
      if (cancelled) return;
      let pending = false;
      outcomes.forEach((outcome, index) => {
        const [key, attempt] = starting[index]!;
        if (outcome.status === "rejected") {
          fail(key, attempt, outcome.reason);
        } else if (outcome.value.state === "failed") {
          fail(key, attempt, new Error(outcome.value.message));
        } else if (outcome.value.state === "started") {
          forget(key);
          void wrote();
        } else {
          pending = true;
        }
      });
      if (pending) timer = window.setTimeout(() => void poll(), 1_000);
    }
    timer = window.setTimeout(() => void poll(), 500);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [attempts, wrote]);

  return {
    attempts,
    pending: delay.pending,
    give,
    retry(key: string) {
      const attempt = attempts[key];
      if (attempt) queue(key, attempt);
    },
    async stop(key: string) {
      const attempt = attempts[key];
      if (!attempt?.chat) return;
      try {
        await chat.stop(attempt.chat);
        forget(key);
        await wrote();
      } catch (reason) {
        fail(key, attempt, reason);
      }
    },
  };
}
