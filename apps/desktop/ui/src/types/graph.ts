import type { QueryMetadata, SymbolInfo } from "../api/generated";

export type CodeSymbol = SymbolInfo;

export type GraphReference = {
  path: string;
  line: number;
  snippet?: string;
  relation?: string;
};

export type GraphContextItem = {
  symbol: CodeSymbol;
  signature: string;
  definition?: string;
  contracts?: string[];
  related_symbols?: string[];
  consumers?: GraphReference[];
  dependencies?: GraphReference[];
  tests?: GraphReference[];
  freshness: string;
  truncated?: boolean;
};

export type GraphContextResponse = {
  context: {
    metadata: QueryMetadata;
    results: GraphContextItem[];
    symbols_not_found: string[];
    truncated: boolean;
  };
};

export type GraphImpactedFile = { path: string; distance: number; reason: string };

export type GraphImpactReport = {
  symbol: CodeSymbol;
  affected_files: GraphImpactedFile[];
  tests: string[];
  total_files: number;
  truncated: boolean;
  freshness: string;
};

export type GraphImpactResponse = { report: GraphImpactReport };
