import { z } from "zod";

const wordInlineSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("text"), text: z.string() }),
  z.object({
    kind: z.literal("picture"),
    index: z.number().int().nonnegative(),
    alt: z.string(),
  }),
]);

export const wordPageSchema = z.object({
  pictures: z.array(
    z.string().regex(/^data:image\/(?:png|jpeg);base64,[A-Za-z0-9+/]+={0,2}$/),
  ),
  blocks: z.array(
    z.discriminatedUnion("kind", [
      z.object({
        kind: z.literal("paragraph"),
        heading: z.number().int().min(0).max(6),
        content: z.array(wordInlineSchema),
      }),
      z.object({
        kind: z.literal("list"),
        ordered: z.boolean(),
        items: z.array(z.array(wordInlineSchema)),
      }),
      z.object({
        kind: z.literal("table"),
        rows: z.array(z.array(z.array(wordInlineSchema))),
      }),
    ]),
  ),
});
export type WordPageData = z.infer<typeof wordPageSchema>;

export type WordInline = z.infer<typeof wordInlineSchema>;

export function wordPageText({ blocks }: WordPageData) {
  const inline = (parts: WordInline[]) =>
    parts.map((part) => (part.kind === "text" ? part.text : "")).join("");
  return blocks
    .map((block) => {
      switch (block.kind) {
        case "paragraph":
          return inline(block.content);
        case "list":
          return block.items.map(inline).join("\n");
        case "table":
          return block.rows.map((row) => row.map(inline).join("\t")).join("\n");
      }
    })
    .join("\n");
}
