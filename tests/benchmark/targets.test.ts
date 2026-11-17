import { describe, expect, it } from "vitest";
import { selectTargets, TARGETS } from "./targets";

const COMPETITORS = ["tributi", "heru", "keeper", "monarch", "copilot"];

describe("TARGETS", () => {
  it("has unique ids", () => {
    const ids = TARGETS.map((t) => t.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("uses https origins and flow urls, except the injected sereno origin", () => {
    for (const target of TARGETS.filter((t) => t.group !== "sereno")) {
      expect(new URL(target.origin).protocol).toBe("https:");
      for (const flow of target.flows)
        expect(new URL(flow.path, target.origin).protocol).toBe("https:");
    }
  });

  it("includes the five competitors", () => {
    const competitors = TARGETS.filter((t) => t.group === "competitor").map(
      (t) => t.id,
    );
    expect(competitors.sort()).toEqual([...COMPETITORS].sort());
  });

  it("gives every competitor a home flow", () => {
    for (const target of TARGETS.filter((t) => t.group === "competitor"))
      expect(target.flows.map((f) => f.id)).toContain("home");
  });

  it("gives references only a home flow", () => {
    for (const target of TARGETS.filter((t) => t.group === "reference"))
      expect(target.flows.map((f) => f.id)).toEqual(["home"]);
  });

  it("gives sereno home and calculator flows", () => {
    const sereno = TARGETS.find((t) => t.group === "sereno");
    expect(sereno?.flows.map((f) => [f.id, f.path])).toEqual([
      ["home", "/"],
      ["calculator", "/medidor"],
    ]);
  });
});

describe("selectTargets", () => {
  it("keeps only targets with the flow, sereno first", () => {
    const selected = selectTargets({
      serenoUrl: "https://x.vercel.app",
      flow: "calculator",
    });
    expect(selected[0]).toMatchObject({
      id: "sereno",
      origin: "https://x.vercel.app",
    });
    expect(selected.length).toBeGreaterThan(1);
    for (const target of selected)
      expect(target.flows.map((f) => f.id)).toEqual(["calculator"]);
    const withCalculator = TARGETS.filter((t) =>
      t.flows.some((f) => f.id === "calculator"),
    ).map((t) => t.id);
    expect(selected.map((t) => t.id).sort()).toEqual(withCalculator.sort());
  });

  it("filters by id and appends extra targets", () => {
    const extra = {
      id: "local",
      group: "reference" as const,
      origin: "http://127.0.0.1:1",
      locale: "es-CO" as const,
      flows: [{ id: "home" as const, path: "/" }],
    };
    expect(
      selectTargets({
        serenoUrl: "https://x.vercel.app",
        ids: ["tributi", "local"],
        extra: [extra],
      }).map((t) => t.id),
    ).toEqual(["tributi", "local"]);
  });

  it("leaves sereno out without an origin", () => {
    expect(selectTargets({ serenoUrl: "" }).map((t) => t.id)).not.toContain(
      "sereno",
    );
  });

  it("rejects unknown ids", () => {
    expect(() => selectTargets({ serenoUrl: "", ids: ["nope"] })).toThrow(
      /nope/,
    );
  });
});
