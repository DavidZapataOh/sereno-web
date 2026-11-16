import Link from "next/link";
import { Logo } from "./Logo";
import { LogoRive } from "./LogoRive";
import s from "./Nav.module.css";

type NavProps = {
  /** "sky": white text over the sky (home, meter). "light": night text over mist. */
  tone?: "sky" | "light";
  /** On the home page links scroll to the section and the logo animates with Rive. */
  home?: boolean;
  className?: string;
  /** Right-hand button: the meter by default; on the meter page, the waitlist. */
  cta?: "meter" | "waitlist";
};

/** Main menu, the same on every page. */
export function Nav({
  tone = "sky",
  home = false,
  className = "",
  cta = "meter",
}: NavProps) {
  const base = home ? "" : "/";
  return (
    <nav className={`${s.nav} ${s[tone]} ${className}`} aria-label="Principal">
      <Link href="/" className={s.brand} aria-label="Sereno, inicio">
        <Logo
          className={`${s.logo} ${home ? s.logoAnim : ""}`}
          wordmark={tone === "sky" ? "#fff" : "var(--night-900)"}
        />
        {home && <LogoRive />}
      </Link>
      <ul className={s.links}>
        <li>
          <Link href={`${base}#como-funciona`}>Cómo funciona</Link>
        </li>
        <li>
          <Link href="/calendario-tributario-2027">Calendario 2027</Link>
        </li>
        <li>
          <Link href={`${base}#precio`}>Precio</Link>
        </li>
        <li>
          <Link href={`${base}#preguntas`}>Preguntas</Link>
        </li>
      </ul>
      {cta === "waitlist" ? (
        <Link className={s.cta} href="/#avisame">
          Avísame cuando abra
        </Link>
      ) : (
        <Link className={s.cta} href="/medidor">
          Calcular mi planilla gratis
        </Link>
      )}
    </nav>
  );
}
