import { lazyView } from "@/app/lazy-view";

export const LazyTicketPage = lazyView(() =>
  import("@/features/tickets/TicketPage").then((module) => module.TicketPage),
);
