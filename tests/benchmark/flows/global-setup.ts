import { startFixtureServer } from "../fixtures/server";

export default async function globalSetup(): Promise<
  (() => Promise<void>) | undefined
> {
  if (process.env.BENCH_FIXTURES !== "1" || process.env.BENCH_FIXTURE_ORIGIN)
    return;
  const { origin, close } = await startFixtureServer();
  process.env.BENCH_FIXTURE_ORIGIN = origin;
  return close;
}
