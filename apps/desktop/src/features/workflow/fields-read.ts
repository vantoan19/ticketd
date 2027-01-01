import { projectFieldsClient } from "@/lib/api/project-fields";
import { read } from "@/lib/workspace-reads";

export const projectFieldsRead = read({
  key: "project-fields",
  call: projectFieldsClient.list,
  failure: "load the fields",
});
