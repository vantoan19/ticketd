import { createContext, useCallback, useEffect, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { ticketTypesClient } from "@/lib/api/ticket-types";
import type { MoveDestination, StatusMoves } from "@/lib/api/workflow-contract";

type Answer = Awaited<ReturnType<typeof ticketTypesClient.moveTickets>>;
type Applied = Extract<Answer, { kind: "applied" }>;
type Asked = Extract<Answer, { kind: "asks" }>;
type Move = {
  tickets: string[];
  to: MoveDestination;
  title: string;
  label: string;
  requestId?: string;
};
export type SubmitTicketMove = (move: Move) => Promise<Applied | null>;
export const TicketMoveContext = createContext<SubmitTicketMove | null>(null);

type Pending = {
  move: Move;
  resolve: (applied: Applied | null) => void;
  reject: (reason: unknown) => void;
  confirmation?: { key: string; id: string };
};

export function useTicketMoveController() {
  const pending = useRef<Pending | null>(null);
  const applying = useRef(false);
  const [review, setReview] = useState<{ move: Move; answer: Asked }>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(
    () => () => {
      pending.current?.resolve(null);
      pending.current = null;
    },
    [],
  );

  const submit: SubmitTicketMove = useCallback((move) => {
    if (pending.current)
      return Promise.reject(new Error("Finish the current ticket move first."));
    return new Promise((resolve, reject) => {
      const attempt = { move, resolve, reject };
      pending.current = attempt;
      const { tickets, to, requestId } = move;
      void ticketTypesClient
        .moveTickets(requestId ?? crypto.randomUUID(), { tickets, to })
        .then(
          (answer) => {
            if (pending.current !== attempt) return;
            if (answer.kind === "asks") {
              setReview({ move, answer });
            } else {
              pending.current = null;
              resolve(answer);
            }
          },
          (reason: unknown) => {
            if (pending.current !== attempt) return;
            pending.current = null;
            reject(reason);
          },
        );
    });
  }, []);

  function cancel() {
    if (applying.current) return;
    pending.current?.resolve(null);
    pending.current = null;
    setReview(undefined);
    setFailure(null);
  }

  async function apply(moves: StatusMoves) {
    const attempt = pending.current;
    if (!attempt || !review || applying.current) return;
    const { basis } = review.answer;
    const { tickets, to } = attempt.move;
    const request = { tickets, to, basis, moves };
    const key = JSON.stringify(request);
    if (attempt.confirmation?.key !== key)
      attempt.confirmation = { key, id: crypto.randomUUID() };
    applying.current = true;
    setBusy(true);
    setFailure(null);
    try {
      const response = await ticketTypesClient.moveTickets(
        attempt.confirmation.id,
        request,
      );
      if (pending.current !== attempt) return;
      if (response.kind === "asks") {
        delete attempt.confirmation;
        setReview({ move: attempt.move, answer: response });
      } else {
        setReview(undefined);
        pending.current = null;
        attempt.resolve(response);
      }
    } catch (reason) {
      if (pending.current === attempt)
        setFailure(describeFailure(reason, "move the tickets"));
    } finally {
      applying.current = false;
      setBusy(false);
    }
  }

  return { submit, review, failure, busy, cancel, apply };
}
