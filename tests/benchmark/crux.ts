export type CruxResult =
  | {
      origin: string;
      status: "ok";
      collectionPeriod: { first: string; last: string };
      p75: { lcp: number | null; inp: number | null; cls: number | null };
    }
  | { origin: string; status: "no-data" };
