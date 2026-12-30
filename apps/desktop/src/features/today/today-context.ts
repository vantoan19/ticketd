import { createContext } from "react";
import { todayClient, type TodayList } from "@/lib/api/today";
import { read } from "@/lib/workspace-reads";

export const TodayWorkNavigation = createContext<
  ((reference: string) => void) | null
>(null);

export const TodayMenusContext = createContext(false);
export const todayRead = read<null, TodayList>({
  key: "today",
  call: () => todayClient.list(),
  failure: "read Today",
});

export type TodayPlace = { id: string; name: string };
export const TodayPlaces = createContext<{
  projects: readonly TodayPlace[] | undefined;
  plans: readonly TodayPlace[] | undefined;
}>({ projects: undefined, plans: undefined });
