import { expect, test } from "vitest";
import { incomeBand } from "./analytics";

test("incomeBand", () => {
  expect(
    [1_999_999, 2_000_000, 5_000_000, 10_000_000, 20_000_000].map(incomeBand),
  ).toEqual(["<2M", "2-5M", "5-10M", "10-20M", "20M+"]);
});
