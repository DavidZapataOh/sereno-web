import { join } from "node:path";
import type { FlowSpec, Step, Target } from "../targets";

export type ToolCall = { name: string; arguments: Record<string, unknown> };

export const CRAFT_ARGS = (project: string): string[] => [
  "--deep",
  "--allow-run",
  "--project",
  project,
  "mcp",
];

// The walkthrough tool can only wait for a fixed time, not for an element to appear.
const WAIT_MS = 3000;

const MOBILE_ENVIRONMENT = {
  width: 390,
  height: 844,
  device_scale_factor: 3,
  locale: "es-CO",
  timezone: "America/Bogota",
  reduced_motion: true,
};

function locator(step: Step): Record<string, string> {
  if (step.role)
    return { role: step.role, ...(step.name && { name: step.name }) };
  if (step.selector) return { selector: step.selector };
  throw new Error(`Step "${step.action}" needs a role or a selector`);
}

function toAction(step: Step): Record<string, unknown> {
  switch (step.action) {
    case "wait":
      return { kind: "wait", ms: WAIT_MS };
    case "click":
      return { kind: "click", ...locator(step) };
    case "fill":
    case "select":
      return { kind: step.action, ...locator(step), value: step.value ?? "" };
  }
}

function walkthrough(target: Target, flow: FlowSpec): ToolCall {
  const steps = [
    ...(flow.consent ? [flow.consent] : []),
    ...(flow.steps ?? []),
  ];
  return {
    name: "web_walkthrough_record",
    arguments: {
      actions: [
        { kind: "goto", url: new URL(flow.path, target.origin).href },
        ...steps.map(toAction),
      ],
      environment: MOBILE_ENVIRONMENT,
      capture_network: true,
      screenshot_each_step: true,
    },
  };
}

/** The MCP calls for one target, in order: the home page in depth, then each scripted flow on mobile. */
export function planCapture(t: Target, outDir: string): ToolCall[] {
  return [
    { name: "enable_toolset", arguments: { toolset: "browser" } },
    {
      name: "web_site_open",
      arguments: {
        url: new URL("/", t.origin).href,
        width: 1440,
        settle_ms: 3000,
      },
    },
    {
      name: "web_site_capture",
      arguments: {
        output_directory: join(outDir, "capture"),
        widths: [1440, 768, 390],
        noise_pass: true,
        max_height: 20000,
        include_html: true,
      },
    },
    { name: "web_page_js_analyze", arguments: { load_source_maps: true } },
    {
      name: "web_page_states_capture",
      arguments: { output_directory: join(outDir, "states"), max_states: 8 },
    },
    { name: "web_site_close", arguments: {} },
    ...t.flows
      .filter((flow) => flow.steps?.length)
      .map((flow) => walkthrough(t, flow)),
  ];
}
