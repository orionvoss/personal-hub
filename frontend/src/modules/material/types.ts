import type { SearchKind } from "@/core/types";

export type MaterialKind = "note" | "file" | "bookmark";

export interface MaterialLink {
  kind: SearchKind;
  id: string;
}

export interface MaterialFileRef {
  hash: string;
  bytes: number;
  filename: string;
  content_type: string;
}

export interface MaterialEntryData {
  title: string;
  collection: string;
  tags: string[];
  links: MaterialLink[];
  content: string;
  url: string | null;
  file: MaterialFileRef | null;
}

export interface MaterialSnapshot {
  id: string;
  kind: MaterialKind;
  version: number;
  deleted: boolean;
  data: MaterialEntryData | null;
}

export interface MaterialListResponse {
  items: MaterialSnapshot[];
  has_more: boolean;
  next_after: string | null;
  sequence: number;
}

export interface MaterialEntryResponse {
  material: MaterialSnapshot;
  sequence: number;
}

export interface MaterialCommandResponse {
  material: MaterialSnapshot;
  sequence: number;
}

export interface MaterialFilter {
  kind: "" | MaterialKind;
  /** null = all collections, "" = unfiled, non-empty string = exact collection */
  collection: string | null;
  tag: string;
  q: string;
}

export type MaterialOperation =
  | { type: "create"; kind: MaterialKind; data: MaterialEntryData }
  | { type: "replace"; data: MaterialEntryData }
  | { type: "delete" };
