import { expect, it, vi } from "vitest";
import { loadOnFirstError, type PendingError } from "./sentry-loader";

function errorEvent(error: unknown, message: string) {
  return Object.assign(new Event("error"), { error, message });
}

function rejection(reason: unknown) {
  return Object.assign(new Event("unhandledrejection"), { reason });
}

const tick = () => new Promise((resolve) => setTimeout(resolve));

it("loads the SDK once, on the first error, and hands it every queued error", async () => {
  const target = new EventTarget();
  const init = vi.fn<(errors: PendingError[]) => void>();
  const load = vi.fn(() => Promise.resolve(init));
  loadOnFirstError(target, load);
  expect(load).not.toHaveBeenCalled();

  const boom = new Error("boom");
  target.dispatchEvent(errorEvent(boom, "boom"));
  target.dispatchEvent(rejection("nope"));
  await tick();

  expect(load).toHaveBeenCalledTimes(1);
  expect(init).toHaveBeenCalledWith([
    { error: boom, mechanism: "onerror" },
    { error: "nope", mechanism: "onunhandledrejection" },
  ]);
  // The SDK's own handlers report what comes next.
  target.dispatchEvent(errorEvent(new Error("later"), "later"));
  await tick();
  expect(load).toHaveBeenCalledTimes(1);
  expect(init).toHaveBeenCalledTimes(1);
});

it("retries on the next error when the SDK fails to load", async () => {
  const target = new EventTarget();
  const init = vi.fn<(errors: PendingError[]) => void>();
  const load = vi
    .fn<() => Promise<typeof init>>()
    .mockRejectedValueOnce(new Error("chunk failed"))
    .mockResolvedValue(init);
  loadOnFirstError(target, load);

  target.dispatchEvent(errorEvent(new Error("first"), "first"));
  await tick();
  const second = new Error("second");
  target.dispatchEvent(errorEvent(second, "second"));
  await tick();

  expect(load).toHaveBeenCalledTimes(2);
  expect(init).toHaveBeenCalledWith([{ error: second, mechanism: "onerror" }]);
});

it("ignores cross-origin script errors, which carry nothing to report", async () => {
  const target = new EventTarget();
  const load = vi.fn(() => Promise.resolve(vi.fn()));
  loadOnFirstError(target, load);

  target.dispatchEvent(errorEvent(null, "Script error."));
  await tick();

  expect(load).not.toHaveBeenCalled();
});
