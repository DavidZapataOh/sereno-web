import { test } from "@playwright/test";
import type { ProfileName } from "../profiles";
import { flowDir, writeResult } from "../run-store";
import { bypassSecret, plannedFlows, runDir } from "./plan";
import { runFlow } from "./run-flow";
import { recordTimeouts } from "./timeout";

test.use({ trace: "on" });

const track = recordTimeouts();

for (const { target, flow } of plannedFlows("journeys")) {
  test(`${target.id} ${flow.id}`, async ({ browser }, testInfo) => {
    const profile = testInfo.project.name as ProfileName;
    const key = { targetId: target.id, flow: flow.id, profile };
    track(key);
    const result = await runFlow(browser, {
      target,
      flow,
      profile,
      runDir: runDir(),
      bypassSecret: bypassSecret(target),
      videoDir: flowDir(runDir(), key),
    });
    await writeResult(runDir(), result);
  });
}
