import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import {
  chatBindings,
  heroBindings,
  splitBindings,
} from "../src/lib/rive-bindings";

test.each([
  ["hero", heroBindings],
  ["split", splitBindings],
  ["chat", chatBindings],
])("rive view-model contract %s", (scene, b) => {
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
