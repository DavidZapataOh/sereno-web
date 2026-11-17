import { test } from "@playwright/test";
import type { ProfileName } from "../profiles";
import { writeResult } from "../run-store";
import { bypassSecret, plannedFlows, runDir } from "./plan";
import { runFlow } from "./run-flow";
import { recordTimeouts } from "./timeout";

const track = recordTimeouts();

for (const { target, flow } of plannedFlows("pages")) {
  test(`${target.id} ${flow.id}`, async ({ browser }, testInfo) => {
    const profile = testInfo.project.name as ProfileName;
    track({ targetId: target.id, flow: flow.id, profile });
    const result = await runFlow(browser, {
      target,
      flow,
      profile,
      runDir: runDir(),
      bypassSecret: bypassSecret(target),
    });
    await writeResult(runDir(), result);
  });
}
