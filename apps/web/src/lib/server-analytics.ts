/**
 * Sends an event to PostHog from the server (the source of truth for conversions).
 * Never throws: a failure or a missing key must not break the user's flow.
 */
export async function captureServerEvent(
  event: string,
  distinctId: string,
  properties: Record<string, unknown>,
): Promise<void> {
  const key = process.env.NEXT_PUBLIC_POSTHOG_KEY;
  if (!key) return;
  const host = process.env.POSTHOG_INGEST_HOST ?? "https://us.i.posthog.com";
  try {
    await fetch(`${host}/i/v0/e/`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        api_key: key,
        event,
        distinct_id: distinctId,
        properties: {
          ...properties,
          source: "server",
          $process_person_profile: false,
          // The address is our server's, not the person's.
          $geoip_disable: true,
        },
        timestamp: new Date().toISOString(),
      }),
      signal: AbortSignal.timeout(2500),
    });
  } catch (e) {
    console.error(
      "[analytics] server event not sent",
      e instanceof Error ? e.message : e,
    );
  }
}
