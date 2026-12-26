---
status: accepted
date: 2026-12-26
---

# Cloud provider and region: AWS in us-east-1

## Context and Problem Statement

Sereno's users are in Colombia and AWS has no region there. Which provider and region hold the API, the database, the keys and the documents? The region must answer fast enough from Colombian home networks, offer every service the design needs, have a legal basis for sending personal data abroad under Ley 1581 de 2012, and cost as little as possible. The rule was fixed before measuring: discard any region with a peak-hour p95 round trip above 120 ms, a missing service or no legal basis, then take the cheapest.

## Considered Options

- AWS in us-east-1 (N. Virginia)
- AWS in sa-east-1 (São Paulo)
- Google Cloud or Azure
- A smaller provider with lower server prices

## Decision Outcome

Chosen option: AWS in us-east-1, because it is the only measured region within the latency limit and it is also the cheaper of the two. Backups and recovery go to us-east-2.

Round trip measured from RIPE Atlas probes connected to consumer operators (not all of them state whether they sit in a home), every day from 19:00 to 22:00 Colombia time for 7 days (2026-11-17 to 2026-11-23):

| City     | Operator | Probes | us-east-1 p50 / p95 (ms) | sa-east-1 p50 / p95 (ms) |
| -------- | -------- | -----: | -----------------------: | -----------------------: |
| Bogotá   | Movistar |      2 |              87.9 / 91.2 |            124.8 / 128.9 |
| Medellín | Claro    |      1 |              60.7 / 61.6 |            138.8 / 142.9 |
| Medellín | Movistar |      2 |              74.6 / 75.5 |            136.8 / 139.1 |
| Medellín | Tigo     |      1 |              73.4 / 84.5 |            145.6 / 160.7 |

Each cell has at least 1,260 samples. Packet loss was at most 1.1 % (Bogotá, Movistar, us-east-1).

Not measured, because RIPE Atlas had no stable probe there: Claro and Tigo in Bogotá, and all three operators in Cali and Barranquilla. These 8 of 12 combinations did not count for or against any region.

| Criterion                          | us-east-1   | sa-east-1                               |
| ---------------------------------- | ----------- | --------------------------------------- |
| Worst measured p95 (limit 120 ms)  | 91.2 ms     | 160.7 ms, rejected                      |
| Services, RDS PostgreSQL 18, Nitro | All offered | All offered                             |
| Legal basis for personal data      | Yes         | Yes, with a written adequacy assessment |
| Monthly cost at 1,000 users        | USD 171.33  | USD 241.87                              |

Google Cloud, Azure and smaller providers were not measured or priced. AWS was kept because the design depends on KMS releasing a key only to a measured enclave image, which was proven there on the smallest server that supports it (ADR 0002), next to managed PostgreSQL 18 (ADR 0003).

International transfer (Ley 1581 de 2012), internal legal analysis of 2026-11-17, not reviewed by an outside lawyer:

- AWS processes the data on Sereno's behalf, so this is a transmission between controller and processor. It needs a contract with the content of article 2.2.2.25.5.2 of Decreto 1074 de 2015, not the user's consent. Open condition: the standard agreements of AWS and the other providers do not state the duty to follow Sereno's own processing policy, and Temporal's covers only customers under European law. Both must be covered before real user data is processed, in any region.
- The United States is on the list of countries with an adequate level of protection of the Superintendencia de Industria y Comercio. Brazil is not listed by name.
- São Paulo would not keep the data out of the United States: its backups, the web and the messaging provider would still be there. It would add a second country and, probably, Brazil's own data protection law.

### Consequences

- Good, because the slowest measured network leaves about 29 ms below the limit.
- Good, because it costs USD 60.40 a month less than São Paulo with no users and USD 248.91 less at 5,000.
- Good, because Vercel's default function region is also Virginia (`iad1`), next to the API; the project does not pin it yet (ADR 0008).
- Bad, because the evidence covers two cities and 6 probe assignments; Cali and Barranquilla are unknown until real users connect.
- Bad, because every request leaves the country, so screens must not chain round trips.

### Confirmation

`infra/smoke/latency` holds the tool: `summarize` computes the table from the raw results and `choose-region` applies the rule. `evidence.example.json` shows its input. `infra/smoke/region/check-region.sh` checks the services of each region.

## Cost

Whole stack, lean profile, on-demand (cost model run on 2026-12-26):

| Users | us-east-1 (USD per month) | sa-east-1 (USD per month) |
| ----- | ------------------------: | ------------------------: |
| 0     |                    129.11 |                    189.51 |
| 1,000 |                    171.33 |                    241.87 |
| 5,000 |                    493.78 |                    742.69 |

ADR 0011 shows USD 1.20 a month less because its model run, of 2026-11-17, had four secrets instead of seven.

## Upgrade Triggers

- Measure again if the p95 round trip of real users in any city stays above 120 ms for 7 days in a row.
- Measure Cali and Barranquilla with real traffic once each has 50 active users.
- Review within 30 days if the Superintendencia removes the United States from its list or Colombian law requires the data to stay in the country.
- None: growth in users does not change the region.

## More Information

- RIPE Atlas measurements: https://atlas.ripe.net/docs/getting-started/user-defined-measurements (accessed 2026-12-26)
- AWS regional services: https://aws.amazon.com/about-aws/global-infrastructure/regional-product-services/ (accessed 2026-12-26)
- AWS on-demand prices: https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonEC2/current/us-east-1/index.json (accessed 2026-11-17)
- Decreto 1074 de 2015: https://www.funcionpublica.gov.co/eva/gestornormativo/norma.php?i=76608 (accessed 2026-11-17)
- Superintendencia de Industria y Comercio, Circular Externa 008 de 2017, countries with an adequate level of protection: https://www.alcaldiabogota.gov.co/sisjur/normas/Norma1.jsp?i=73313&dt=S (accessed 2026-11-17)
