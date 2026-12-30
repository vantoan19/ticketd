import { lazyView } from "@/app/lazy-view";

export const LazyTicketBoard = lazyView(() =>
  import("./TicketBoard").then((module) => module.TicketBoard),
);
