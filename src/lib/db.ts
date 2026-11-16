import { neon } from "@neondatabase/serverless";

/** Cliente SQL de Neon. DATABASE_URL lo inyecta la integración de Vercel. */
export function sql() {
  const url = process.env.DATABASE_URL;
  if (!url) throw new Error("DATABASE_URL no está configurada");
  return neon(url);
}

/** Versión del aviso de privacidad que la persona acepta al dejar su número. Cambiarla si cambia el texto. */
export const AVISO_VERSION = "2026-11-16.4";
