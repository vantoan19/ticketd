import { createContext, useContext, useEffect } from "react";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { RestorePointList } from "@/lib/api/workspace";

export type RestorePointListing =
  | { status: "loading"; list?: undefined }
  | {
      status: "failed";
      failure: FailureDescription;
      list: RestorePointList | undefined;
    }
  | { status: "ready"; list: RestorePointList };

type RestorePointsValue = {
  listing: RestorePointListing;
  busy: boolean;
  saveFailure: FailureDescription | null;
  dailyFailure: FailureDescription | null;
  message: string;
  save: () => Promise<void>;
  refresh: (showLoading?: boolean) => Promise<void>;
};

export const RestorePointsContext = createContext<RestorePointsValue | null>(
  null,
);

export function useRestorePoints(visible = true) {
  const value = useContext(RestorePointsContext);
  if (!value) throw new Error("RestorePointsProvider is missing.");
  const { refresh } = value;
  useEffect(() => {
    if (visible) void refresh();
  }, [refresh, visible]);
  return value;
}
