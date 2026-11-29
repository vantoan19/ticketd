export type LibraryTagGroupFilter = {
  group_id: string;
  tag_ids: string[];
  include_empty: boolean;
};

export type LibraryTagFilter = {
  tags?: string[];
  tag_ids?: string[];
  tag_groups?: LibraryTagGroupFilter[];
  untagged?: boolean;
};
