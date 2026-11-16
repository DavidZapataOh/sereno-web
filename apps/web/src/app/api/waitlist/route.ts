import { PRIVACY_NOTICE_VERSION } from "@/lib/db";
import { captureServerEvent } from "@/lib/server-analytics";
import {
  parseWaitlistRequest,
  waitlistSubmittedProperties,
} from "@/lib/waitlist-request";
import { saveWaitlistEntry } from "@/lib/waitlist-store";

/**
 * WhatsApp waitlist (Ley 1581): stores the phone, the privacy notice acceptance and its version,
 * and where the person came from. A repeated number answers the same way without revealing it existed.
 * The conversion is measured here, when the row is stored, not only in the browser.
 */
export async function POST(req: Request) {
  let body: unknown;
  try {
    body = await req.json();
  } catch {
    return Response.json({ ok: false, error: "invalid_json" }, { status: 400 });
  }
  const parsed = parseWaitlistRequest(body);
  if (!parsed.ok)
    return Response.json({ ok: false, error: parsed.error }, { status: 422 });

  let entry: { id: string; created: boolean };
  try {
    entry = await saveWaitlistEntry(parsed.value, PRIVACY_NOTICE_VERSION);
  } catch (e) {
    console.error("[waitlist] save failed", e instanceof Error ? e.message : e);
    return Response.json({ ok: false, error: "server_error" }, { status: 500 });
  }

  // The phone is never sent: the identifier is the row id.
  if (entry.created) {
    await captureServerEvent(
      "waitlist_submitted",
      parsed.value.anonymousId ?? `waitlist-${entry.id}`,
      waitlistSubmittedProperties(entry.id, parsed.value),
    );
  }
  return Response.json({ ok: true });
}
