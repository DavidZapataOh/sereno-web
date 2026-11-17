export type CruxResult =
  | {
      origin: string;
      status: "ok";
      collectionPeriod: { first: string; last: string };
      p75: { lcp: number | null; inp: number | null; cls: number | null };
    }
  | { origin: string; status: "no-data" };

const ENDPOINT = "https://chromeuxreport.googleapis.com/v1/records:queryRecord";
const METRICS = [
  "largest_contentful_paint",
  "interaction_to_next_paint",
  "cumulative_layout_shift",
] as const;

type ApiDate = { year: number; month: number; day: number };
type ApiMetric = { percentiles?: { p75?: number | string } };
type ApiRecord = {
  record: {
    metrics: Partial<Record<(typeof METRICS)[number], ApiMetric>>;
    collectionPeriod: { firstDate: ApiDate; lastDate: ApiDate };
  };
};

const isoDate = ({ year, month, day }: ApiDate) =>
  `${year}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`;

const p75 = (metric: ApiMetric | undefined) => {
  const value = metric?.percentiles?.p75;
  return value === undefined ? null : Number(value);
};

export async function fetchCrux(
  origin: string,
  opts: { apiKey: string; fetch?: typeof fetch },
): Promise<CruxResult> {
  const doFetch = opts.fetch ?? fetch;
  const response = await doFetch(`${ENDPOINT}?key=${opts.apiKey}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ origin, formFactor: "PHONE", metrics: METRICS }),
  });
  if (response.status === 404) return { origin, status: "no-data" };
  if (!response.ok) {
    throw new Error(`CrUX API ${response.status} for ${origin}`);
  }
  const { record } = (await response.json()) as ApiRecord;
  return {
    origin,
    status: "ok",
    collectionPeriod: {
      first: isoDate(record.collectionPeriod.firstDate),
      last: isoDate(record.collectionPeriod.lastDate),
    },
    p75: {
      lcp: p75(record.metrics.largest_contentful_paint),
      inp: p75(record.metrics.interaction_to_next_paint),
      cls: p75(record.metrics.cumulative_layout_shift),
    },
  };
}
