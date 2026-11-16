import Link from "next/link";
import { Logo } from "./Logo";
import { LogoRive } from "./LogoRive";
import s from "./Nav.module.css";

type NavProps = {
  /** "cielo": texto blanco sobre el cielo (portada, medidor). "claro": texto noche sobre niebla. */
  tono?: "cielo" | "claro";
  /** En la portada los enlaces bajan a la sección y el logo se anima con Rive. */
  inicio?: boolean;
  className?: string;
};

/** Menú principal, el mismo en todas las páginas. */
export function Nav({ tono = "cielo", inicio = false, className = "" }: NavProps) {
  const base = inicio ? "" : "/";
  // En el medidor ya estás calculando: el botón lleva a la lista de espera.
  const enMedidor = !inicio && tono === "cielo";
  return (
    <nav className={`${s.nav} ${s[tono]} ${className}`} aria-label="Principal">
      <Link href="/" className={s.brand} aria-label="Sereno, inicio">
        <Logo className={`${s.logo} ${inicio ? s.logoAnim : ""}`} wordmark={tono === "cielo" ? "#fff" : "var(--noche-900)"} />
        {inicio && <LogoRive />}
      </Link>
      <ul className={s.links}>
        <li><Link href={`${base}#como-funciona`}>Cómo funciona</Link></li>
        <li><Link href={`${base}#precio`}>Precio</Link></li>
        <li><Link href={`${base}#preguntas`}>Preguntas</Link></li>
      </ul>
      {enMedidor ? (
        <Link className={s.cta} href="/#avisame">Avísame cuando abra</Link>
      ) : (
        <Link className={s.cta} href="/medidor">Calcular mi planilla gratis</Link>
      )}
    </nav>
  );
}
