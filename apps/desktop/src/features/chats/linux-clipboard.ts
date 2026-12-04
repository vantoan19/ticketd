import { z } from "zod";
import {
  CaptureError,
  type ChatAttachmentInput,
} from "@/features/chats/composer-attachments";

const imageEvent = "ticketd-clipboard-image";

declare global {
  interface Window {
    __TICKETD_LINUX_CLIPBOARD__?: unknown;
  }
}

export function linuxClipboardPickerType() {
  const key = window.__TICKETD_LINUX_CLIPBOARD__;
  if (typeof key === "string" && /^[a-f0-9]{32}$/.test(key)) {
    return `application/x-ticketd-clipboard-${key}`;
  }
}
const reply = z.object({
  id: z.string(),
  attachment: z.object({ name: z.string(), dataUrl: z.string() }).optional(),
  error: z.string().optional(),
});

export function redactedLinuxPaste(clipboard: DataTransfer) {
  return (
    clipboard.types.length === 0 &&
    clipboard.files.length === 0 &&
    (clipboard.items?.length ?? 0) === 0 &&
    !clipboard.getData("text/plain") &&
    !clipboard.getData("text/html")
  );
}

/** The app-scoped native chooser sends bytes only for this trusted paste. */
export async function readLinuxClipboardImage(picker: HTMLInputElement) {
  const pickerType = linuxClipboardPickerType();
  if (!pickerType) return null;
  return new Promise<ChatAttachmentInput | null>((resolve, reject) => {
    const id = crypto.randomUUID();
    const receive = (event: Event) => {
      if (!(event instanceof CustomEvent)) return;
      const result = reply.safeParse(event.detail);
      if (!result.success || result.data.id !== id) return;
      cleanUp();
      if (result.data.error) reject(new CaptureError(result.data.error));
      else resolve(result.data.attachment ?? null);
    };
    const cleanUp = () => {
      window.clearTimeout(expires);
      window.removeEventListener(imageEvent, receive);
    };
    const expires = window.setTimeout(() => {
      cleanUp();
      resolve(null);
    }, 10_000);
    window.addEventListener(imageEvent, receive);
    picker.accept = `${pickerType}-image-${id}`;
    try {
      picker.showPicker();
    } catch {
      cleanUp();
      resolve(null);
    }
  });
}
