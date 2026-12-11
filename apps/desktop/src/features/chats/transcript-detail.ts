import { useSyncExternalStore } from "react";

export type TranscriptDetail = "summary" | "standard" | "verbose";

export const DEFAULT_TRANSCRIPT_DETAIL: TranscriptDetail = "standard";

export const TRANSCRIPT_DETAIL_KEY = "ticketd.chat-transcript-detail";

export const TRANSCRIPT_DETAIL_OPTIONS: readonly {
  value: TranscriptDetail;
  label: string;
}[] = [
  { value: "summary", label: "Summary" },
  { value: "standard", label: "Standard (default)" },
  { value: "verbose", label: "Verbose" },
];

export function isTranscriptDetail(value: unknown): value is TranscriptDetail {
  return value === "summary" || value === "standard" || value === "verbose";
}

const listeners = new Set<() => void>();

let cached: TranscriptDetail | undefined;

function readStorage(): TranscriptDetail {
  if (typeof localStorage === "undefined") return DEFAULT_TRANSCRIPT_DETAIL;
  try {
    const raw = localStorage.getItem(TRANSCRIPT_DETAIL_KEY);
    return isTranscriptDetail(raw) ? raw : DEFAULT_TRANSCRIPT_DETAIL;
  } catch {
    return DEFAULT_TRANSCRIPT_DETAIL;
  }
}

function notify(): void {
  for (const listener of listeners) listener();
}

export function getTranscriptDetail(): TranscriptDetail {
  const current = readStorage();
  cached = current;
  return current;
}

export function setTranscriptDetail(detail: TranscriptDetail): void {
  const next = isTranscriptDetail(detail) ? detail : DEFAULT_TRANSCRIPT_DETAIL;
  cached = next;
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(TRANSCRIPT_DETAIL_KEY, next);
    } catch {
      // Fall back to in-memory state when storage is unavailable.
    }
  }
  notify();
}

function onStorage(event: StorageEvent): void {
  if (event.key !== null && event.key !== TRANSCRIPT_DETAIL_KEY) return;
  const next = readStorage();
  if (next === cached) return;
  cached = next;
  notify();
}

export function subscribeTranscriptDetail(listener: () => void): () => void {
  const attachStorage = listeners.size === 0 && typeof window !== "undefined";
  listeners.add(listener);
  if (attachStorage) window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && typeof window !== "undefined") {
      window.removeEventListener("storage", onStorage);
    }
  };
}

export function useTranscriptDetail(): TranscriptDetail {
  return useSyncExternalStore(
    subscribeTranscriptDetail,
    getTranscriptDetail,
    () => DEFAULT_TRANSCRIPT_DETAIL,
  );
}
