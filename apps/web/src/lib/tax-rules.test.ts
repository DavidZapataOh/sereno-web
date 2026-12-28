import { expect, test } from "vitest";
import {
  ACTIVITIES,
  TOPICS,
  describe,
  newest,
  period,
  publish,
} from "./tax-rules";
import { answer, packages } from "../../test/engine";

const published = publish(packages());

test("every parameter of the engine is on the page, and only those", () => {
  const shown = TOPICS.flatMap(({ rules }) => Object.keys(rules));
  const known = published.flatMap(({ parameters }) => Object.keys(parameters));
  expect(new Set([...shown, "presumed_costs"])).toEqual(new Set(known));
  expect(new Set(shown).size).toBe(shown.length);
  for (const { parameters } of published)
    for (const { value } of parameters.presumed_costs)
      for (const activity of Object.keys(
        (value as { by_activity: object }).by_activity,
      ))
        expect(ACTIVITIES).toHaveProperty(activity);
});

test("the file has the hash that receipts name", () => {
  const nothing = { amount_minor: "0", currency: "COP" };
  const facts = {
    equity: nothing,
    income: nothing,
    card_spending: nothing,
    purchases: nothing,
    deposits: nothing,
    vat_responsible: false,
    simple_regime: false,
  };
  const receipt = JSON.parse(
    answer("co-2026", JSON.stringify({ "filing@1": facts })),
  );
  const file = published.find(({ hash }) => hash === receipt.package_hash);
  expect(file?.file).toBe(`co-2026-${receipt.revision}.json`);
});

test("a year is shown by its last revision, and all are kept", () => {
  const [first] = published;
  const later = { ...first, revision: 2 };
  expect(newest([later, ...published])[0]).toBe(later);
  expect(newest([...published, later])[0]).toBe(later);
});

test("brackets say which side each limit falls on", () => {
  const { health } = published.find(({ id }) => id === "co-2027")!.parameters;
  expect(describe(health[0].value)).toEqual([
    { figure: "12,5%", when: "hasta 3" },
    { figure: "13%", when: "más de 3, hasta 4" },
    { figure: "13,5%", when: "más de 4, hasta 10" },
    { figure: "14%", when: "más de 10" },
  ]);
  const { subsistence_fund } = published[0].parameters;
  expect(describe(subsistence_fund[0].value).slice(0, 3)).toEqual([
    { figure: "0,5%", when: "desde 4, menos de 16" },
    { figure: "0,7%", when: "desde 16, hasta 17" },
    { figure: "0,9%", when: "más de 17, hasta 18" },
  ]);
});

test("a part of the year is told by its months", () => {
  expect(period({ from: "2027-01-01", to: "2027-12-31" })).toBeNull();
  expect(period({ from: "2027-01-01", to: "2027-03-31" })).toBe(
    "De enero a marzo",
  );
});
