// Crea la tabla de la lista de espera. Uso: node --env-file=.env.local scripts/migrate.mjs
import { neon } from "@neondatabase/serverless";
const sql = neon(process.env.DATABASE_URL);
await sql`
  create table if not exists lista_espera (
    id bigserial primary key,
    celular text not null unique,
    consentimiento boolean not null default true,
    aviso_version text not null,
    origen text,
    creado_en timestamptz not null default now(),
    borrar_solicitado_en timestamptz
  )`;
// Origen de cada registro (primer toque): UTM, referente y página de entrada.
await sql`alter table lista_espera
  add column if not exists utm_source text,
  add column if not exists utm_medium text,
  add column if not exists utm_campaign text,
  add column if not exists referrer text,
  add column if not exists pagina_entrada text`;
console.log("ok: lista_espera");
