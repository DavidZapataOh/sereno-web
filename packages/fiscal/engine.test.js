// The engine in WebAssembly gives the receipts that the one in Rust gives: both
// answer the same cases.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { before, test } from "node:test";
import { brotliCompressSync } from "node:zlib";
import init, { answer, replay } from "@sereno/fiscal";

const CASES = "../../crates/fiscal/tests/receipts/";
const read = (path) => readFile(new URL(path, import.meta.url));
const wasm = await read("pkg/fiscal_wasm_bg.wasm");
const filing = JSON.parse(await read(`${CASES}filing-1.json`));

before(() => init({ module_or_path: wasm }));

test("answers every case as the engine in Rust does", () => {
  assert.equal(filing.length, 3);
  for (const { question, receipt } of filing) {
    const asked = JSON.stringify(question);
    assert.deepEqual(JSON.parse(answer("co-2026", asked)), receipt);
    replay(JSON.stringify(receipt), asked);
  }
});

test("says why there is no answer", () => {
  const [{ question, receipt }, other] = filing;
  const asked = JSON.stringify(question);
  assert.throws(() => answer("co-1999", asked), /there is no package co-1999/);
  assert.throws(() => answer("co-2026", "{}"), /expected value/);
  assert.throws(
    () => replay(JSON.stringify(receipt), JSON.stringify(other.question)),
    /another question/,
  );
  const touched = structuredClone(receipt);
  touched.answer["filing@1"].must_file = false;
  assert.throws(
    () => replay(JSON.stringify(touched), asked),
    /does not say what the package/,
  );
});

test("is light enough for a phone", () => {
  const bytes = brotliCompressSync(wasm).length;
  assert.ok(bytes < 250_000, `${bytes} bytes`);
});
