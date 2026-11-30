import { read } from "@/lib/workspace-reads";
import { documents } from "./api";

export const documentRowRead = read({
  key: "document-row",
  call: (id: string) => documents.row(id),
  failure: "load the connections",
});
