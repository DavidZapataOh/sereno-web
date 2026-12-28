import Link from "next/link";
import { Logo } from "./Logo";
import s from "./Sections.module.css";

export function Footer() {
  return (
    <footer className={s.footer}>
      <div className={s.footerTop}>
        <Logo className={s.footerLogo} wordmark="#fff" />
        <p className={s.footerPromise}>Tu plata, en calma.</p>
        <nav aria-label="Pie de página" className={s.footerNav}>
          <Link href="/medidor">Medidor</Link>
          <Link href="/debo-declarar">¿Me toca declarar?</Link>
          <Link href="/calendario-tributario-2027">Calendario 2027</Link>
          <Link href="/normas">Las normas que usamos</Link>
          <Link href="/#como-funciona">Cómo funciona</Link>
          <Link href="/#precio">Precio</Link>
          <Link href="/#preguntas">Preguntas</Link>
          <Link href="/datos">Cómo cuidamos tus datos</Link>
        </nav>
      </div>
      <p className={s.disclaimer}>
        Sereno no es un banco ni una entidad vigilada por la Superintendencia
        Financiera de Colombia. No capta, no presta ni custodia dinero. Los
        cálculos son estimaciones con la norma vigente y no reemplazan tu
        planilla ni tu declaración. Las imágenes son ilustrativas.
      </p>
      <p className={s.footerSmall}>
        sereno.finance · Una marca de GLEMO S.A.S. · Hecho en Colombia
      </p>
    </footer>
  );
}
