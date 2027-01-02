import { open, save } from "@tauri-apps/plugin-dialog";
import { invoke } from "@/lib/api/bridge-failure";
import type { TemplateOf } from "@/lib/api/bindings/TemplateOf";
import { g, type Infer } from "@/lib/wire-guard";
import { read } from "@/lib/workspace-reads/catalog";
import { useRead } from "@/lib/workspace-reads/use-read";
import { readTemplate, templateId, type Template } from "./template-file";

export type { TemplateOf };

const savedSchema = g.array(g.object({ id: g.string(), file: g.string() }));

const openedSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("read"), file: g.string() }),
  g.object({ kind: g.literal("newer"), message: g.string() }),
  g.object({
    kind: g.literal("refused"),
    message: g.string(),
    details: g.string().nullable(),
  }),
]);
export type OpenedFile = Infer<typeof openedSchema>;

const builtSchema = g.object({
  file: g.string(),
  found: g.array(
    g.object({
      kind: g.enum(["key", "link", "address", "folder"]),
      text: g.string(),
      places: g.array(g.string()),
    }),
  ),
});
export type BuiltTemplate = Infer<typeof builtSchema>;

export type TemplateRequest = {
  source: TemplateOf;
  name: string;
  audience: string | null;
  author: string;
  keep: string[];
};

/** A saved template as the pages draw it. Its ID is the saved one. */
export function savedTemplate(id: string, file: string): Template {
  return { ...readTemplate(file), id };
}

export const fileName = (name: string) =>
  `${templateId(name) || "template"}.ticketd.json`;

const filters = [{ name: "ticketd template", extensions: ["json"] }];

export const yoursClient = {
  async list(): Promise<Template[]> {
    return savedSchema
      .parse(await invoke("saved_templates"))
      .map(({ id, file }) => savedTemplate(id, file));
  },
  async build(request: TemplateRequest): Promise<BuiltTemplate> {
    return builtSchema.parse(await invoke("template_from", request));
  },
  async keep(file: string): Promise<string> {
    return g.string().parse(await invoke("keep_template", { file }));
  },
  async remove(id: string): Promise<void> {
    await invoke("delete_saved_template", { id });
  },
  async choose(): Promise<string | null> {
    return open({ multiple: false, directory: false, filters });
  },
  async read(path: string): Promise<OpenedFile> {
    return openedSchema.parse(await invoke("open_template_file", { path }));
  },
  /** Asks where, then writes the file. Null when the person cancels. */
  async share(name: string, file: string): Promise<string | null> {
    const path = await save({ defaultPath: fileName(name), filters });
    if (!path) return null;
    await invoke("write_template_file", { path, file });
    return path.split(/[\\/]/).pop() ?? path;
  },
};

const savedRead = read({
  key: "saved-templates",
  call: yoursClient.list,
  failure: "load your templates",
});

export function useSavedTemplates() {
  return useRead(savedRead, null);
}
