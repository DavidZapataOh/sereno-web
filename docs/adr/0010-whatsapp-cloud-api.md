---
status: accepted
date: 2026-11-17
---

# Messaging: WhatsApp Cloud API hosted by Meta, without a solution provider

## Context and Problem Statement

Users talk to Sereno on WhatsApp: they send statements and questions, and receive reminders and answers. Sereno needs a WhatsApp Business number it controls, an API that its own workers call from us-east-1 (launch region, pending ADR 0001), a credential that does not expire every few hours, and as few parties as possible handling message content under Ley 1581. Does Sereno integrate with Meta directly or through a Business Solution Provider (BSP), and with which number, credential and storage settings?

## Considered Options

- WhatsApp Cloud API, integrated directly with Meta
- A Business Solution Provider in front of the Cloud API

## Decision Outcome

Chosen option: the Cloud API, integrated directly. Meta's documentation sends a business that builds for its own use, not for other businesses, to the Cloud API get-started guide; partners (Solution Partners and Tech Providers) are for businesses that serve other businesses. A BSP would be one more processor of every message and one more bill, for services Sereno does not need.

- A dedicated phone number, used only for Sereno's WhatsApp account and never in a WhatsApp consumer app.
- A system user in Sereno's business portfolio, assigned only the Sereno app and the WhatsApp Business Account, with `whatsapp_business_messaging` and `whatsapp_business_management` and the `business_management` permission Meta lists for it. Its access token is generated with no expiry, which Meta documents for system user tokens. The token is stored in AWS Secrets Manager (ADR 0006) and read only by the service that sends messages. Meta can still revoke it, so a revoked token is an alert, not a silent failure.
- Webhooks arrive at the API over HTTPS. Each payload is checked against its `X-Hub-Signature-256` header, an HMAC-SHA256 keyed with the app secret, before it is processed. The app secret is kept in Secrets Manager next to the token.
- Cloud API local storage stays off. Meta offers it only in Australia, Indonesia, India, Japan, Singapore, South Korea, Germany, Switzerland, the United Kingdom, Brazil, Bahrain, South Africa, the United Arab Emirates and Canada. Neither Colombia nor the United States is on the list, so there is no region that keeps messages at rest where Sereno's data lives. Even with it on, Meta may process content in other data centres for up to 60 minutes.

Steps only the owner of the Meta account can take, in order:

1. Create the business portfolio in Meta Business Suite and complete business verification.
2. Create the WhatsApp Business Account in that portfolio.
3. Add the dedicated number and verify it with the code Meta sends by SMS or voice call.
4. Set the display name within Meta's display name guidelines. Meta verifies it when the number reaches a higher messaging limit, and only an approved name shows at the top of chats.
5. Create the system user, assign it the app and the WhatsApp Business Account, and generate its token with no expiry and the three permissions above. The token is shown once and goes straight into Secrets Manager.
6. Add a payment method to the WhatsApp Business Account; Meta bills the messages the business delivers.
7. Set the 6-digit two-step verification PIN when the number is registered, and keep it in Secrets Manager. Meta is phasing the PIN out for eligible numbers; if the number is eligible, this step is skipped.

### Consequences

- Good, because only Meta and Sereno handle message content, which keeps the list of processors under Ley 1581 short.
- Good, because the system user token does not expire, so there is no rotation outage, and it belongs to the business, not to a person.
- Good, because there is no provider margin on top of Meta's per-message prices.
- Bad, because message content is processed and stored by Meta outside Colombia, and local storage cannot change that for Colombia or the United States. The privacy notice must say so.
- Bad, because a token that does not expire is a long-lived bearer credential: a leak lasts until someone revokes it in Business Suite.
- Bad, because Sereno alone handles Meta's policy reviews, messaging limits and template approvals, with no partner support.
- Bad, because every step above depends on the account owner and on Meta's review times.

### Confirmation

Not confirmed by a test yet: no number is registered at the time of writing. The first integration test sends a template message to a test recipient and receives a signed webhook. The registration settings are read back with the Phone Number API (`code_verification_status`, `name_status`) and the storage configuration is checked to be off.

## Cost

Messaging per scenario, USD per month. Meta's per-message charges are not in the cost model of 2026-11-17; the token is one of the secrets in ADR 0006, whose line already includes it.

| Users | Cloud API direct (chosen) | Through a BSP |
| ----- | ------------------------- | ------------- |
| 0     | not modelled              | not modelled  |
| 1,000 | not modelled              | not modelled  |
| 5,000 | not modelled              | not modelled  |

Meta charges per delivered message, by category and market, and only for messages from the business to the user. Messages from users cost nothing, service messages have a monthly free tier, and nothing is charged inside a free entry point window. A BSP adds its own fees on top of Meta's.

## Upgrade Triggers

- None: the Cloud API has no plan to outgrow; messaging limits rise with Meta's own reviews, and local storage is revisited only if Meta adds Colombia or the United States.

## More Information

- Partners, and the direct path for a business building for itself: https://developers.facebook.com/documentation/business-messaging/whatsapp/solution-providers/overview (accessed 2026-11-17)
- Access tokens and system users: https://developers.facebook.com/documentation/business-messaging/whatsapp/access-tokens (accessed 2026-11-17)
- A system user access token does not expire: https://developers.facebook.com/docs/marketing-api/get-started/authentication (accessed 2026-11-17)
- Local storage, its scope and the 60-minute processing window: https://developers.facebook.com/docs/whatsapp/cloud-api/overview/local-storage (accessed 2026-11-17)
- Supported `data_localization_region` values: https://developers.facebook.com/docs/whatsapp/cloud-api/reference/registration (accessed 2026-11-17)
- Phone number verification: https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/phone-numbers (accessed 2026-11-17)
- Display names and their review: https://developers.facebook.com/documentation/business-messaging/whatsapp/display-names (accessed 2026-11-17)
- Two-step verification PIN and its deprecation: https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/two-step-verification (accessed 2026-11-17)
- Business verification: https://www.facebook.com/business/help/1095661473946872 (accessed 2026-11-17)
- Webhook payload signatures (`X-Hub-Signature-256`): https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/create-webhook-endpoint (accessed 2026-11-17)
- Pricing, per delivered message: https://developers.facebook.com/documentation/business-messaging/whatsapp/pricing (accessed 2026-11-17)
