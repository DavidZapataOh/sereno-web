/**
 * Envía un evento a PostHog desde el servidor (la fuente de verdad de las conversiones).
 * Si falla o no hay clave, no rompe el flujo del usuario.
 */
export async function capturarServidor(
  evento: string,
  distinctId: string,
  propiedades: Record<string, unknown>,
) {
  const clave = process.env.NEXT_PUBLIC_POSTHOG_KEY;
  if (!clave) return;
  const host = process.env.POSTHOG_INGEST_HOST ?? "https://us.i.posthog.com";
  try {
    await fetch(`${host}/i/v0/e/`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        api_key: clave,
        event: evento,
        distinct_id: distinctId,
        properties: {
          ...propiedades,
          fuente: "servidor",
          $process_person_profile: false,
        },
        timestamp: new Date().toISOString(),
      }),
      signal: AbortSignal.timeout(2500),
    });
  } catch (e) {
    console.error(
      "[analitica] evento de servidor no enviado",
      e instanceof Error ? e.message : e,
    );
  }
}
