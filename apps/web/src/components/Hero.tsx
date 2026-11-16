import Image from "next/image";
import sky from "../../assets/plates/sky-v2-2560.webp";
import { HeroRive } from "./HeroRive";
import { Nav } from "./Nav";
import { SAMPLE, UVT_2026, formatCop, formatPercent } from "@/lib/tax-rules";
import s from "./Hero.module.css";

const { contribution: p, threshold } = SAMPLE;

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

      <Nav home />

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

          <article className={`${s.card} ${s.cardContribution}`}>
            <header className={s.cardHead}>
              <h2 className={s.cardTitle}>Planilla de noviembre</h2>
              <span className={s.chip}>Ejemplo</span>
            </header>
            <p className={`${s.amount} num`}>{formatCop(p.total)}</p>
            <p className={`${s.breakdown} num`}>
              Salud {formatCop(p.health)} · Pensión {formatCop(p.pension)} · ARL{" "}
              {formatCop(p.arl)}
            </p>
          </article>

          <article className={`${s.card} ${s.cardThreshold}`}>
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
                aria-valuenow={Math.round(threshold.progress * 100)}
                aria-label="Avance hacia el tope de ingresos para declarar"
              >
                <span
                  style={{ inlineSize: formatPercent(threshold.progress) }}
                />
              </div>
              <span className={`${s.pct} num`}>
                {formatPercent(threshold.progress)}
              </span>
            </div>
            <p className={`${s.remaining} num`}>
              Te faltan {formatCop(threshold.remaining)}
            </p>
          </article>

          <article className={`${s.card} ${s.cardSource}`}>
            <header className={s.cardHead}>
              <h2 className={s.cardTitle}>Cada cifra, con su fuente</h2>
              <span className={s.chip}>Ejemplo</span>
            </header>
            <p className={`${s.source} num`}>
              UVT 2026 = {formatCop(UVT_2026)}
            </p>
          </article>
        </div>
      </div>
    </header>
  );
}
