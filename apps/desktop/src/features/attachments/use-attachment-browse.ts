import { useCallback, useEffect, useState } from "react";
import { usePagedGroup } from "@/components/ui/use-grouped-list";
import {
  attachments,
  type AttachmentBrowseCounts,
  type AttachmentBrowseSort,
  type AttachmentBrowseType,
} from "@/lib/api/attachments";
import { ATTACHMENT_PAGE } from "./use-attachment-search";

export function useAttachmentBrowse({
  open,
  fileType,
  sort,
  quarantined,
  revision,
  total,
}: {
  open: boolean;
  fileType: AttachmentBrowseType;
  sort: AttachmentBrowseSort;
  quarantined: boolean;
  revision: string;
  total: number | undefined;
}) {
  const readPage = useCallback(
    (offset: number) => attachments.browse(fileType, sort, quarantined, offset),
    [fileType, sort, quarantined],
  );
  return usePagedGroup({
    open,
    readPage,
    revision,
    loadAction: quarantined ? "load Quarantine" : "load Recent files",
    pageSize: ATTACHMENT_PAGE,
    ...(total !== undefined && { total }),
  });
}

export function useAttachmentBrowseCounts(
  quarantined: boolean,
  revision: string,
) {
  const [result, setResult] = useState<{
    quarantined: boolean;
    counts: AttachmentBrowseCounts;
  } | null>(null);
  useEffect(() => {
    let current = true;
    void attachments.browseCounts(quarantined).then(
      (counts) => {
        if (current) setResult({ quarantined, counts });
      },
      () => {
        if (current) setResult(null);
      },
    );
    return () => {
      current = false;
    };
  }, [quarantined, revision]);
  return result?.quarantined === quarantined ? result.counts : null;
}
