import { test } from "@playwright/test";
import { type FlowResult, writeResult } from "../run-store";
import { runDir } from "./plan";

type FlowKey = Pick<FlowResult, "targetId" | "flow" | "profile">;

/** Makes a flow that runs out of time still leave an `error` result; call the returned function at the start of each test. */
export function recordTimeouts(): (key: FlowKey) => void {
  let current: FlowKey | undefined;
  test.afterEach(async ({}, testInfo) => {
    if (current && testInfo.status === "timedOut")
      await writeResult(runDir(), {
        ...current,
        status: "error",
        method: "playwright",
        screenshots: [],
        consentAccepted: false,
        error: `Timed out after ${testInfo.timeout} ms`,
      });
    current = undefined;
  });
  return (key) => {
    current = key;
  };
}
