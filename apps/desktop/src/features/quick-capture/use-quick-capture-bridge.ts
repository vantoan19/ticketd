import { useEffect, useRef } from "react";
import { invoke } from "@/lib/api/bridge-failure";
import { NOTE_CAPTURED } from "@/features/whiteboards/constants";
import { g } from "@/lib/wire-guard";

const OpenDestinationSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("ticket"), reference: g.string() }),
  g.object({ kind: g.literal("document"), id: g.string() }),
  g.object({ kind: g.literal("note"), id: g.string() }),
  g.object({ kind: g.literal("chats") }),
  g.object({ kind: g.literal("inbox") }),
  g.object({ kind: g.literal("settings"), section: g.string() }),
]);

/**
 * Keeps the desktop backend informed of the main window's active Project context
 * for Quick Capture defaults, and routes tray / Quick Capture navigation events
 * ("Create & open", tray Settings, live Chat status) into the main workspace shell.
 */
export function useQuickCaptureBridge({
  activeProjectId,
  onOpenTicket,
  onOpenDocument,
  onOpenNote,
  onOpenChats,
  onOpenInbox,
  onOpenSettings,
}: {
  activeProjectId: string | null;
  onOpenTicket: (reference: string) => void;
  onOpenDocument: (id: string) => void;
  onOpenNote: (id: string) => void;
  onOpenChats: () => void;
  onOpenInbox: () => void;
  onOpenSettings: (section: string) => void;
}) {
  const handlersRef = useRef({
    onOpenTicket,
    onOpenDocument,
    onOpenNote,
    onOpenChats,
    onOpenInbox,
    onOpenSettings,
  });
  useEffect(() => {
    handlersRef.current = {
      onOpenTicket,
      onOpenDocument,
      onOpenNote,
      onOpenChats,
      onOpenInbox,
      onOpenSettings,
    };
  });

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void invoke<void>("set_active_project_context", {
      projectId: activeProjectId,
    }).catch(() => {});
  }, [activeProjectId]);

  // Scratchpad on screen brings a captured note into view.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    let stop: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<unknown>("ticketd://note-captured", ({ payload }) => {
          if (active && typeof payload === "string")
            window.dispatchEvent(
              new CustomEvent(NOTE_CAPTURED, { detail: payload }),
            );
        }),
      )
      .then((unlisten) => {
        if (!active) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, []);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    let stop: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<unknown>("ticketd://open-destination", (event) => {
          if (!active) return;
          const parsed = OpenDestinationSchema.safeParse(event.payload);
          if (!parsed.success) return;
          const target = parsed.data;
          if (target.kind === "ticket") {
            handlersRef.current.onOpenTicket(target.reference);
          } else if (target.kind === "document") {
            handlersRef.current.onOpenDocument(target.id);
          } else if (target.kind === "note") {
            handlersRef.current.onOpenNote(target.id);
          } else if (target.kind === "chats") {
            handlersRef.current.onOpenChats();
          } else if (target.kind === "inbox") {
            handlersRef.current.onOpenInbox();
          } else if (target.kind === "settings") {
            handlersRef.current.onOpenSettings(target.section);
          }
        }),
      )
      .then((unlisten) => {
        if (!active) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, []);
}
