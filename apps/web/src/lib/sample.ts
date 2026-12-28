import { estimate } from "./estimate";
import { answer } from "./server-engine";

const SAMPLE_INCOME = 4_800_000;

/** The page's sample case, a month of 2026, worked out by the tax engine when the page is built. */
export const SAMPLE = estimate(answer, 2026, SAMPLE_INCOME);

/** What the meter starts with, by the year of whoever opens it. */
export const METER_SAMPLES = {
  2026: SAMPLE,
  2027: estimate(answer, 2027, SAMPLE_INCOME),
};
