import { estimate } from "./estimate";
import { answer } from "./server-engine";

export const SAMPLE_INCOME = 4_800_000;

/** The page's sample case, worked out by the tax engine when the page is built. */
export const SAMPLE = estimate(answer, SAMPLE_INCOME);
