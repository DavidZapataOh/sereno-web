// Creates the waitlist table. Usage: node --env-file=.env.local scripts/migrate-waitlist.mjs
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
// Where each entry came from (first touch): UTM, referrer and landing page.
await sql`alter table lista_espera
  add column if not exists utm_source text,
  add column if not exists utm_medium text,
  add column if not exists utm_campaign text,
  add column if not exists referrer text,
  add column if not exists pagina_entrada text`;
// Income tax date reminder (tax calendar): only the last two digits of the NIT.
await sql`alter table lista_espera
  add column if not exists recordar_renta boolean not null default false,
  add column if not exists nit_digitos text`;
console.log("ok: lista_espera");
