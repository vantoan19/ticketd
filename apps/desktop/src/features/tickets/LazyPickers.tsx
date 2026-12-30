import { lazyView } from "@/app/lazy-view";

export const LazyTicketPicker = lazyView(() =>
  import("./TicketPicker").then((module) => module.TicketPicker),
);

export const LazyDocumentPicker = lazyView(() =>
  import("./DocumentPicker").then((module) => module.DocumentPicker),
);

export const LazyBulkTagDialog = lazyView(() =>
  import("./BulkTagDialog").then((module) => module.BulkTagDialog),
);

export const LazyDuplicates = lazyView(() =>
  import("./Duplicates").then((module) => module.Duplicates),
);

export const LazyMarkDuplicateDialog = lazyView(() =>
  import("./MarkDuplicateDialog").then((module) => module.MarkDuplicateDialog),
);

export const LazyOnCards = lazyView(() =>
  import("./OnCards").then((module) => module.OnCards),
);
