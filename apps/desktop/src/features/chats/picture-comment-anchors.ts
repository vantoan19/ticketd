import { g, type Infer } from "@/lib/wire-guard";
import type { Region } from "@/features/discussions/region";
import { svgImageSource } from "@/features/attachments/svg-image-source";
import { attachments } from "@/lib/api/attachments";
import { invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import {
  chatImageSource,
  localFilePreviewSchema,
  type ChatClient,
  type LocalFilePreview,
  type ChatAttachmentPreview,
} from "./client";
import { LineCommentSendError } from "./comment-anchors";
import type { Quote } from "./quotes";

const pictureSource = g.union([
  g.object({ kind: g.literal("step"), id: g.string() }),
  g.object({ kind: g.literal("local"), path: g.string() }),
  g.object({
    kind: g.literal("working"),
    path: g.string(),
    revision: g.string().optional(),
    receipt: g.string().optional(),
  }),
  g.object({ kind: g.literal("sent"), id: g.string() }),
  g.object({
    kind: g.literal("managed"),
    workspace: g.string(),
    id: g.string(),
    locator: g.string(),
  }),
]);

const regionPart = g.number().int().min(0).max(10_000);

export const pictureCommentAnchor = g.object({
  source: pictureSource,
  title: g.string(),
  digest: g.string(),
  recipient: g.string().nullable(),
  number: g.number().int().positive(),
  region: g.object({
    kind: g.literal("image_region"),
    x: regionPart,
    y: regionPart,
    width: regionPart,
    height: regionPart,
  }),
});

export type PictureCommentAnchor = Infer<typeof pictureCommentAnchor>;
export type PictureCommentSource = Infer<typeof pictureSource>;

export function pictureCommentLabel({ number, title }: PictureCommentAnchor) {
  return `Picture comment ${number} · ${title}`;
}

export function samePictureSource(
  a: PictureCommentSource,
  b: PictureCommentSource,
) {
  if (a.kind === "step" || a.kind === "sent")
    return b.kind === a.kind && a.id === b.id;
  if (a.kind === "managed")
    return b.kind === "managed" && a.workspace === b.workspace && a.id === b.id;
  return b.kind === a.kind && a.path === b.path;
}

export function picturePreviewUrl(
  preview: LocalFilePreview | ChatAttachmentPreview,
) {
  if (preview.kind === "image") return chatImageSource.parse(preview.src);
  if (preview.kind === "svg") return svgImageSource(preview.text);
  return undefined;
}

const managedPicture = z.object({ view: localFilePreviewSchema });

export async function readManagedPicture({
  workspace,
  id,
  locator,
}: Extract<PictureCommentSource, { kind: "managed" }>) {
  const current = async () => {
    const facts = await attachments.preview(workspace, id, true);
    return facts.status === "available" && facts.attachment.locator === locator;
  };
  if (!(await current())) return undefined;
  const { view } = managedPicture.parse(
    await invoke("attachment_file_view", { workspace, id, drive: false }),
  );
  return (await current()) ? picturePreviewUrl(view) : undefined;
}

export async function pictureDigest(url: string) {
  const bytes = new TextEncoder().encode(url);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}

export async function readPictureComment(
  client: ChatClient,
  chatId: string,
  anchor: PictureCommentAnchor,
) {
  const { source } = anchor;
  let url: string | undefined;
  switch (source.kind) {
    case "step": {
      const bytes = await client.readStepPicture(chatId, source.id, true);
      if (!bytes.length) break;
      let binary = "";
      for (let offset = 0; offset < bytes.length; offset += 8192)
        binary += String.fromCharCode(...bytes.subarray(offset, offset + 8192));
      url = `data:image/png;base64,${btoa(binary)}`;
      break;
    }
    case "local":
      url = chatImageSource.parse(
        await client.readLocalImage(chatId, source.path),
      );
      break;
    case "working": {
      if (source.revision)
        await client.checkFileCommentRevision(
          chatId,
          source.path,
          source.revision,
        );
      let preview;
      if (source.receipt) {
        // A mismatched view version requests the checked picture, even if unchanged.
        preview = await client
          .refreshFile(
            chatId,
            source.receipt,
            undefined,
            Number.MAX_SAFE_INTEGER,
          )
          .catch(() => null);
      }
      if (!preview) {
        preview = await client.previewLocalFile(chatId, source.path);
        if (preview.refresh_id)
          await client.closeFilePreview(chatId, preview.refresh_id);
      }
      if (source.revision && preview.revision !== source.revision) break;
      url = picturePreviewUrl(preview);
      break;
    }
    case "sent": {
      const attachment = await client.attachmentPreview(chatId, source.id);
      const preview = attachment.kind === "view" ? attachment.view : attachment;
      url = picturePreviewUrl(preview);
      break;
    }
    case "managed":
      url = await readManagedPicture(source);
      break;
  }
  return url && (await pictureDigest(url)) === anchor.digest ? url : undefined;
}

const clamp = (part: number) => Math.max(0, Math.min(10_000, part));

/** Give the mark room around its edges, even when only one pixel was picked. */
export function pictureCutout({ x, y, width, height }: Region) {
  const left = clamp(x - 800);
  const top = clamp(y - 800);
  return {
    x: left,
    y: top,
    width: clamp(x + width + 800) - left,
    height: clamp(y + height + 800) - top,
  };
}

export async function markedPicture(
  url: string,
  anchor: PictureCommentAnchor,
  limit = 2048,
) {
  const picture = new Image();
  picture.src = url;
  await picture.decode();
  const cutout = pictureCutout(anchor.region);
  const x = picture.naturalWidth / 10_000;
  const y = picture.naturalHeight / 10_000;
  const width = x * cutout.width;
  const height = y * cutout.height;
  const scale = Math.min(1, limit / Math.max(width, height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Picture drawing is unavailable.");
  context.drawImage(
    picture,
    cutout.x * x,
    cutout.y * y,
    width,
    height,
    0,
    0,
    canvas.width,
    canvas.height,
  );
  const { region, number } = anchor;
  const left = (region.x - cutout.x) * x * scale;
  const top = (region.y - cutout.y) * y * scale;
  const box = [
    left,
    top,
    Math.max(1, region.width * x * scale),
    Math.max(1, region.height * y * scale),
  ] as const;
  context.strokeStyle = "black";
  context.lineWidth = 5;
  context.strokeRect(...box);
  context.strokeStyle = "white";
  context.lineWidth = 2;
  context.strokeRect(...box);
  context.font = "bold 14px sans-serif";
  const label = String(number);
  const labelWidth = context.measureText(label).width + 10;
  const labelX = Math.max(0, Math.min(left, canvas.width - labelWidth));
  const labelY = Math.max(0, Math.min(top, canvas.height - 20));
  context.fillStyle = "black";
  context.fillRect(labelX, labelY, labelWidth, 20);
  context.fillStyle = "white";
  context.fillText(label, labelX + 5, labelY + 15);
  return {
    name: `Picture comment ${number}.png`,
    dataUrl: canvas.toDataURL("image/png"),
  };
}

export async function preparePictureComments(
  client: ChatClient,
  chatId: string,
  quotes: Quote[],
  recipient: string | undefined,
) {
  const attachments = [];
  for (const { picture } of quotes) {
    if (!picture) continue;
    if (picture.recipient !== (recipient ?? null))
      throw new LineCommentSendError(
        `Picture comment ${picture.number} is for a different recipient. Switch back to that recipient or remove the comment.`,
      );
    try {
      const url = await readPictureComment(client, chatId, picture);
      if (url) {
        attachments.push(await markedPicture(url, picture));
        continue;
      }
    } catch {
      // Checked preview failure and a changed picture need the same draft recovery.
    }
    throw new LineCommentSendError(
      `Picture comment ${picture.number} is unavailable or changed. Replace or remove its picture, then send again. Your words are still in the draft.`,
    );
  }
  return attachments;
}
