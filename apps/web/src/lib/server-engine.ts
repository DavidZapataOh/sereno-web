import "server-only";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { answer, initSync } from "@sereno/fiscal";

// Read as a file: importing it as a module makes Turbopack trace every dependency into the function.
initSync({
  module: readFileSync(
    join(process.cwd(), "../../packages/fiscal/pkg/fiscal_wasm_bg.wasm"),
  ),
});

export { answer };
