import { plansClient } from "@/lib/api/plans";
import { read } from "@/lib/workspace-reads";

export const planActivityRead = read({
  key: "plan-activity",
  call: (id: string) => plansClient.activity(id, 5),
  failure: "load recent Plan changes",
});
