import { readFile } from "node:fs/promises";
import init, { answer, packages } from "@sereno/fiscal";

const wasm = "../../../packages/fiscal/pkg/fiscal_wasm_bg.wasm";
await init({ module_or_path: await readFile(new URL(wasm, import.meta.url)) });

export { answer, packages };
