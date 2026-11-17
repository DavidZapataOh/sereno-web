import { fixtureTargets } from "../fixtures/targets";
import {
  type FlowId,
  type FlowSpec,
  selectTargets,
  type Target,
} from "../targets";

export type PlannedFlow = { target: Target; flow: FlowSpec };

function fixtures(): Target[] {
  if (process.env.BENCH_FIXTURES !== "1") return [];
  const origin = process.env.BENCH_FIXTURE_ORIGIN;
  if (!origin)
    throw new Error(
      "BENCH_FIXTURES=1 needs the fixture server from global setup",
    );
  return fixtureTargets(origin);
}

/** Flows selected by BENCH_SERENO_URL, BENCH_TARGETS and BENCH_FLOW, split by whether they have steps. */
export function plannedFlows(kind: "pages" | "journeys"): PlannedFlow[] {
  const ids = process.env.BENCH_TARGETS?.split(",")
    .map((id) => id.trim())
    .filter(Boolean);
  return selectTargets({
    serenoUrl: process.env.BENCH_SERENO_URL ?? "",
    ids: ids?.length ? ids : undefined,
    flow: (process.env.BENCH_FLOW || undefined) as FlowId | undefined,
    extra: fixtures(),
  }).flatMap((target) =>
    target.flows
      .filter((flow) => Boolean(flow.steps?.length) === (kind === "journeys"))
      .map((flow) => ({ target, flow })),
  );
}

export function runDir(): string {
  const dir = process.env.BENCH_RUN_DIR;
  if (!dir) throw new Error("BENCH_RUN_DIR is not set");
  return dir;
}

/** The deployment protection bypass secret, for Sereno's origin only. */
export function bypassSecret(target: Target): string | undefined {
  return target.group === "sereno"
    ? process.env.BENCH_BYPASS_SECRET || undefined
    : undefined;
}
