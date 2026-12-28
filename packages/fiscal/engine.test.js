// The engine in WebAssembly gives the receipts that the one in Rust gives: both
// answer the same cases.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { before, test } from "node:test";
import { brotliCompressSync } from "node:zlib";
import init, { answer, packages, replay } from "@sereno/fiscal";

const CASES = "../../crates/fiscal/tests/receipts/";
const read = (path) => readFile(new URL(path, import.meta.url));
const wasm = await read("pkg/fiscal_wasm_bg.wasm");
const cases = async (name) => JSON.parse(await read(`${CASES}${name}.json`));
const filing = await cases("filing-1");
const contributions = await cases("contributions-1");

before(() => init({ module_or_path: wasm }));

test("answers every case as the engine in Rust does", () => {
  assert.equal(filing.length, 3);
  assert.equal(contributions.length, 17);
  for (const { question, receipt } of [...filing, ...contributions]) {
    const asked = JSON.stringify(question);
    assert.deepEqual(JSON.parse(answer(receipt.package, asked)), receipt);
    replay(JSON.stringify(receipt), asked);
  }
});

// Enough of RFC 8785 for a receipt, which has only text, whole numbers and
// names in plain letters.
const canonical = (value) =>
  JSON.stringify(value, (_, part) =>
    part && typeof part === "object" && !Array.isArray(part)
      ? Object.fromEntries(Object.entries(part).sort())
      : part,
  );
const sha256 = (text) => createHash("sha256").update(text).digest("hex");

// Only of the newest, which is the one that answers: those of before are
// checked in Rust.
test("gives the receipts that the newest revisions gave", async () => {
  const newest = new Map(
    packages().map((text) => [JSON.parse(text).id, JSON.parse(text).revision]),
  );
  for (const [id, revision] of newest) {
    const lines = `${await read(`${CASES}${id}-${revision}.jsonl`)}`.trim();
    for (const line of lines.split("\n")) {
      const { question, receipt_hash } = JSON.parse(line);
      const receipt = JSON.parse(answer(id, JSON.stringify(question)));
      assert.equal(sha256(canonical(receipt)), receipt_hash, line);
    }
  }
});

test("publishes the packages whose hash is in the receipts", () => {
  const hashes = packages().map(sha256);
  assert.equal(new Set(hashes).size, 2);
  for (const { receipt } of [...filing, ...contributions])
    assert.ok(hashes.includes(receipt.package_hash), receipt.package);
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
