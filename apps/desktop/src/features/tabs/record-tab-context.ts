import { createContext, use } from "react";

/** True inside a record Tab: Plan and ticket sections use the compact Design v4 reader. */
export const RecordTabContext = createContext(false);

export function useInRecordTab(): boolean {
  return use(RecordTabContext);
}
