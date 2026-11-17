import { existsSync } from "node:fs";
import { isAbsolute } from "node:path";
import { describe, expect, it } from "vitest";
import { type Target, TARGETS } from "../targets";
import { CRAFT_ARGS, planCapture } from "./plan";

const byId = (id: string): Target => {
  const target = TARGETS.find((t) => t.id === id);
  if (!target) throw new Error(`missing target ${id}`);
  return target;
};

describe("planCapture", () => {
  const tributi = byId("tributi");
  const calls = planCapture(tributi, "/abs/out");
  const call = (name: string) => calls.find((c) => c.name === name);

  it("enables the browser toolset first", () => {
    expect(calls[0]).toEqual({
      name: "enable_toolset",
      arguments: { toolset: "browser" },
    });
  });

  it("opens the home page at desktop width", () => {
    expect(calls[1]).toEqual({
      name: "web_site_open",
      arguments: {
        url: "https://www.tributi.com/",
        width: 1440,
        settle_ms: 3000,
      },
    });
  });

  it("captures three widths with a noise pass into a new absolute folder", () => {
    const args = call("web_site_capture")?.arguments;
    expect(args).toMatchObject({
      widths: [1440, 768, 390],
      noise_pass: true,
      max_height: 20000,
      include_html: true,
    });
    const dir = args?.output_directory as string;
    expect(isAbsolute(dir)).toBe(true);
    expect(existsSync(dir)).toBe(false);
  });

  it("analyses scripts with source maps and opens up to eight states", () => {
    expect(call("web_page_js_analyze")?.arguments).toEqual({
      load_source_maps: true,
    });
    const states = call("web_page_states_capture")?.arguments;
    expect(states).toMatchObject({ max_states: 8 });
    expect(isAbsolute(states?.output_directory as string)).toBe(true);
    expect(states?.output_directory).not.toBe(
      call("web_site_capture")?.arguments.output_directory,
    );
  });

  it("closes the site after the last site call", () => {
    const names = calls.map((c) => c.name);
    const close = names.indexOf("web_site_close");
    expect(close).toBeGreaterThan(names.indexOf("web_page_states_capture"));
    expect(
      names.slice(close + 1).every((n) => n === "web_walkthrough_record"),
    ).toBe(true);
  });

  it("records no walkthrough for a target without scripted flows", () => {
    expect(calls.some((c) => c.name === "web_walkthrough_record")).toBe(false);
  });
});

describe("planCapture walkthroughs", () => {
  const keeper = byId("keeper");
  const walkthroughs = planCapture(keeper, "/abs/out").filter(
    (c) => c.name === "web_walkthrough_record",
  );
  const scripted = keeper.flows.filter((f) => f.steps?.length);

  it("records one walkthrough per flow with steps, on the mobile profile", () => {
    expect(walkthroughs).toHaveLength(scripted.length);
    for (const w of walkthroughs) {
      expect(w.arguments.environment).toEqual({
        width: 390,
        height: 844,
        device_scale_factor: 3,
        locale: "es-CO",
        timezone: "America/Bogota",
        reduced_motion: true,
      });
      expect(w.arguments.capture_network).toBe(true);
    }
  });

  it("translates steps into goto, consent and role-based actions", () => {
    const actions = walkthroughs[0]?.arguments.actions as Record<
      string,
      unknown
    >[];
    expect(actions[0]).toMatchObject({
      kind: "goto",
      url: "https://www.keepertax.com/1099-tax-calculator",
    });
    expect(actions[1]).toMatchObject({
      kind: "click",
      role: "button",
      name: "Continue",
    });
    expect(actions[2]).toMatchObject({
      kind: "fill",
      role: "textbox",
      name: "Freelance / business / 1099 income",
      value: "60000",
    });
    expect(actions[3]).toMatchObject({
      kind: "click",
      role: "button",
      name: "Calculate my tax bill / refund",
    });
    expect(actions[4]).toMatchObject({ kind: "wait" });
    expect(actions[4]?.ms).toBeGreaterThan(0);
  });
});

describe("CRAFT_ARGS", () => {
  it("starts the MCP server in deep mode on the given project", () => {
    expect(CRAFT_ARGS("/p.cany")).toEqual([
      "--deep",
      "--allow-run",
      "--project",
      "/p.cany",
      "mcp",
    ]);
  });
});
