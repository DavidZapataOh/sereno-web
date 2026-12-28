import type { Engine } from "./estimate";

let engine: Promise<Engine> | undefined;

/** Downloads the tax engine once. After a failure, the next call tries again. */
export function loadEngine(): Promise<Engine> {
  engine ??= import("@sereno/fiscal")
    .then(async ({ default: init, answer }) => {
      await init();
      return answer;
    })
    .catch((error) => {
      engine = undefined;
      throw error;
    });
  return engine;
}
