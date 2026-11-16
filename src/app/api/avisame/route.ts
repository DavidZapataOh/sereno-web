import { sql, AVISO_VERSION } from "@/lib/db";

/**
 * Lista de espera por WhatsApp (Ley 1581): guarda el celular, la aceptación del aviso y su versión.
 * Si el número ya estaba, responde igual de bien sin duplicarlo ni revelar que existía.
 */
export async function POST(req: Request) {
  let body: { numero?: unknown; acepta?: unknown };
  try {
    body = await req.json();
  } catch {
    return Response.json({ ok: false, error: "json" }, { status: 400 });
  }
  const numero = String(body.numero ?? "");
  if (!/^3\d{9}$/.test(numero)) return Response.json({ ok: false, error: "numero" }, { status: 422 });
  if (body.acepta !== true) return Response.json({ ok: false, error: "consentimiento" }, { status: 422 });

  try {
    const db = sql();
    await db`insert into lista_espera (celular, aviso_version, origen)
             values (${numero}, ${AVISO_VERSION}, ${"landing"})
             on conflict (celular) do nothing`;
  } catch (e) {
    console.error("[avisame] no se pudo guardar", e instanceof Error ? e.message : e);
    return Response.json({ ok: false, error: "servidor" }, { status: 500 });
  }
  return Response.json({ ok: true });
}
