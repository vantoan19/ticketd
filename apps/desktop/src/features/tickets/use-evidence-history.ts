import { useId, useState } from "react";
import type { Evidence } from "@/lib/api/client";

export function useEvidenceHistory() {
  const prefix = useId();
  const [openId, setOpenId] = useState<string | null>(null);
  return {
    isOpen: (item: Evidence) =>
      openId === item.id && Boolean(item.versions?.length),
    panelId: (item: Evidence) => `${prefix}-${item.id}-versions`,
    toggle: (item: Evidence) =>
      setOpenId((id) => (id === item.id ? null : item.id)),
  };
}
