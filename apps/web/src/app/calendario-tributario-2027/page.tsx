import type { Metadata } from "next";
import Image from "next/image";
import Link from "next/link";
import sky from "../../../assets/plates/sky-v2-2560.webp";
import { Nav } from "@/components/Nav";
import { Footer } from "@/components/Footer";
import { DeadlineFinder } from "@/components/DeadlineFinder";
import {
  formatShortDate,
  formatLongDate,
  incomeTaxDeadlines,
} from "@/lib/tax-calendar";
import { filingLimits } from "@/lib/estimate";
import { formatCop, formatNumber } from "@/lib/format";
import { answer } from "@/lib/server-engine";
import s from "./tax-calendar.module.css";

const YEAR = 2027;
const DEADLINES = incomeTaxDeadlines(YEAR);
const FIRST = DEADLINES[0].date;
const LAST = DEADLINES[DEADLINES.length - 1].date;
const UPDATED = "16 de noviembre de 2026";

/** Filing thresholds for 2027, measured with the UVT of tax year 2026. */
const { uvt: UVT, limits: LIMITS } = filingLimits(answer);
const THRESHOLDS = [
  { what: "Ingresos brutos del 2026", ...LIMITS.filing_income },
  {
    what: "Patrimonio bruto al 31 de diciembre de 2026",
    ...LIMITS.filing_equity,
  },
  {
    what: "Compras y consumos con tarjeta de crédito en 2026",
    ...LIMITS.filing_card_spending,
  },
  { what: "Compras y consumos totales en 2026", ...LIMITS.filing_purchases },
  {
    what: "Consignaciones, depósitos o inversiones en 2026",
    ...LIMITS.filing_deposits,
  },
];

const MONTHS = [
  {
    name: "Agosto",
    rows: DEADLINES.filter((p) => p.date.getUTCMonth() === 7),
  },
  {
    name: "Septiembre",
    rows: DEADLINES.filter((p) => p.date.getUTCMonth() === 8),
  },
  {
    name: "Octubre",
    rows: DEADLINES.filter((p) => p.date.getUTCMonth() === 9),
  },
];

const FAQ = [
  {
    q: "¿Cuándo empieza y cuándo termina la temporada de renta 2027?",
    a: `Para personas naturales va del ${formatLongDate(FIRST)} al ${formatLongDate(LAST)}. Cada persona tiene un solo día límite, según los dos últimos dígitos de su NIT.`,
  },
  {
    q: "¿Cuál es mi NIT si soy persona natural?",
    a: "Tu número de cédula. Para la fecha se usan sus dos últimos dígitos, sin el dígito de verificación que aparece después del guion en el RUT.",
  },
  {
    q: "¿Ya salió el calendario tributario 2027 de la DIAN?",
    a: "Las fechas de renta de personas naturales están fijadas desde el Decreto 2229 de 2023, que estableció los plazos para 2024 y los años siguientes en días hábiles. La DIAN publica cada diciembre su calendario en PDF con las mismas reglas. Si algo cambia, actualizamos esta página ese mismo día.",
  },
  {
    q: "¿Qué año se declara en 2027?",
    a: "En 2027 se declara el año gravable 2026: lo que ganaste, tenías y gastaste entre el 1 de enero y el 31 de diciembre de 2026.",
  },
  {
    q: "¿Declarar renta significa pagar?",
    a: "No siempre. Muchas personas que están obligadas a declarar terminan con impuesto en cero o con saldo a favor, sobre todo si les hicieron retenciones durante el año.",
  },
  {
    q: "¿Qué pasa si declaro después de mi fecha?",
    a: "Pagas una sanción por extemporaneidad, que se calcula por cada mes o fracción de retraso y nunca es menor a la sanción mínima de 10 UVT del año en que declaras. Declarar a tiempo, aunque sea en cero, la evita.",
  },
];

export const metadata: Metadata = {
  title:
    "Calendario tributario 2027: fechas para declarar renta por NIT · Sereno",
  description: `Fechas de la declaración de renta 2027 para personas naturales según los dos últimos dígitos de tu NIT: del ${formatShortDate(FIRST)} al ${formatShortDate(LAST)} de 2027. Calculadas con el Decreto 2229 de 2023, con recordatorio gratis por WhatsApp.`,
  alternates: { canonical: "/calendario-tributario-2027" },
  openGraph: {
    title: "Calendario tributario 2027: ¿cuándo declaras renta?",
    description: `Del ${formatShortDate(FIRST)} al ${formatShortDate(LAST)} de 2027, según los dos últimos dígitos de tu NIT.`,
    url: "/calendario-tributario-2027",
  },
};

const iso = (d: Date) => d.toISOString().slice(0, 10);

export default function TaxCalendarPage() {
  const jsonLd = {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "FAQPage",
        mainEntity: FAQ.map((f) => ({
          "@type": "Question",
          name: f.q,
          acceptedAnswer: { "@type": "Answer", text: f.a },
        })),
      },
      {
        "@type": "Dataset",
        name: "Calendario tributario 2027: declaración de renta de personas naturales en Colombia",
        description:
          "Fecha límite de la declaración de renta 2027 (año gravable 2026) según los dos últimos dígitos del NIT, calculada con el Decreto 2229 de 2023 y los festivos de Colombia.",
        url: "https://sereno.finance/calendario-tributario-2027",
        dateModified: "2026-11-16",
        creator: {
          "@type": "Organization",
          name: "Sereno",
          url: "https://sereno.finance",
        },
        isBasedOn:
          "https://www.funcionpublica.gov.co/eva/gestornormativo/norma.php?i=227310",
        temporalCoverage: `${iso(FIRST)}/${iso(LAST)}`,
        spatialCoverage: "Colombia",
      },
    ],
  };

  return (
    <>
      <header className={s.top}>
        <Image
          src={sky}
          alt=""
          fill
          priority
          sizes="100vw"
          className={s.sky}
          placeholder="blur"
        />
        <Nav className={s.nav} />
        <p className={s.kicker}>Personas naturales · Año gravable 2026</p>
        <h1 className={s.h1}>
          Calendario tributario 2027: tu fecha para declarar renta
        </h1>
        <p className={s.sub}>
          Del {formatShortDate(FIRST)} al {formatShortDate(LAST)} de 2027, según
          los dos últimos dígitos de tu NIT.
        </p>
      </header>

      <main className={s.main}>
        <DeadlineFinder />

        <section className={s.section} aria-labelledby="topes">
          <h2 id="topes" className={s.h2}>
            ¿Te toca declarar en 2027?
          </h2>
          <p className={s.lede}>
            Te toca si en 2026 superaste <strong>cualquiera</strong> de estos
            topes. Se miden con la UVT de 2026 ({formatCop(UVT)}).
          </p>
          <ul className={s.thresholds}>
            {THRESHOLDS.map((t) => (
              <li key={t.what}>
                <span>{t.what}</span>
                <strong className="num">{formatCop(t.amount)}</strong>
                <small className="num">{formatNumber(t.uvt)} UVT</small>
              </li>
            ))}
          </ul>
          <p className={s.note}>
            Si no estás seguro, el{" "}
            <Link href="/medidor">medidor gratis de Sereno</Link> te dice cuánto
            te falta para el tope de ingresos.
          </p>
        </section>

        <section className={s.section} aria-labelledby="tabla">
          <h2 id="tabla" className={s.h2}>
            Todas las fechas de renta 2027
          </h2>
          <p className={s.lede}>
            Busca los dos últimos dígitos de tu NIT. La fecha es el último día
            para presentar y pagar.
          </p>
          <div className={s.months}>
            {MONTHS.map((m) => (
              <table key={m.name} className={s.table}>
                <caption>{m.name} de 2027</caption>
                <thead>
                  <tr>
                    <th scope="col">Dígitos</th>
                    <th scope="col">Vence</th>
                  </tr>
                </thead>
                <tbody>
                  {m.rows.map((f) => (
                    <tr key={f.from}>
                      <td className="num">
                        {f.from} y {f.to}
                      </td>
                      <td className="num">{formatShortDate(f.date)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ))}
          </div>
        </section>

        <section className={s.section} aria-labelledby="fuente">
          <h2 id="fuente" className={s.h2}>
            De dónde salen estas fechas
          </h2>
          <p className={s.text}>
            El{" "}
            <a
              href="https://www.funcionpublica.gov.co/eva/gestornormativo/norma.php?i=227310"
              rel="noopener"
              target="_blank"
            >
              Decreto 2229 de 2023
            </a>{" "}
            (artículo 1.6.1.13.2.15 del Decreto 1625 de 2016) fijó los plazos de
            renta de personas naturales para 2024 y los años siguientes como
            días hábiles de agosto, septiembre y octubre. Contamos esos días con
            los festivos de Colombia de 2027. Con la misma regla, nuestras
            fechas de 2024, 2025 y 2026 coinciden con las que publicó la{" "}
            <a
              href="https://www.dian.gov.co/Calendarios/Calendario_Tributario_2026.pdf"
              rel="noopener"
              target="_blank"
            >
              DIAN
            </a>
            . Actualizado el {UPDATED}. Si la DIAN o el Gobierno cambian algo,
            lo actualizamos el mismo día.
          </p>
        </section>

        <section className={s.section} aria-labelledby="preguntas-cal">
          <h2 id="preguntas-cal" className={s.h2}>
            Preguntas frecuentes
          </h2>
          <div className={s.faq}>
            {FAQ.map((f) => (
              <details key={f.q} className={s.qa}>
                <summary>{f.q}</summary>
                <p>{f.a}</p>
              </details>
            ))}
          </div>
        </section>
      </main>
      <Footer />
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(jsonLd) }}
      />
    </>
  );
}
