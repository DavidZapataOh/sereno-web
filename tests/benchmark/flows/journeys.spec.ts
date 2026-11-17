import { rename } from "node:fs/promises";
import { join, relative } from "node:path";
import { type Page, test } from "@playwright/test";
import { contextOptions, PROFILES, type ProfileName } from "../profiles";
import { flowDir, writeResult } from "../run-store";
import { plannedFlows, runDir } from "./plan";
import { runFlow } from "./run-flow";
import { recordTimeouts } from "./timeout";

test.use({ trace: "on" });

const track = recordTimeouts();

for (const { target, flow } of plannedFlows("journeys")) {
  test(`${target.id} ${flow.id}`, async ({ browser }, testInfo) => {
    const profile = testInfo.project.name as ProfileName;
    const key = { targetId: target.id, flow: flow.id, profile };
    track(key);
    const dir = flowDir(runDir(), key);
    const context = await browser.newContext({
      ...contextOptions(profile),
      recordVideo: {
        dir,
        size: PROFILES[profile].viewport,
      },
    });
    const pages: Page[] = [];
    context.on("page", (p) => pages.push(p));
    const page = await context.newPage();
    const result = await runFlow(page, {
      target,
      flow,
      profile,
      runDir: runDir(),
    });
    await context.close();
    // axe opens a blank page of its own; only the flow's recording is kept.
    for (const other of pages)
      if (other !== page) await other.video()?.delete();
    const video = page.video();
    if (video) {
      const path = join(dir, "flow.webm");
      await rename(await video.path(), path);
      result.video = relative(runDir(), path);
    }
    await writeResult(runDir(), result);
  });
}
