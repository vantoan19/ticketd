import { useEffect, useRef } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { attentionRows } from "./today-attention-model";

export function TodayFinishedNotices({
  day,
  visible,
  onLook,
}: {
  day: string;
  visible: boolean;
  onLook: () => void;
}) {
  const attention = useInboxAttention();
  const previous = useRef(new Set<string>());
  const initialized = useRef(false);
  const location = useRef<HTMLSpanElement>(null);
  const status = useStatusLine();
  useEffect(() => {
    if (!attention || attention.loading) return;
    const answers = attentionRows(
      attention,
      day,
      Date.now(),
      () => false,
    ).flatMap((row) =>
      row.kind === "chat" && row.chat.today_answer ? [row.chat] : [],
    );
    const keys = new Set(answers.map((chat) => chat.today_answer!.turn));
    const arrivals = answers.filter(
      (chat) => !previous.current.has(chat.today_answer!.turn),
    );
    previous.current = keys;
    if (!initialized.current) {
      initialized.current = true;
      return;
    }
    const scroll = location.current?.closest(".today-scroll");
    if ((visible && !scroll?.scrollTop) || !arrivals.length) return;
    const [chat] = arrivals;
    status.show({
      message:
        arrivals.length === 1 && chat
          ? (chat.started_agent_name ?? chat.harness_name) +
            " finished " +
            (chat.first_ticket_title ?? chat.title)
          : arrivals.length + " agents finished",
      action: {
        label: "Look",
        run: () => {
          onLook();
          requestAnimationFrame(() => {
            scroll
              ?.querySelector<HTMLElement>("[data-today-attention-title]")
              ?.focus({ preventScroll: true });
            scroll?.scrollTo({ top: 0 });
          });
        },
      },
    });
  }, [attention, day, visible, onLook, status]);
  return <span ref={location} hidden />;
}
