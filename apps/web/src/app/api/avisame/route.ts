import { sql, AVISO_VERSION } from "@/lib/db";
import { capturarServidor } from "@/lib/analitica-servidor";

type Toque = {
  utm_source?: unknown;
  utm_medium?: unknown;
  utm_campaign?: unknown;
  referrer?: unknown;
  pagina?: unknown;
};

/** Texto corto o nada: lo que llega del navegador no se guarda sin recortar. */
const corto = (v: unknown) =>
  typeof v === "string" && v.trim() ? v.trim().slice(0, 120) : null;

/**
 * Lista de espera por WhatsApp (Ley 1581): guarda el celular, la aceptación del aviso y su versión,
 * y de dónde llegó la persona (UTM, referente y página de entrada).
 * Si el número ya estaba, responde igual de bien sin duplicarlo ni revelar que existía.
 * La conversión se mide aquí, al guardar la fila, no solo en el navegador.
 */
export async function POST(req: Request) {
  let body: {
    numero?: unknown;
    acepta?: unknown;
    toque?: Toque;
    anon?: unknown;
    recordar?: unknown;
    nitDigitos?: unknown;
  };
  try {
    body = await req.json();
  } catch {
    return Response.json({ ok: false, error: "json" }, { status: 400 });
  }
  const numero = String(body.numero ?? "");
  if (!/^3\d{9}$/.test(numero))
    return Response.json({ ok: false, error: "numero" }, { status: 422 });
  if (body.acepta !== true)
    return Response.json(
      { ok: false, error: "consentimiento" },
      { status: 422 },
    );

  // Recordatorio de la fecha de renta: solo los dos últimos dígitos del NIT, nunca el número completo.
  const recordar = body.recordar === true;
  const nitDigitos =
    recordar &&
    typeof body.nitDigitos === "string" &&
    /^\d{2}$/.test(body.nitDigitos)
      ? body.nitDigitos
      : null;

  const t = body.toque ?? {};
  const toque = {
    utm_source: corto(t.utm_source),
    utm_medium: corto(t.utm_medium),
    utm_campaign: corto(t.utm_campaign),
    referrer: corto(t.referrer),
    pagina: corto(t.pagina),
  };

  let fila: { id: string; nuevo: boolean } | undefined;
  try {
    const db = sql();
    const r =
      (await db`insert into lista_espera (celular, aviso_version, origen, utm_source, utm_medium, utm_campaign, referrer, pagina_entrada, recordar_renta, nit_digitos)
             values (${numero}, ${AVISO_VERSION}, ${recordar ? "calendario" : "landing"}, ${toque.utm_source}, ${toque.utm_medium}, ${toque.utm_campaign}, ${toque.referrer}, ${toque.pagina}, ${recordar}, ${nitDigitos})
             on conflict (celular) do update
               set recordar_renta = lista_espera.recordar_renta or excluded.recordar_renta,
                   nit_digitos = coalesce(excluded.nit_digitos, lista_espera.nit_digitos),
                   aviso_version = case when excluded.recordar_renta then excluded.aviso_version else lista_espera.aviso_version end
             returning id, (xmax = 0) as nuevo`) as {
        id: string;
        nuevo: boolean;
      }[];
    fila = r[0] ? { id: String(r[0].id), nuevo: r[0].nuevo } : undefined;
  } catch (e) {
    console.error(
      "[avisame] no se pudo guardar",
      e instanceof Error ? e.message : e,
    );
    return Response.json({ ok: false, error: "servidor" }, { status: 500 });
  }

  // Nunca se envía el celular: el identificador es el id de la fila.
  if (fila?.nuevo) {
    await capturarServidor(
      "waitlist_submitted",
      typeof body.anon === "string" ? body.anon : `lista-${fila.id}`,
      {
        lista_id: fila.id,
        proposito: recordar ? "recordatorio" : "apertura",
        ...toque,
      },
    );
  }
  return Response.json({ ok: true });
}
