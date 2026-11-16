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
console.log("ok: lista_espera");
