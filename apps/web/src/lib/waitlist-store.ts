import { sql } from "./db";
import type { WaitlistRequest } from "./waitlist-request";

/**
 * The only place that knows the production table and column names (Spanish, kept as deployed).
 * A repeated phone is not duplicated; a reminder request upgrades the existing row.
 */
export async function saveWaitlistEntry(
  req: WaitlistRequest,
  privacyNoticeVersion: string,
): Promise<{ id: string; created: boolean }> {
  const t = req.firstTouch;
  const rows =
    (await sql()`insert into lista_espera (celular, aviso_version, origen, utm_source, utm_medium, utm_campaign, referrer, pagina_entrada, recordar_renta, nit_digitos)
             values (${req.phone}, ${privacyNoticeVersion}, ${req.remind ? "calendario" : "landing"}, ${t.utm_source}, ${t.utm_medium}, ${t.utm_campaign}, ${t.referrer}, ${t.landing_page}, ${req.remind}, ${req.nitLastTwoDigits})
             on conflict (celular) do update
               set recordar_renta = lista_espera.recordar_renta or excluded.recordar_renta,
                   nit_digitos = coalesce(excluded.nit_digitos, lista_espera.nit_digitos),
                   aviso_version = case when excluded.recordar_renta then excluded.aviso_version else lista_espera.aviso_version end
             returning id, (xmax = 0) as created`) as {
      id: string;
      created: boolean;
    }[];
  const row = rows[0];
  if (!row) throw new Error("waitlist upsert returned no row");
  return { id: String(row.id), created: row.created };
}
