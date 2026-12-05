import type { Attachment } from "@/lib/api/attachments";

export type StageFile = Pick<
  Attachment,
  "id" | "display_name" | "original_filename"
>;

/** Some files arrive as an already checked Chat snapshot instead of a Files record. */
export type StageSource<T> = { file: StageFile } & (
  { workspace: string; content?: never } | { workspace?: never; content: T }
);
