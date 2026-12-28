import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { estimate } from "../src/lib/estimate";
import { sampleBindings } from "../src/lib/rive-bindings";
import { answer } from "./engine";

const bindings = Object.entries(
  sampleBindings(estimate(answer, 2026, 4_800_000)),
);

test.each(bindings)("rive view-model contract %s", (scene, b) => {
  const rml = readFileSync(
    join(__dirname, "..", "rive", scene, "scene.rml"),
    "utf8",
  );
  const names = (kind: string) =>
    [
      ...rml.matchAll(
        new RegExp(`<ViewModelProperty${kind} name="([^"]+)"`, "g"),
      ),
    ]
      .map((m) => m[1])
      .sort();
  expect(names("String")).toEqual(Object.keys(b.strings).sort());
  expect(names("Number")).toEqual(Object.keys(b.numbers).sort());
});
