export type FlowId = "home" | "calculator" | "signup-start" | "pricing";

export type Step = {
  action: "click" | "fill" | "select" | "wait";
  role?: string;
  name?: string;
  selector?: string;
  value?: string;
};

/** `path` is resolved against the target origin, so it may also be an absolute URL on another host of the same site. */
export type FlowSpec = {
  id: FlowId;
  path: string;
  steps?: Step[];
  heroSelector?: string;
  mask?: string[];
  consent?: Step;
};

export type Target = {
  id: string;
  group: "sereno" | "competitor" | "reference";
  origin: string;
  locale: "es-CO" | "en-US";
  flows: FlowSpec[];
};

const home: FlowSpec = { id: "home", path: "/" };

function withConsent(consent: Step, flows: FlowSpec[]): FlowSpec[] {
  return flows.map((flow) => ({ ...flow, consent }));
}

function reference(
  id: string,
  origin: string,
  locale: Target["locale"] = "en-US",
): Target {
  return { id, group: "reference", origin, locale, flows: [home] };
}

// Paths, accessible names and consent buttons read from the live public pages on 2026-11-16 (Playwright, mobile profile, es-CO).
export const TARGETS: Target[] = [
  {
    id: "sereno",
    group: "sereno",
    origin: "",
    locale: "es-CO",
    flows: [home, { id: "calculator", path: "/medidor" }],
  },
  {
    id: "tributi",
    group: "competitor",
    origin: "https://www.tributi.com",
    locale: "es-CO",
    flows: [
      home,
      { id: "pricing", path: "/planes" },
      // The eligibility check asks for name, email and phone before answering, so only the page is measured.
      { id: "calculator", path: "/recursos/debo-declarar" },
      { id: "signup-start", path: "https://app.tributi.com/" },
    ],
  },
  {
    id: "heru",
    group: "competitor",
    origin: "https://www.heru.app",
    locale: "es-CO",
    flows: [
      home,
      { id: "pricing", path: "/planes/" },
      { id: "calculator", path: "/calculadoras/impuestos/" },
      { id: "signup-start", path: "https://web.heru.app/login" },
    ],
  },
  {
    id: "keeper",
    group: "competitor",
    origin: "https://www.keepertax.com",
    locale: "en-US",
    flows: withConsent({ action: "click", role: "button", name: "Continue" }, [
      home,
      { id: "pricing", path: "/pricing" },
      {
        id: "calculator",
        path: "/1099-tax-calculator",
        steps: [
          {
            action: "fill",
            role: "textbox",
            name: "Freelance / business / 1099 income",
            value: "60000",
          },
          {
            action: "click",
            role: "button",
            name: "Calculate my tax bill / refund",
          },
          { action: "wait", selector: "text=Total Federal Bill" },
        ],
      },
      {
        id: "signup-start",
        path: "https://landing.keepertax.com/onboarding",
      },
    ]),
  },
  {
    id: "monarch",
    group: "competitor",
    origin: "https://www.monarch.com",
    locale: "en-US",
    flows: withConsent(
      { action: "click", role: "button", name: "Aceptar todo" },
      [
        home,
        { id: "pricing", path: "/pricing" },
        {
          id: "calculator",
          path: "/calculators/financial-health-calculator",
          steps: [
            {
              action: "click",
              role: "radio",
              name: "Spending was a little less than income",
            },
            { action: "click", role: "button", name: "Next" },
            {
              action: "wait",
              role: "radio",
              name: "Pay all of our bills on time",
            },
          ],
        },
        { id: "signup-start", path: "https://app.monarch.com/signup" },
      ],
    ),
  },
  {
    id: "copilot",
    group: "competitor",
    origin: "https://www.copilot.money",
    locale: "en-US",
    flows: [
      home,
      // Pricing is a section of the home page.
      { id: "pricing", path: "/#pricing" },
      { id: "signup-start", path: "/download" },
    ],
  },
  reference("origin", "https://useorigin.com"),
  reference("fruitful", "https://fruitful.com"),
  reference("ynab", "https://ynab.com"),
  reference("rocket-money", "https://rocketmoney.com"),
  reference("cleo", "https://meetcleo.com"),
  reference("quicken", "https://quicken.com"),
  reference("mercury", "https://mercury.com"),
  reference("wise", "https://wise.com"),
  reference("found", "https://found.com"),
  reference("honeybook", "https://honeybook.com"),
  reference("acctual", "https://acctual.com"),
  reference("collective", "https://collective.com"),
  reference("declarando", "https://declarando.es", "es-CO"),
  reference("taxfix", "https://taxfix.de"),
  reference("podia", "https://podia.com"),
  reference("treinta", "https://treinta.co", "es-CO"),
];

/** Targets to run: sereno first (only with an origin), then `extra`, filtered by id and trimmed to `flow`. */
export function selectTargets(opts: {
  serenoUrl: string;
  ids?: string[];
  flow?: FlowId;
  extra?: Target[];
}): Target[] {
  const all = [...TARGETS, ...(opts.extra ?? [])];
  const unknown = opts.ids?.filter((id) => !all.some((t) => t.id === id));
  if (unknown?.length)
    throw new Error(
      `Unknown target ids: ${unknown.join(", ")}. Known: ${all.map((t) => t.id).join(", ")}`,
    );
  return all
    .map((target) =>
      target.group === "sereno"
        ? { ...target, origin: opts.serenoUrl }
        : target,
    )
    .filter((target) => target.origin)
    .filter((target) => !opts.ids || opts.ids.includes(target.id))
    .map((target) => ({
      ...target,
      flows: target.flows.filter((f) => !opts.flow || f.id === opts.flow),
    }))
    .filter((target) => target.flows.length > 0);
}
