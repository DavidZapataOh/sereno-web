import { expect, test } from "vitest";
import { answer } from "../../test/engine";
import { type Answers, FIELDS, filing } from "./filing";

const NOTHING = {
  ...Object.fromEntries(FIELDS.map((field) => [field, 0])),
  deposited: null,
  vatResponsible: false,
  simpleRegime: false,
} as Answers;
const check = (answers: Partial<Answers>) =>
  filing(answer, { ...NOTHING, ...answers });
const over = (answers: Partial<Answers>) =>
  check(answers)
    .limits.filter((limit) => limit.exceeded)
    .map((limit) => limit.name);

test("moving their own money can make somebody file without earning more", () => {
  const moved = check({ income: 40_000_000, transfers: 33_324_001 });
  expect(moved.verdict).toBe("yes");
  expect([moved.earned, moved.deposits]).toEqual([40_000_000, 73_324_001]);
  expect(over({ income: 40_000_000, transfers: 33_324_001 })).toEqual([
    "filing_deposits",
  ]);
  expect(check({ income: 40_000_000, transfers: 33_324_000 }).verdict).toBe(
    "no",
  );
});

test("every part of what came in counts, and what was not paid into an account does not", () => {
  const { deposits, sources } = check({
    income: 50_000_000,
    deposited: 45_000_000,
    transfers: 4,
    loans: 3,
    others: 2,
  });
  expect(deposits).toBe(45_000_009);
  expect(sources).toEqual({
    deposited: 45_000_000,
    transfers: 4,
    loans: 3,
    others: 2,
  });
  expect(check({ income: 50_000_000, deposited: 0 }).deposits).toBe(0);
  expect(check({ income: 50_000_000 }).deposits).toBe(50_000_000);
});

test("what is paid by card counts among the purchases too", () => {
  expect(over({ card: 40_000_000, purchases: 33_324_000 })).toEqual([]);
  expect(over({ card: 40_000_000, purchases: 33_324_001 })).toEqual([
    "filing_purchases",
  ]);
  expect(over({ card: 73_324_001 })).toEqual([
    "filing_card_spending",
    "filing_purchases",
  ]);
});

test("when only the card decides, the answer is not a flat yes", () => {
  const byCard = { card: 40_000_000, purchases: 33_324_001 };
  expect(check(byCard).verdict).toBe("maybe");
  expect(check({ ...byCard, vatResponsible: true }).verdict).toBe("yes");
  expect(check({ ...byCard, income: 80_000_000 }).verdict).toBe("yes");
  expect(check({ card: 1, purchases: 73_324_000 }).verdict).toBe("maybe");
  expect(check({ card: 1, purchases: 73_324_001 }).verdict).toBe("yes");
  expect(check({ card: 73_324_001 }).verdict).toBe("yes");
});

test("income reaches its limit, and the others go over it", () => {
  expect(over({ income: 73_324_000 })).toEqual(["filing_income"]);
  expect(over({ equity: 235_683_000 })).toEqual([]);
  expect(over({ equity: 235_683_001 })).toEqual(["filing_equity"]);
});

test("nobody is told that they need not file until they have said everything", () => {
  const some = check({ equity: null, loans: null });
  expect(some.verdict).toBe("unknown");
  expect(some.missing).toEqual(["loans", "equity"]);
  expect(check({}).verdict).toBe("no");
  expect(check({ income: 80_000_000, equity: null }).verdict).toBe("yes");
});

test("VAT makes them file, and the simple regime frees them from this return", () => {
  expect(check({ vatResponsible: true }).verdict).toBe("yes");
  expect(
    check({ vatResponsible: true, simpleRegime: true, income: 90_000_000 })
      .verdict,
  ).toBe("simple");
});

test("a figure near its limit is told apart", () => {
  const near = (income: number) => check({ income }).limits[1].near;
  expect([near(65_991_599), near(65_991_600), near(73_324_000)]).toEqual([
    false,
    true,
    false,
  ]);
});

test("the largest figures that can be typed are exact", () => {
  const most = 999_999_999_999;
  const all = Object.fromEntries(FIELDS.map((field) => [field, most]));
  expect(check(all).limits.map((limit) => limit.amount)).toEqual([
    most,
    most,
    most,
    2 * most,
    4 * most,
  ]);
});
