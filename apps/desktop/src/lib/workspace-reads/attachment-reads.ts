import { attachments } from "@/lib/api/attachments";
import { toFailure } from "@/lib/api/bridge-failure";
import { read } from "./catalog";

/** Which Workspace the page's Files belong to. Only a replaced Workspace changes it. */
export const attachmentWorkspaceRead = read<null, string>({
  key: "attachment-workspace",
  call: () => attachments.workspaceId(),
  failure: "load the preview",
});

/** An absent File link is a successful answer. A failed read keeps its last File. */
export const attachmentLinkRead = read({
  key: "attachment-link",
  call: async (uri: string) => {
    try {
      return await attachments.resolve(uri);
    } catch (reason) {
      if (toFailure(reason).code === "not_found") return null;
      throw reason;
    }
  },
  failure: "find the linked file",
});
