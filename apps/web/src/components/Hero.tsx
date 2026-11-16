import Image from "next/image";
import sky from "../../assets/plates/sky-v2-2560.webp";
import { HeroRive } from "./HeroRive";
import { Nav } from "./Nav";
import { EJEMPLO, UVT_2026, pesos, porcentaje } from "@/lib/norma";
import s from "./Hero.module.css";

const { planilla: p, tope } = EJEMPLO;

export function Hero() {
  return (
    <header className={s.hero}>
      <Image
        src={sky}
        alt=""
        priority
        fill
        sizes="100vw"
        quality={82}
        className={s.sky}
        placeholder="blur"
      />
      <div className={s.veil} aria-hidden="true" />

      <Nav inicio />

      <div className={s.inner}>
        <div className={s.copy}>
          <h1 className={s.h1}>
            Tu plata, <br />
            en calma.
          </h1>
          <p className={s.sub}>
            Mide gratis tu planilla y qué tan cerca estás del tope para
            declarar. Sin registro.
          </p>
          <div className={s.actions}>
            <a className={s.cta} href="/medidor">
              Calcular mi planilla gratis
            </a>
            <a className={s.wa} href="#avisame">
              Avísame por WhatsApp
            </a>
          </div>
        </div>

        <div
          className={s.stack}
          aria-label="Ejemplo de lo que te muestra Sereno"
        >
          <HeroRive />
          <svg
            className={s.orbit}
            viewBox="0 0 500 570"
            preserveAspectRatio="none"
            aria-hidden="true"
          >
            <ellipse cx="250" cy="285" rx="248" ry="283" pathLength="1000" />
          </svg>

          <article className={`${s.card} ${s.cardPlanilla}`}>
            <header className={s.cardHead}>
              <h2 className={s.cardTitle}>Planilla de noviembre</h2>
              <span className={s.chip}>Ejemplo</span>
            </header>
            <p className={`${s.amount} num`}>{pesos(p.total)}</p>
            <p className={`${s.breakdown} num`}>
              Salud {pesos(p.salud)} · Pensión {pesos(p.pension)} · ARL{" "}
              {pesos(p.arl)}
            </p>
          </article>

          <article className={`${s.card} ${s.cardTope}`}>
            <header className={s.cardHead}>
              <h2 className={s.cardTitle}>Tope DIAN 2026</h2>
              <span className={s.chip}>Ejemplo</span>
            </header>
            <div className={s.meterRow}>
              <div
                className={s.meter}
                role="meter"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(tope.avance * 100)}
                aria-label="Avance hacia el tope de ingresos para declarar"
              >
                <span style={{ inlineSize: porcentaje(tope.avance) }} />
              </div>
              <span className={`${s.pct} num`}>{porcentaje(tope.avance)}</span>
            </div>
            <p className={`${s.faltan} num`}>Te faltan {pesos(tope.faltan)}</p>
          </article>

          <article className={`${s.card} ${s.cardFuente}`}>
            <header className={s.cardHead}>
              <h2 className={s.cardTitle}>Cada cifra, con su fuente</h2>
              <span className={s.chip}>Ejemplo</span>
            </header>
            <p className={`${s.fuente} num`}>UVT 2026 = {pesos(UVT_2026)}</p>
          </article>
        </div>
      </div>
    </header>
  );
}
