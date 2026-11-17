---
status: accepted
date: 2026-11-17
---

# Web hosting: Vercel Pro with Functions in iad1

## Context and Problem Statement

`sereno.finance` is a Next.js application: the public site, the waitlist and, later, the product's web front end. It needs preview deployments for every branch, a global CDN, and server functions close to the API, which runs in us-east-1 (launch region, pending ADR 0001). Sereno is a business, so the plan must allow commercial use. Where is the web hosted, on which plan, and what may it reach?

## Considered Options

- Vercel Pro
- AWS Amplify Hosting
- A server of Sereno's own (the launch server or another EC2 instance)

## Decision Outcome

Chosen option: Vercel Pro, because Vercel's terms allow the Hobby plan only for personal or non-commercial use, and Pro gives the Next.js build, preview deployments and CDN with no infrastructure to run, for USD 20 a month at launch.

- One developer seat: the founder is the only member who deploys.
- Vercel Functions run in `iad1` (Washington, D.C.), the default region for new projects, which is the closest Vercel region to the API in us-east-1. The region will be pinned in the project's configuration so a change of default cannot move it.
- The web never connects to the product database. It reaches product data only through the public API, with the user's session, like any other client. Today it writes the waitlist to its own Neon database; that table moves to the product database later through the API (ADR 0003).
- Preview deployments have no backend of their own: they call the staging API when staging is up.
- Static content is served from Vercel's CDN; Vercel's DDoS mitigation is on by default on every plan.

### Consequences

- Good, because Vercel builds and serves Next.js as its own framework, with preview deployments per branch.
- Good, because the web holds no database credential for product data, so a compromise of the web project does not by itself open the database.
- Good, because Pro allows functions in more than one region later, and spend management.
- Bad, because the web runs on a third party outside Sereno's AWS account: Vercel processes request metadata and the HTML it serves.
- Bad, because a function in `iad1` adds a network hop between the browser and the API compared with calling the API directly.

### Confirmation

Not in place yet: the repository has no Vercel configuration file today, so the function region comes from the project settings, which this decision did not inspect. The region is pinned in configuration when the first product function ships, and each deployment summary shows it. The rule that the web reaches product data only through the API is checked by listing the Vercel project's environment variables: none may hold a credential for the product database.

## Cost

Web hosting per scenario, lean profile, USD per month (cost model of 2026-11-17): one Pro seat plus usage above the included amounts.

| Users | Vercel Pro (chosen) | Amplify Hosting | Own server   |
| ----- | ------------------: | --------------- | ------------ |
| 0     |               20.00 | not modelled    | not modelled |
| 1,000 |               20.27 | not modelled    | not modelled |
| 5,000 |               21.37 | not modelled    | not modelled |

Amplify Hosting and a self-run Next.js server were not priced. A self-run server would also need its own CDN, TLS, build pipeline and preview environments.

## Upgrade Triggers

- None: the Pro plan covers the launch scenarios with one seat and usage-based billing; a new seat is added only when a second person deploys.

## More Information

- Hobby is for personal or non-commercial use only (Terms of Service, section 4): https://vercel.com/legal/terms (accessed 2026-11-17)
- Hobby and Pro compared, Developer seat USD 20 per user per month: https://vercel.com/docs/plans/hobby (accessed 2026-11-17)
- Default Function region `iad1` and how to pin it: https://vercel.com/docs/functions/configuring-functions/region (accessed 2026-11-17)
- Pricing: https://vercel.com/pricing (accessed 2026-11-17)
