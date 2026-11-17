import type { Target } from "../targets";

export function fixtureTargets(origin: string): Target[] {
  return [
    {
      id: "fixture-light",
      group: "reference",
      origin,
      locale: "es-CO",
      flows: [
        { id: "home", path: "/light.html" },
        {
          id: "calculator",
          path: "/click-shift.html",
          steps: [{ action: "click", role: "button", name: "Ver más" }],
        },
      ],
    },
    {
      id: "fixture-heavy",
      group: "reference",
      origin,
      locale: "es-CO",
      flows: [{ id: "home", path: "/heavy.html" }],
    },
    {
      id: "fixture-challenge",
      group: "reference",
      origin,
      locale: "en-US",
      flows: [{ id: "home", path: "/challenge.html" }],
    },
    {
      id: "fixture-late-challenge",
      group: "reference",
      origin,
      locale: "en-US",
      // Serves the light page first and the challenge once the visit cookie is set.
      flows: [{ id: "home", path: "/late-challenge.html" }],
    },
  ];
}
