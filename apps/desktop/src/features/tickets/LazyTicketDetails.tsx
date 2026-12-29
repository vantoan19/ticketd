import { lazyView } from "@/app/lazy-view";

export const LazyTicketDetails = lazyView(() =>
  import("@/features/tickets/TicketDetails").then(
    (module) => module.TicketDetails,
  ),
);
